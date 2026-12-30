import CryptoKit
import Foundation
import Network
import os
import Security

/// What a session needs of the connection to a computer, so that tests can stand in for it.
public protocol RemoteCalling: Sendable {
  /// Sends a request and reads its answer.
  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value>
  /// Ends the connection for good: what waits fails and nothing is sent afterwards.
  func close() async
  /// What the computer said of itself; nil before it was greeted.
  var host: HostInfo? { get async }
  /// Connects and greets, sending no request.
  func greet() async throws -> HostInfo
  /// A further connection to the same computer, for requests that must not wait behind others. Closing this one closes it.
  func dedicated() async -> any RemoteCalling
  /// Opens a pipe to a shared server of the computer, on a connection of its own.
  func openTunnel(port: Int) async throws -> Tunnel
  /// Subscribes to a conversation. `known` is the cursor to resume from. Throws `unsupported` for a computer that cannot.
  func watch(thread: String, known: String?) async throws -> any ThreadStream
  /// Follows a terminal. `known` is the cursor to resume from.
  func console(_ request: TerminalRequest, known: String?) async throws -> any ConsoleStream
  /// Searches a place on a connection of its own.
  func search(_ place: Place, _ query: SearchQuery) async throws -> any SearchStream
}

extension RemoteCalling {
  /// A stand-in that greets nobody has nothing to say.
  public var host: HostInfo? {
    get async { nil }
  }

  /// Nor be greeted.
  public func greet() async throws -> HostInfo { throw RemoteError.unsupported }

  /// A stand-in cannot pipe.
  public func openTunnel(port: Int) async throws -> Tunnel { throw RemoteError.unsupported }

  /// A stand-in has one connection only.
  public func dedicated() async -> any RemoteCalling { self }

  /// A connection that cannot subscribe, which leaves asking again and again.
  public func watch(thread: String, known: String?) async throws -> any ThreadStream { throw RemoteError.unsupported }

  /// Nor search.
  public func search(_ place: Place, _ query: SearchQuery) async throws -> any SearchStream { throw RemoteError.unsupported }

  /// Nor follow a terminal.
  public func console(_ request: TerminalRequest, known: String?) async throws -> any ConsoleStream { throw RemoteError.unsupported }
}

/// One open connection as the client uses it, so that tests can stand in for the network.
protocol Wire: AnyObject, Sendable {
  /// Whether it can still carry requests.
  var usable: Bool { get }
  /// Hands bytes over in the order of the calls.
  func send(_ data: Data, done: @escaping @Sendable (Error?) -> Void)
  /// The next bytes that arrive.
  func receive() async throws -> Data
  /// Ends it; what waits on it fails.
  func cancel()
}

extension NWConnection: Wire {
  var usable: Bool { state == .ready }

  func send(_ data: Data, done: @escaping @Sendable (Error?) -> Void) {
    send(content: data, completion: .contentProcessed { done($0) })
  }

  func receive() async throws -> Data {
    try await withCheckedThrowingContinuation { done in
      receive(minimumIncompleteLength: 1, maximumLength: 256 * 1024) { data, _, _, error in
        if let data, !data.isEmpty {
          done.resume(returning: data)
        } else {
          done.resume(throwing: error ?? NWError.posix(.ECONNRESET))
        }
      }
    }
  }
}

/// The kinds of places among the requests in flight, so that slow reads never fill those of a stop or a decision.
private enum Cost: CaseIterable {
  case read, write, urgent

  /// How many of the kind may be in flight on a computer that answers out of order. Together they stay below what it takes.
  var limit: Int {
    switch self {
    case .read: 4
    case .write: 3
    case .urgent: 2
    }
  }
}

/// A request that was written and not answered.
private struct Pending {
  /// Nil once nobody waits any more; the place stays taken until the computer answers, which it always does.
  var waiting: CheckedContinuation<Data, Error>?
  let cost: Cost
  let sent: ContinuousClock.Instant
  var deadline: Task<Void, Never>?
}

/// The answer to a written request did not come. `kept` says that the connection had served before.
private struct Lost: Error {
  let kept: Bool
}

/// The connection to the paired computer. A computer that can answers requests as each is done, told apart by their ids; an
/// earlier one is sent one at a time. A broken connection is opened again by the next request.
public actor Client: RemoteCalling, ThreadStream, ConsoleStream, SearchStream {
  /// The longest a host is tried before the next one.
  private static let connectPatience: Duration = .seconds(5)
  /// The longest a subscription may stay silent. The computer says something every 15 seconds.
  private static let silencePatience: Duration = .seconds(40)
  /// The longest a connection is reused after its last answer. The computer closes one that was quiet for two minutes, and a
  /// request written into it then would be lost.
  private static let reusePatience: Duration = .seconds(60)
  /// The longest answer that is read.
  private static let answerLimit = 16 * 1024 * 1024
  /// How long a change of unknown outcome can be settled, and how many of them are remembered.
  private static let settlePatience: TimeInterval = 600
  private static let unsettledLimit = 32

  private let pairing: Pairing
  private let queue: DispatchQueue
  /// Opens a connection to one host of the pairing.
  private let dial: @Sendable (String) async throws -> any Wire
  /// The longest an answer is waited for, a little more than the computer takes to give up.
  private let answerPatience: Duration
  private var wire: (any Wire)?
  private var buffer = Data()
  private var number = 0
  /// The connection being opened, which every request that needs one waits for.
  private var opening: Task<any Wire, Error>?
  /// The connection whose answers are being read and handed out.
  private var reading: (any Wire)?
  private var flight: [Int: Pending] = [:]
  /// How many places of each kind are taken.
  private var taken: [Cost: Int] = [:]
  /// The requests waiting for a place, oldest first.
  private var line: [(ticket: Int, cost: Cost, go: CheckedContinuation<Void, Error>)] = []
  /// The last change of each lane, which the next one waits for.
  private var lanes: [String: Task<Void, Never>] = [:]
  /// The changes whose outcome is not known, by a digest of what was asked. Written out as it changes, except once the client
  /// is closed, so that what an unpaired computer was asked is not written back after it was removed.
  private var unsettled: [String: Unsettled] = [:] {
    didSet {
      if !closed && unsettled != oldValue { log?.save(unsettled) }
    }
  }
  /// Where `unsettled` survives the app; nil for a connection that only reads.
  private let log: OperationLog?
  /// The newest change of each lane that is still under way and must not be done twice, which the same one asked again joins.
  private var underway: [String: (content: Data, ticket: Int, task: Task<any Sendable, Error>)] = [:]
  /// The host that answered last, tried first.
  private var preferred: String?
  /// What the computer said of itself when it was last greeted; kept while the connection is closed.
  public private(set) var host: HostInfo?
  /// Set once the pairing is given up, so that a waiting request cannot open the connection again.
  private var closed = false
  /// When the connection was last answered.
  private var answered = ContinuousClock.now
  /// When bytes last arrived, which tells a slow answer from a dead connection.
  private var received = ContinuousClock.now
  /// The connections of the subscriptions, which end with this one.
  private var streams: [Client] = []
  /// Where what happens to this computer's connections is noted, shared with the further ones.
  private let diagnostics: ConnectionLog?

  /// `operations` is the file that keeps changes of unknown outcome across launches of the app.
  public init(pairing: Pairing, operations: URL? = nil, diagnostics: ConnectionLog? = nil) {
    let queue = DispatchQueue(label: "remote-client")
    let (pin, port) = (pairing.pin, pairing.port)
    self.init(pairing: pairing, queue: queue, operations: operations, diagnostics: diagnostics) { host in
      try await Self.connect(to: host, port: port, pin: pin, on: queue)
    }
  }

  init(
    pairing: Pairing, queue: DispatchQueue = DispatchQueue(label: "remote-client"), answerPatience: Duration = .seconds(25),
    operations: URL? = nil, diagnostics: ConnectionLog? = nil, dial: @escaping @Sendable (String) async throws -> any Wire
  ) {
    self.pairing = pairing
    self.queue = queue
    self.answerPatience = answerPatience
    self.dial = dial
    self.diagnostics = diagnostics
    log = operations.map { OperationLog(file: $0, computer: pairing.pin) }
    unsettled = log?.load() ?? [:]
  }

  /// Whether the computer answers requests as each is done.
  private var multiplexes: Bool { host?.capabilities.contains(.multiplex) == true }

  /// Sends a request and reads its answer. A read is given up when its task is cancelled; a change is seen through.
  public func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String? = nil) async throws -> Answer<Value> {
    switch request.effect {
    case .read:
      return try decodeAnswer(await read(request, known: known), as: type)
    case .live(let lane):
      return try await ordered(lane) {
        do {
          return try decodeAnswer(await self.exchange(request, cost: .write, known: known).line, as: type)
        } catch is Lost {
          throw RemoteError.unreachable
        }
      }
    case .write(let lane, false):
      // Another change now follows the newest one of the lane, so asking for that one again is meant anew.
      underway[lane] = nil
      return try await ordered(lane) { try await self.change(request, lane: lane, keeps: false, as: type) }
    case .write(let lane, true):
      return try await once(request, lane: lane, as: type)
    }
  }

  /// A change that would do harm twice. Asked again while the first is still under way, for instance from a screen that was
  /// left and opened anew, it takes the first one's outcome. Only the newest of its lane is joined: after another change, the
  /// same words are meant again.
  private func once<Value: Decodable & Sendable>(_ request: Request, lane: String, as type: Value.Type) async throws -> Answer<Value> {
    let content = try request.line(id: 0)
    if let first = underway[lane], first.content == content, let answer = try await first.task.value as? Answer<Value> {
      return answer
    }
    number += 1
    let ticket = number
    let task = queue(lane) { () async throws -> any Sendable in
      do {
        let answer = try await self.change(request, lane: lane, keeps: true, as: type)
        await self.finished(lane, ticket: ticket)
        return answer
      } catch {
        await self.finished(lane, ticket: ticket)
        throw error
      }
    }
    underway[lane] = (content, ticket, task)
    guard let answer = try await task.value as? Answer<Value> else { throw RemoteError.garbled }
    return answer
  }

  /// Stops offering a change to join once it has ended, unless a newer one took its place.
  private func finished(_ lane: String, ticket: Int) {
    if underway[lane]?.ticket == ticket { underway[lane] = nil }
  }

  /// Runs `body` after everything that was asked of the lane before it.
  private func ordered<Result: Sendable>(_ lane: String, _ body: @escaping @Sendable () async throws -> Result) async throws -> Result {
    try await queue(lane, body).value
  }

  /// Puts `body` at the end of its lane and returns the task that runs it.
  private func queue<Result: Sendable>(_ lane: String, _ body: @escaping @Sendable () async throws -> Result) -> Task<Result, Error> {
    let previous = lanes[lane]
    // A task of its own, so that leaving a screen does not cut a change off half way.
    let task = Task {
      await previous?.value
      return try await body()
    }
    lanes[lane] = Task { _ = try? await task.value }
    return task
  }

  /// A read, asked once more on a new connection when one that had served before turns out to be lost.
  private func read(_ request: Request, known: String?, again: Bool = true) async throws -> Data {
    do {
      return try await exchange(request, cost: .read, known: known).line
    } catch let lost as Lost {
      // The connection kept from earlier may have been lost unnoticed, which only using it shows.
      if lost.kept && again { return try await read(request, known: known, again: false) }
      throw RemoteError.unreachable
    }
  }

  /// A change, under an operation id the computer does once. When the answer is lost it is asked for again on a new
  /// connection; when that fails too, the id is kept, so that the user's next try asks about the first one instead of doing it
  /// again. It is kept from before the request is written, since the app may be ended while the answer is on its way.
  private func change<Value: Decodable & Sendable>(_ request: Request, lane: String, keeps: Bool, as type: Value.Type) async throws
    -> Answer<Value>
  {
    let content = Self.digest(of: try request.line(id: 0))
    let earlier = unsettled[content]
    let operation = earlier?.operation ?? UUID().uuidString
    // The computer's record that has to still be there, once the request may have reached it.
    var ledger = earlier?.ledger
    var lost = false
    for _ in 0..<2 {
      do {
        let reply = try await exchange(request, cost: request.isUrgent ? .urgent : .write, known: nil) {
          let current = host?.capabilities.contains(.operations) == true ? host?.ledger : nil
          let expired = earlier.map { $0.until < Date.now } ?? false
          // A computer that restarted or waited too long would do it a second time, so the user has to look first.
          if let ledger, ledger != current || expired {
            unsettled[content] = nil
            throw RemoteError.unconfirmed
          }
          ledger = current
          if keeps, let current {
            let until = earlier?.until ?? Date.now + Self.settlePatience
            remember(
              Unsettled(operation: operation, ledger: current, lane: lane, capability: request.capability?.rawValue, until: until),
              for: content)
          }
          return current == nil ? nil : operation
        }
        do {
          let answer = try decodeAnswer(reply.line, as: type)
          settle(content, lane: lane, capability: request.capability, keeps: keeps)
          return answer
        } catch RemoteError.uncertain {
          // The computer is still at it; asking again at once would only wait again.
          lost = true
          break
        } catch {
          unsettled[content] = nil
          throw error
        }
      } catch is Lost {
        lost = true
        // A computer without a record cannot be asked.
        guard ledger != nil else { throw RemoteError.unconfirmed }
      } catch RemoteError.unconfirmed {
        throw RemoteError.unconfirmed
      } catch {
        // Nothing was written this time. After a lost answer the outcome stays open.
        if lost { break }
        throw error
      }
    }
    // Without a kept id, trying again would be a new operation.
    throw keeps ? RemoteError.uncertain : RemoteError.unconfirmed
  }

  /// The name what was asked is kept under, which does not give its words away.
  private static func digest(of content: Data) -> String {
    SHA256.hash(data: content).map { String(format: "%02x", $0) }.joined()
  }

  /// Keeps a change of unknown outcome; the one that runs out first gives way when there are too many.
  private func remember(_ change: Unsettled, for content: String) {
    var kept = unsettled
    kept[content] = change
    while kept.count > Self.unsettledLimit, let oldest = kept.min(by: { $0.value.until < $1.value.until }) {
      kept[oldest.key] = nil
    }
    unsettled = kept
  }

  /// Forgets what was open for a change that was answered, and for earlier ones of its kind that the user has since replaced,
  /// such as a message that was edited and sent.
  private func settle(_ content: String, lane: String, capability: Capability?, keeps: Bool) {
    unsettled[content] = nil
    guard keeps else { return }
    unsettled = unsettled.filter { $0.value.lane != lane || $0.value.capability != capability?.rawValue }
  }

  /// Writes a request once and waits for its answer. `operation` is called right before writing, on the connection that will
  /// carry it, and may refuse.
  private func exchange(_ request: Request, cost: Cost, known: String?, operation: () throws -> String? = { nil }) async throws
    -> (line: Data, kept: Bool)
  {
    while true {
      let before = wire
      let wire = try await open()
      let kept = wire === before
      // Checked after the greeting and before anything is written. The connection stays usable.
      if let needed = request.capability, host?.capabilities.contains(needed) != true { throw RemoteError.unsupported }
      try await take(cost)
      // Lost while waiting for a place.
      guard self.wire === wire else {
        release(cost)
        continue
      }
      let id: Int
      let data: Data
      do {
        if cost == .read { try Task.checkCancellation() }
        number += 1
        id = number
        data = try request.line(id: id, known: known, operation: try operation())
      } catch {
        release(cost)
        throw error
      }
      do {
        return (try await answer(to: data, id: id, over: wire, cost: cost), kept)
      } catch let error as CancellationError {
        throw error
      } catch {
        throw Lost(kept: kept)
      }
    }
  }

  /// Writes a line and waits for the line that carries its id.
  private func answer(to data: Data, id: Int, over wire: any Wire, cost: Cost) async throws -> Data {
    let patience = answerPatience
    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { done in
        var pending = Pending(waiting: done, cost: cost, sent: .now)
        pending.deadline = Task { [weak self] in
          try? await Task.sleep(for: patience)
          if !Task.isCancelled { await self?.expire(id) }
        }
        flight[id] = pending
        diagnostics?.sent(data.count)
        wire.send(data) { error in
          // Ends the reading too, which fails everything on this connection.
          if error != nil { wire.cancel() }
        }
        if reading !== wire {
          reading = wire
          Task { await self.route(from: wire) }
        }
      }
    } onCancel: {
      // Only a read is given up; a change that was written has to be heard out.
      if cost == .read { Task { await self.abandon(id) } }
    }
  }

  /// Hands every answer of a connection to the request it names, until the connection ends.
  private func route(from wire: any Wire) async {
    /// The part of an answer that says which request it belongs to.
    struct Named: Decodable { let id: Int }
    while self.wire === wire {
      do {
        let data = try await readLine(from: wire, patience: nil)
        guard self.wire === wire else { return }
        guard let id = try? JSONDecoder().decode(Named.self, from: data).id, let pending = flight.removeValue(forKey: id) else {
          throw RemoteError.garbled
        }
        pending.deadline?.cancel()
        pending.waiting?.resume(returning: data)
        release(pending.cost)
      } catch {
        if self.wire === wire { disconnect(error as? RemoteError == .garbled ? .garbled : .lost) }
        return
      }
    }
  }

  /// Stops waiting for a read and tells a computer that can listen, which answers all the same.
  private func abandon(_ id: Int) {
    guard let waiting = flight[id]?.waiting else { return }
    flight[id]?.waiting = nil
    waiting.resume(throwing: CancellationError())
    guard multiplexes, let wire else { return }
    number += 1
    let cancel: [String: Any] = ["id": number, "method": "cancel", "request": id]
    guard var data = try? JSONSerialization.data(withJSONObject: cancel) else { return }
    data.append(0x0A)
    wire.send(data) { _ in }
  }

  /// Gives one request up after its time. A connection that brought nothing since it was written is given up with it.
  private func expire(_ id: Int) {
    guard let pending = flight[id] else { return }
    if received <= pending.sent {
      disconnect(.timeout)
    } else {
      flight[id]?.waiting = nil
      pending.waiting?.resume(throwing: RemoteError.unreachable)
    }
  }

  /// Whether another request of this kind may be written now. An earlier computer takes one at a time.
  private func hasRoom(_ cost: Cost) -> Bool {
    multiplexes ? taken[cost, default: 0] < cost.limit : taken.values.allSatisfy { $0 == 0 }
  }

  /// Takes a place among the requests in flight, waiting for one. A read stops waiting when its task is cancelled.
  private func take(_ cost: Cost) async throws {
    if !line.contains(where: { !multiplexes || $0.cost == cost }) && hasRoom(cost) {
      taken[cost, default: 0] += 1
      return
    }
    number += 1
    let ticket = number
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { go in
        line.append((ticket, cost, go))
      }
    } onCancel: {
      if cost == .read { Task { await self.leave(ticket) } }
    }
  }

  /// Takes a request out of the queue for places.
  private func leave(_ ticket: Int) {
    guard let at = line.firstIndex(where: { $0.ticket == ticket }) else { return }
    line.remove(at: at).go.resume(throwing: CancellationError())
  }

  /// Frees a place and lets those waiting take what there is, in the order they came.
  private func release(_ cost: Cost) {
    taken[cost, default: 0] -= 1
    var at = 0
    while at < line.count {
      if hasRoom(line[at].cost) {
        let next = line.remove(at: at)
        taken[next.cost, default: 0] += 1
        next.go.resume()
      } else {
        at += 1
      }
    }
  }

  /// Closes the connection and refuses every later request, subscriptions included.
  public func close() async {
    closed = true
    let waiting = line
    line = []
    waiting.forEach { $0.go.resume(throwing: RemoteError.unreachable) }
    disconnect()
    let open = streams
    streams = []
    for stream in open { await stream.close() }
  }

  /// A client of its own for the same computer. One made after closing is closed already.
  public func dedicated() async -> any RemoteCalling {
    let other = Client(pairing: pairing, diagnostics: diagnostics)
    await other.prefer(preferred)
    if closed { await other.close() }
    // Those that ended are forgotten here, as for subscriptions.
    var open: [Client] = []
    for stream in streams where await !stream.closed { open.append(stream) }
    streams = open + [other]
    return other
  }

  /// Opens a connection of its own and hands it over as a pipe. The host that answered last is tried first, since a browser
  /// opens many of these.
  public func openTunnel(port: Int) async throws -> Tunnel {
    guard !closed else { throw RemoteError.unreachable }
    let other = Client(pairing: pairing, diagnostics: diagnostics)
    await other.prefer(preferred)
    do {
      let tunnel = try await other.handOver(to: port)
      preferred = await other.preferred
      // The pairing may have been given up while it connected.
      guard !closed else {
        tunnel.connection.cancel()
        throw RemoteError.unreachable
      }
      return tunnel
    } catch {
      await other.close()
      throw error
    }
  }

  /// Turns this client's connection into a pipe and forgets it, so that closing the client leaves the pipe to its owner.
  private func handOver(to port: Int) async throws -> Tunnel {
    guard let connection = try await open() as? NWConnection else { throw RemoteError.unsupported }
    guard host?.capabilities.contains(.tunnel) == true else { throw RemoteError.unsupported }
    _ = try decodeAnswer(await direct(.tunnel(port: port), over: connection), as: Nothing.self)
    let early = buffer
    self.wire = nil
    buffer = Data()
    return Tunnel(connection: connection, early: early)
  }

  /// Opens a connection of its own for the subscription, so that requests are not held up behind it.
  public func watch(thread: String, known: String?) async throws -> any ThreadStream {
    try await subscription(.watch(thread), known: known)
  }

  /// A terminal is followed like a conversation.
  public func console(_ request: TerminalRequest, known: String?) async throws -> any ConsoleStream {
    try await subscription(.terminal(request), known: known)
  }

  /// A search is sent like a subscription.
  public func search(_ place: Place, _ query: SearchQuery) async throws -> any SearchStream {
    try await subscription(.find(.search(place, query)), known: nil)
  }

  /// A client of its own that carries the computer's lines for one request.
  private func subscription(_ request: Request, known: String?) async throws -> Client {
    let stream = Client(pairing: pairing, diagnostics: diagnostics)
    await stream.prefer(preferred)
    // Those that ended are forgotten here, which is the only time their number can grow.
    var open: [Client] = []
    for other in streams where await !other.closed { open.append(other) }
    // Listed before it connects, so that closing reaches it at every step.
    guard !closed else { throw RemoteError.unreachable }
    streams = open + [stream]
    do {
      try await stream.subscribe(to: request, known: known)
    } catch {
      await stream.close()
      throw error
    }
    return stream
  }

  /// The next line of the subscription this connection carries.
  public func next() async throws -> WatchLine {
    try await pushed(decodeWatchLine)
  }

  /// The next line of the terminal this connection follows.
  public func nextConsole() async throws -> ConsoleLine {
    try await pushed(decodeConsoleLine)
  }

  /// The next line of the search this connection carries.
  public func nextSearch() async throws -> SearchLine {
    try await pushed(decodeSearchLine)
  }

  /// Reads one line the computer sent by itself; a failure ends the subscription.
  private func pushed<Line: Sendable>(_ decode: @Sendable (Data) throws -> Line) async throws -> Line {
    guard !closed, let wire else { throw RemoteError.unreachable }
    do {
      return try decode(await readLine(from: wire, patience: Self.silencePatience))
    } catch let error as RemoteError {
      // A subscription the app closed itself was not lost.
      if !closed && !Task.isCancelled { diagnostics?.dropped(error == .garbled ? .garbled : .lost) }
      await close()
      throw error
    } catch {
      if !closed && !Task.isCancelled { diagnostics?.dropped(.lost) }
      await close()
      throw RemoteError.unreachable
    }
  }

  /// Tries this host first.
  private func prefer(_ address: String?) {
    preferred = address
  }

  /// Asks for something and its changes.
  private func subscribe(to request: Request, known: String?) async throws {
    let wire = try await open()
    guard let needed = request.capability, host?.capabilities.contains(needed) == true else { throw RemoteError.unsupported }
    do {
      try await write(request, over: wire, known: known)
    } catch {
      throw RemoteError.unreachable
    }
  }

  /// Connects and greets, sending no request. A connection that is still good is used as it is.
  public func greet() async throws -> HostInfo {
    guard !closed else { throw RemoteError.unreachable }
    _ = try await open()
    guard let host else { throw RemoteError.unreachable }
    return host
  }

  /// Drops the connection; what waits for an answer on it fails, and the next request opens a new one. `reason` is noted when
  /// the drop was not the app's own wish.
  private func disconnect(_ reason: ConnectionDrop? = nil) {
    if wire != nil, !closed, let reason { diagnostics?.dropped(reason) }
    wire?.cancel()
    wire = nil
    reading = nil
    buffer.removeAll()
    let failed = flight.values
    flight = [:]
    for pending in failed {
      pending.deadline?.cancel()
      pending.waiting?.resume(throwing: RemoteError.unreachable)
      release(pending.cost)
    }
  }

  /// The open connection, or a new one. Requests that arrive while it is being opened wait for the same one.
  private func open() async throws -> any Wire {
    if let opening { return try await opening.value }
    // One that carries requests is in use however long ago it was last answered.
    if let wire, wire.usable, !flight.isEmpty || answered.duration(to: .now) < Self.reusePatience { return wire }
    disconnect(wire?.usable == false ? .lost : .idle)
    let task = Task { try await self.establish() }
    opening = task
    defer { opening = nil }
    return try await task.value
  }

  /// A connection to the first host that answers and accepts the secret.
  private func establish() async throws -> any Wire {
    var hosts = pairing.hosts
    if let preferred, let at = hosts.firstIndex(of: preferred) {
      hosts.remove(at: at)
      hosts.insert(preferred, at: 0)
    }
    // Another computer may hold one of the addresses, so the next one is still tried; if none is the paired one, that is said.
    var impostor = false
    for address in hosts {
      // Closing may happen while an earlier host is tried.
      guard !closed else { break }
      let wire: any Wire
      do {
        wire = try await dial(address)
      } catch {
        let failure = error as? ConnectionFailure ?? .unreachable
        if failure == .certificate { impostor = true }
        diagnostics?.failed(address: address, failure)
        continue
      }
      // Or while this one was connecting, when there was nothing to cancel yet.
      guard !closed else {
        wire.cancel()
        break
      }
      self.wire = wire
      let asked = ContinuousClock.now
      do {
        let line = try await direct(.hello(token: pairing.token), over: wire)
        // An incompatible computer is given up here, before the request that asked for the connection is written.
        host = try decodeHello(line)
      } catch let error as RemoteError {
        let failure: ConnectionFailure =
          switch error {
          case .unpaired: .unpaired
          case .incompatible: .incompatible
          case .garbled: .garbled
          default: .unreachable
          }
        diagnostics?.failed(address: address, failure)
        disconnect()
        throw error
      } catch {
        diagnostics?.failed(address: address, .unreachable)
        disconnect()
        continue
      }
      diagnostics?.connected(address: address, roundTrip: asked.duration(to: .now))
      preferred = address
      return wire
    }
    throw impostor ? RemoteError.untrusted : RemoteError.unreachable
  }

  /// A TLS connection that accepts the paired computer's certificate and no other.
  private static func connect(to host: String, port: UInt16, pin: String, on queue: DispatchQueue) async throws -> NWConnection {
    let tls = NWProtocolTLS.Options()
    // Remembers that the certificate was refused, which the connection's own error does not tell apart.
    let mismatch = OSAllocatedUnfairLock(initialState: false)
    sec_protocol_options_set_verify_block(
      tls.securityProtocolOptions,
      { _, trust, complete in
        let trust = sec_trust_copy_ref(trust).takeRetainedValue()
        guard let leaf = (SecTrustCopyCertificateChain(trust) as? [SecCertificate])?.first else { return complete(false) }
        let digest = SHA256.hash(data: SecCertificateCopyData(leaf) as Data)
        let matches = digest.map { String(format: "%02x", $0) }.joined() == pin
        if !matches { mismatch.withLock { $0 = true } }
        complete(matches)
      }, queue)
    guard let port = NWEndpoint.Port(rawValue: port) else { throw RemoteError.unreachable }
    let connection = NWConnection(host: NWEndpoint.Host(host), port: port, using: NWParameters(tls: tls))
    // Nil once ready, otherwise why it did not get there.
    let (states, report) = AsyncStream.makeStream(of: ConnectionFailure?.self)
    connection.stateUpdateHandler = { state in
      switch state {
      case .ready: report.yield(nil)
      // Waiting means refused or no route; another host may do better.
      case .failed(let error), .waiting(let error): report.yield(Self.failure(error))
      case .cancelled: report.yield(.unreachable)
      default: break
      }
    }
    connection.start(queue: queue)
    let timeout = Task {
      try await Task.sleep(for: connectPatience)
      report.yield(.timeout)
    }
    defer { timeout.cancel() }
    var failure = ConnectionFailure.unreachable
    for await outcome in states {
      guard let outcome else { return connection }
      failure = outcome
      break
    }
    connection.cancel()
    throw mismatch.withLock({ $0 }) ? ConnectionFailure.certificate : failure
  }

  /// What the system's error means for the diagnostics.
  private static func failure(_ error: NWError) -> ConnectionFailure {
    switch error {
    case .tls: .tls
    case .dns: .name
    case .posix(.ECONNREFUSED): .refused
    case .posix(.ENETDOWN), .posix(.ENETUNREACH), .posix(.EHOSTUNREACH), .posix(.EHOSTDOWN): .noRoute
    case .posix(.ETIMEDOUT): .timeout
    default: .unreachable
    }
  }

  /// Writes one request line and reads one answer line, on a connection that carries nothing else.
  private func direct(_ request: Request, over wire: any Wire) async throws -> Data {
    // Cancelling the connection ends a send that would otherwise wait for ever.
    let patience = answerPatience
    let timeout = Task {
      try await Task.sleep(for: patience)
      wire.cancel()
    }
    defer { timeout.cancel() }
    try await write(request, over: wire, known: nil)
    return try await readLine(from: wire, patience: patience)
  }

  /// Writes one request line.
  private func write(_ request: Request, over wire: any Wire, known: String?) async throws {
    number += 1
    let line = try request.line(id: number, known: known)
    diagnostics?.sent(line.count)
    try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
      wire.send(line) { error in
        if let error { done.resume(throwing: error) } else { done.resume() }
      }
    }
  }

  /// Reads one line, giving the connection up when it takes longer than `patience` or the task is cancelled.
  private func readLine(from wire: any Wire, patience: Duration?) async throws -> Data {
    let timeout = patience.map { patience in
      Task {
        try await Task.sleep(for: patience)
        wire.cancel()
      }
    }
    defer { timeout?.cancel() }
    return try await withTaskCancellationHandler {
      while true {
        if let end = buffer.firstIndex(of: 0x0A) {
          let line = Data(buffer[buffer.startIndex..<end])
          buffer = Data(buffer[buffer.index(after: end)...])
          answered = .now
          diagnostics?.answered()
          return line
        }
        guard buffer.count < Self.answerLimit else { throw RemoteError.garbled }
        let data = try await wire.receive()
        // Bytes of a connection that was dropped meanwhile must not reach the next one.
        guard self.wire === wire else { throw RemoteError.unreachable }
        buffer.append(data)
        received = .now
        diagnostics?.received(data.count)
      }
    } onCancel: {
      wire.cancel()
    }
  }
}
