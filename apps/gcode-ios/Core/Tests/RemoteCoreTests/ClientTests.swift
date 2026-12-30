import Foundation
import Testing

@testable import RemoteCore

/// A request as the fake computer reads it.
private struct Sent: Sendable {
  let id: Int
  let method: String
  let operation: String?
  let request: Int?
  /// The connection that carried it, counted from 0.
  let connection: Int
}

/// The computer's end of the connections of one client. It greets by itself; every other request waits until the test answers it.
private final class FakeHost: @unchecked Sendable {
  private let lock = NSLock()
  private var capabilities: [String]
  private var ledger = "first"
  private var wires: [FakeWire] = []
  private var requests: [Sent] = []
  private var reachable = true

  init(capabilities: [String]) {
    self.capabilities = capabilities
  }

  var sent: [Sent] { lock.withLock { requests } }
  var connections: Int { lock.withLock { wires.count } }

  func client(patience: Duration = .seconds(30), operations: URL? = nil) -> Client {
    Client(pairing: Pairing(hosts: ["a"], port: 1, token: "s", pin: ""), answerPatience: patience, operations: operations) { _ in
      try self.accept()
    }
  }

  private func accept() throws -> any Wire {
    try lock.withLock {
      guard reachable else { throw RemoteError.unreachable }
      let wire = FakeWire(host: self, number: wires.count)
      wires.append(wire)
      return wire
    }
  }

  fileprivate func take(_ data: Data, on wire: FakeWire) {
    let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
    let sent = Sent(
      id: object["id"] as? Int ?? 0, method: object["method"] as? String ?? "", operation: object["operation"] as? String,
      request: object["request"] as? Int, connection: wire.number)
    if sent.method == "hello" {
      let (names, ledger) = lock.withLock { (capabilities, ledger) }
      let listed = names.map { "\"\($0)\"" }.joined(separator: ",")
      wire.deliver(#"{"id":\#(sent.id),"ok":{"version":1,"capabilities":[\#(listed)],"ledger":"\#(ledger)"}}"#)
      return
    }
    lock.withLock { requests.append(sent) }
  }

  /// The request of this number, counted from 0, once it has arrived.
  func request(_ number: Int) async -> Sent {
    while sent.count <= number { try? await Task.sleep(for: .milliseconds(1)) }
    return sent[number]
  }

  func answer(_ sent: Sent, _ fields: String = #""revision":"r","ok":{}"#) {
    lock.withLock { wires[sent.connection] }.deliver("{\"id\":\(sent.id),\(fields)}")
  }

  /// Loses the connection that carried a request, its answer with it.
  func drop(_ sent: Sent) {
    lock.withLock { wires[sent.connection] }.cancel()
  }

  func setReachable(_ value: Bool) {
    lock.withLock { reachable = value }
  }

  /// As after a restart of the computer's app, which forgets its operations.
  func restart() {
    lock.withLock { ledger = "second" }
  }
}

private final class FakeWire: Wire, @unchecked Sendable {
  let number: Int
  private let host: FakeHost
  private let lines: AsyncStream<Data>
  private let arrive: AsyncStream<Data>.Continuation
  private var iterator: AsyncStream<Data>.Iterator
  private let lock = NSLock()
  private var cancelled = false

  init(host: FakeHost, number: Int) {
    self.host = host
    self.number = number
    (lines, arrive) = AsyncStream.makeStream(of: Data.self)
    iterator = lines.makeAsyncIterator()
  }

  var usable: Bool { lock.withLock { !cancelled } }

  func send(_ data: Data, done: @escaping @Sendable (Error?) -> Void) {
    guard usable else { return done(RemoteError.unreachable) }
    host.take(data, on: self)
    done(nil)
  }

  // Only one reader at a time asks, as with a connection.
  func receive() async throws -> Data {
    var next = iterator
    let data = await next.next()
    iterator = next
    guard let data else { throw RemoteError.unreachable }
    return data
  }

  func deliver(_ line: String) {
    arrive.yield(Data((line + "\n").utf8))
  }

  func cancel() {
    lock.withLock { cancelled = true }
    arrive.finish()
  }
}

private let capable = ["overview", "thread", "send", "start", "stop", "multiplex", "operations"]
private let earlier = ["overview", "thread", "send", "start", "stop"]
private let started = #""revision":"r","ok":{"thread":"new"}"#

private func stop(_ client: Client) async throws {
  _ = try await client.call(.stop(thread: "t"), as: Nothing.self, known: nil)
}

private func send(_ client: Client, _ text: String = "go") async throws {
  _ = try await client.call(.send(thread: "t", text: text), as: Nothing.self, known: nil)
}

private func read(_ client: Client) async throws {
  _ = try await client.call(.overview, as: Nothing.self, known: nil)
}

/// The error a change ends with.
private func failure(_ work: () async throws -> Void) async -> RemoteError? {
  do {
    try await work()
    return nil
  } catch {
    return error as? RemoteError
  }
}

@Test(.timeLimit(.minutes(1))) func aDelayedReadDoesNotBlockStop() async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client()
  let list = Task { try await read(client) }
  let pending = await host.request(0)
  let stopping = Task { try await stop(client) }
  let stopped = await host.request(1)
  #expect(stopped.method == "stop" && stopped.connection == pending.connection)
  // Answered out of order, each reaches the one who asked.
  host.answer(stopped)
  try await stopping.value
  host.answer(pending)
  try await list.value
}

@Test(.timeLimit(.minutes(1))) func readsNeverTakeThePlaceOfAStop() async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client()
  let reads = (0..<6).map { _ in Task { try await read(client) } }
  _ = await host.request(3)
  let stopping = Task { try await stop(client) }
  let stopped = await host.request(4)
  #expect(stopped.method == "stop")
  host.answer(stopped)
  try await stopping.value
  // The two that waited go out as places come free.
  for number in [0, 1, 2, 3, 5, 6] { host.answer(await host.request(number)) }
  for task in reads { try await task.value }
}

@Test(.timeLimit(.minutes(1))) func changesOfOneConversationKeepTheirOrder() async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client()
  let first = Task { try await send(client) }
  let message = await host.request(0)
  let second = Task { try await stop(client) }
  try await Task.sleep(for: .milliseconds(50))
  #expect(host.sent.count == 1)
  host.answer(message)
  let stopped = await host.request(1)
  host.answer(stopped)
  try await first.value
  try await second.value
}

@Test(.timeLimit(.minutes(1)), arguments: ["start", "send"])
func aLostReplyIsAskedForAgainUnderTheSameOperation(method: String) async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client()
  let work = Task {
    if method == "start" {
      _ = try await client.call(.start(project: "/a", text: "go"), as: Started.self, known: nil)
    } else {
      try await send(client)
    }
  }
  let first = await host.request(0)
  host.drop(first)
  let again = await host.request(1)
  #expect(again.method == method && first.operation != nil && again.operation == first.operation)
  #expect(again.connection == first.connection + 1)
  host.answer(again, started)
  try await work.value
  #expect(host.sent.count == 2)
}

@Test(.timeLimit(.minutes(1))) func aLaterTryOfAnUnsettledMessageKeepsItsOperation() async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client()
  let work = Task { await failure { try await send(client) } }
  let first = await host.request(0)
  // Gone for longer than the client tries by itself.
  host.setReachable(false)
  host.drop(first)
  #expect(await work.value == .uncertain)
  host.setReachable(true)
  let retry = Task { try await send(client) }
  let again = await host.request(1)
  #expect(again.operation == first.operation)
  host.answer(again)
  try await retry.value
  // Settled, so the same words are a new message.
  let next = Task { try await send(client) }
  let third = await host.request(2)
  #expect(third.operation != first.operation)
  host.answer(third)
  try await next.value
}

@Test(.timeLimit(.minutes(1))) func aRestartedComputerIsNotSentTheMessageAgain() async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client()
  let work = Task { await failure { try await send(client) } }
  let first = await host.request(0)
  host.restart()
  host.drop(first)
  #expect(await work.value == .unconfirmed)
  #expect(host.sent.count == 1)
  // Having been told to look, the user may send it.
  let retry = Task { try await send(client) }
  let again = await host.request(1)
  #expect(again.operation != first.operation)
  host.answer(again)
  try await retry.value
}

@Test(.timeLimit(.minutes(1))) func aSilentComputerLeavesTheOutcomeOpen() async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client(patience: .milliseconds(100))
  let work = Task { await failure { try await send(client) } }
  #expect(await work.value == .uncertain)
  #expect(host.sent.count == 2 && host.sent[0].operation == host.sent[1].operation)
}

@Test(.timeLimit(.minutes(1))) func anEarlierComputerIsSentOneAtATimeAndNothingTwice() async throws {
  let host = FakeHost(capabilities: earlier)
  let client = host.client()
  let list = Task { try await read(client) }
  let pending = await host.request(0)
  let work = Task { await failure { try await send(client) } }
  try await Task.sleep(for: .milliseconds(50))
  #expect(host.sent.count == 1)
  host.answer(pending)
  try await list.value
  let message = await host.request(1)
  #expect(message.operation == nil)
  host.drop(message)
  #expect(await work.value == .unconfirmed)
  #expect(host.sent.count == 2)
}

@Test(.timeLimit(.minutes(1))) func aCancelledReadIsGivenUpAndTheComputerTold() async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client()
  let list = Task { try await read(client) }
  let pending = await host.request(0)
  list.cancel()
  await #expect(throws: CancellationError.self) { try await list.value }
  let cancel = await host.request(1)
  #expect(cancel.method == "cancel" && cancel.request == pending.id)
  // The late answer is taken and dropped, and the connection goes on.
  host.answer(pending)
  let next = Task { try await stop(client) }
  let stopped = await host.request(2)
  host.answer(stopped)
  try await next.value
  #expect(host.connections == 1)
}

@Test(.timeLimit(.minutes(1)), arguments: ["start", "send"])
func anEndedAppAsksAboutItsUnansweredChange(method: String) async throws {
  let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: folder) }
  let file = folder.appending(path: "operations.json")
  let host = FakeHost(capabilities: capable)
  let change = { @Sendable (client: Client) in
    if method == "start" {
      _ = try await client.call(.start(project: "/a", text: "secret words"), as: Started.self, known: nil)
    } else {
      try await send(client, "secret words")
    }
  }
  // The first app is ended while it waits: its request is written and never answered to it.
  let ended = host.client(operations: file)
  let lost = Task { try await change(ended) }
  let first = await host.request(0)
  let kept = try String(contentsOf: file, encoding: .utf8)
  #expect(kept.contains(try #require(first.operation)) && !kept.contains("secret words"))

  let opened = host.client(operations: file)
  let retry = Task { try await change(opened) }
  let again = await host.request(1)
  #expect(again.operation == first.operation)
  host.answer(again, started)
  try await retry.value
  // Settled, so nothing is left to ask about.
  #expect(!(try String(contentsOf: file, encoding: .utf8)).contains(try #require(first.operation)))
  host.answer(first, started)
  try await lost.value
}

@Test(.timeLimit(.minutes(1))) func theSameMessageAskedTwiceAtOnceIsSentOnce() async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client()
  let first = Task { try await send(client) }
  let message = await host.request(0)
  let second = Task { try await send(client) }
  try await Task.sleep(for: .milliseconds(50))
  host.answer(message)
  try await first.value
  try await second.value
  #expect(host.sent.count == 1)
}

@Test(.timeLimit(.minutes(1))) func theSameMessageAfterAnotherOneIsMeantAgain() async throws {
  let host = FakeHost(capabilities: capable)
  let client = host.client()
  var work: [Task<Void, Error>] = []
  for text in ["a", "b", "a"] {
    work.append(Task { try await send(client, text) })
    // Each is in its place before the next is asked.
    try await Task.sleep(for: .milliseconds(30))
  }
  var operations: [String?] = []
  for number in 0..<3 {
    let message = await host.request(number)
    operations.append(message.operation)
    host.answer(message)
  }
  for task in work { try await task.value }
  #expect(Set(operations).count == 3)
}

@Test(.timeLimit(.minutes(1))) func aLostAnswerToACommentDoesNotMakeASecondOne() async throws {
  let host = FakeHost(capabilities: capable + ["comment_issue"])
  let client = host.client()
  let request = Request.tracker(.comment(project: "/p", number: 7, text: "Seen it"))
  let work = Task { _ = try await client.call(request, as: Nothing.self, known: nil) }
  let first = await host.request(0)
  host.drop(first)
  let again = await host.request(1)
  #expect(again.method == "comment_issue" && first.operation != nil && again.operation == first.operation)
  host.answer(again)
  try await work.value
  #expect(host.sent.count == 2)
}
