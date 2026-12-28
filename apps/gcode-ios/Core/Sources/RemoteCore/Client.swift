import CryptoKit
import Foundation
import Network
import Security

/// What a session needs of the connection to a computer, so that tests can stand in for it.
public protocol RemoteCalling: Sendable {
  /// Sends a request and reads its answer.
  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value>
  /// Ends the connection for good: what waits fails and nothing is sent afterwards.
  func close() async
  /// What the computer said of itself; nil before it was greeted.
  var host: HostInfo? { get async }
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

/// The connection to the paired computer. Requests go one at a time; a broken connection is opened again by the next request.
public actor Client: RemoteCalling, ThreadStream, ConsoleStream, SearchStream {
  /// The longest a host is tried before the next one.
  private static let connectPatience: Duration = .seconds(5)
  /// The longest an answer is waited for, a little more than the computer takes to give up.
  private static let answerPatience: Duration = .seconds(25)
  /// The longest a subscription may stay silent. The computer says something every 15 seconds.
  private static let silencePatience: Duration = .seconds(40)
  /// The longest a connection is reused after its last answer. The computer closes one that was quiet for two minutes, and a
  /// request written into it then would be lost.
  private static let reusePatience: Duration = .seconds(60)
  /// The longest answer that is read.
  private static let answerLimit = 16 * 1024 * 1024

  private let pairing: Pairing
  private let queue = DispatchQueue(label: "remote-client")
  private var connection: NWConnection?
  private var buffer = Data()
  private var number = 0
  /// The request in flight, which the next one waits for.
  private var last: Task<Void, Never>?
  /// The host that answered last, tried first.
  private var preferred: String?
  /// What the computer said of itself when it was last greeted; kept while the connection is closed.
  public private(set) var host: HostInfo?
  /// Set once the pairing is given up, so that a waiting request cannot open the connection again.
  private var closed = false
  /// When the connection was last answered.
  private var answered = ContinuousClock.now
  /// The connections of the subscriptions, which end with this one.
  private var streams: [Client] = []

  public init(pairing: Pairing) {
    self.pairing = pairing
  }

  /// Sends a request and reads its answer.
  public func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String? = nil) async throws -> Answer<Value> {
    let previous = last
    let task = Task { () async throws -> Answer<Value> in
      await previous?.value
      return try await self.perform(request, as: type, known: known)
    }
    last = Task { _ = try? await task.value }
    return try await task.value
  }

  /// Closes the connection and refuses every later request, subscriptions included.
  public func close() async {
    closed = true
    disconnect()
    let open = streams
    streams = []
    for stream in open { await stream.close() }
  }

  /// A client of its own for the same computer. One made after closing is closed already.
  public func dedicated() async -> any RemoteCalling {
    let other = Client(pairing: pairing)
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
    let other = Client(pairing: pairing)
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
    let connection = try await open()
    guard host?.capabilities.contains(.tunnel) == true else { throw RemoteError.unsupported }
    _ = try decodeAnswer(await exchange(.tunnel(port: port), over: connection, known: nil), as: Nothing.self)
    let early = buffer
    self.connection = nil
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
    let stream = Client(pairing: pairing)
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
    guard !closed, let connection else { throw RemoteError.unreachable }
    do {
      return try decode(await readLine(from: connection, patience: Self.silencePatience))
    } catch let error as RemoteError {
      await close()
      throw error
    } catch {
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
    let connection = try await open()
    guard let needed = request.capability, host?.capabilities.contains(needed) == true else { throw RemoteError.unsupported }
    do {
      try await write(request, over: connection, known: known)
    } catch {
      throw RemoteError.unreachable
    }
  }

  /// Drops the connection; the next request opens a new one.
  private func disconnect() {
    connection?.cancel()
    connection = nil
    buffer.removeAll()
  }

  /// One exchange over the open connection, opening it first when needed.
  private func perform<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    let before = self.connection
    let connection = try await open()
    // A connection kept from an earlier request may have been lost unnoticed, which only using it shows.
    let kept = connection === before
    // Checked after the greeting and before anything is written. The connection stays usable.
    if let needed = request.capability, host?.capabilities.contains(needed) != true { throw RemoteError.unsupported }
    do {
      return try decodeAnswer(await exchange(request, over: connection, known: known), as: type)
    } catch let error as RemoteError {
      // A refusal leaves the connection usable.
      if case .refused = error { throw error }
      disconnect()
      throw error
    } catch {
      disconnect()
      // Asked once more on a new connection, but only what changes nothing: a message or a decision may have arrived.
      if kept, Self.onlyReads(request) { return try await perform(request, as: type, known: known) }
      throw RemoteError.unreachable
    }
  }

  /// Whether sending the request twice does nothing more than sending it once.
  private static func onlyReads(_ request: Request) -> Bool {
    switch request {
    case .overview, .thread, .input, .previews, .extensions, .notes, .note, .devices, .frame, .language, .buffer, .history, .version, .find(.preview), .find(.plan): true
    default: false
    }
  }

  /// The open connection, or a new one to the first host that answers and accepts the secret.
  private func open() async throws -> NWConnection {
    if let connection, connection.state == .ready, answered.duration(to: .now) < Self.reusePatience { return connection }
    disconnect()
    var hosts = pairing.hosts
    if let preferred, let at = hosts.firstIndex(of: preferred) {
      hosts.remove(at: at)
      hosts.insert(preferred, at: 0)
    }
    for address in hosts {
      // Closing may happen while an earlier host is tried.
      guard !closed else { break }
      guard let connection = try? await connect(to: address) else { continue }
      // Or while this one was connecting, when there was nothing to cancel yet.
      guard !closed else {
        connection.cancel()
        break
      }
      self.connection = connection
      do {
        let line = try await exchange(.hello(token: pairing.token), over: connection, known: nil)
        // An incompatible computer is given up here, before the request that asked for the connection is written.
        host = try decodeHello(line)
      } catch let error as RemoteError {
        disconnect()
        throw error
      } catch {
        disconnect()
        continue
      }
      preferred = address
      return connection
    }
    throw RemoteError.unreachable
  }

  /// A TLS connection that accepts the paired computer's certificate and no other.
  private func connect(to host: String) async throws -> NWConnection {
    let tls = NWProtocolTLS.Options()
    let pin = pairing.pin
    sec_protocol_options_set_verify_block(
      tls.securityProtocolOptions,
      { _, trust, complete in
        let trust = sec_trust_copy_ref(trust).takeRetainedValue()
        guard let leaf = (SecTrustCopyCertificateChain(trust) as? [SecCertificate])?.first else { return complete(false) }
        let digest = SHA256.hash(data: SecCertificateCopyData(leaf) as Data)
        complete(digest.map { String(format: "%02x", $0) }.joined() == pin)
      }, queue)
    guard let port = NWEndpoint.Port(rawValue: pairing.port) else { throw RemoteError.unreachable }
    let connection = NWConnection(host: NWEndpoint.Host(host), port: port, using: NWParameters(tls: tls))
    let (states, report) = AsyncStream.makeStream(of: Bool.self)
    connection.stateUpdateHandler = { state in
      switch state {
      case .ready: report.yield(true)
      // Waiting means refused or no route; another host may do better.
      case .failed, .cancelled, .waiting: report.yield(false)
      default: break
      }
    }
    connection.start(queue: queue)
    let timeout = Task {
      try await Task.sleep(for: Self.connectPatience)
      report.yield(false)
    }
    defer { timeout.cancel() }
    for await ready in states {
      if ready { return connection }
      break
    }
    connection.cancel()
    throw RemoteError.unreachable
  }

  /// Writes one request line and reads one answer line.
  private func exchange(_ request: Request, over connection: NWConnection, known: String?) async throws -> Data {
    // Cancelling the connection ends a send that would otherwise wait for ever.
    let timeout = Task {
      try await Task.sleep(for: Self.answerPatience)
      connection.cancel()
    }
    defer { timeout.cancel() }
    try await write(request, over: connection, known: known)
    return try await readLine(from: connection, patience: Self.answerPatience)
  }

  /// Writes one request line.
  private func write(_ request: Request, over connection: NWConnection, known: String?) async throws {
    number += 1
    let line = try request.line(id: number, known: known)
    try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
      connection.send(
        content: line,
        completion: .contentProcessed { error in
          if let error { done.resume(throwing: error) } else { done.resume() }
        })
    }
  }

  /// Reads one line, giving the connection up when it takes too long or the task is cancelled.
  private func readLine(from connection: NWConnection, patience: Duration) async throws -> Data {
    let timeout = Task {
      try await Task.sleep(for: patience)
      connection.cancel()
    }
    defer { timeout.cancel() }
    return try await withTaskCancellationHandler {
      while true {
        if let end = buffer.firstIndex(of: 0x0A) {
          let line = Data(buffer[buffer.startIndex..<end])
          buffer = Data(buffer[buffer.index(after: end)...])
          answered = .now
          return line
        }
        guard buffer.count < Self.answerLimit else { throw RemoteError.garbled }
        buffer.append(try await receive(from: connection))
      }
    } onCancel: {
      connection.cancel()
    }
  }

  /// The next bytes that arrive.
  private func receive(from connection: NWConnection) async throws -> Data {
    try await withCheckedThrowingContinuation { done in
      connection.receive(minimumIncompleteLength: 1, maximumLength: 256 * 1024) { data, _, _, error in
        if let data, !data.isEmpty {
          done.resume(returning: data)
        } else {
          done.resume(throwing: error ?? NWError.posix(.ECONNRESET))
        }
      }
    }
  }
}
