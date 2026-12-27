import Foundation
import Testing

@testable import RemoteCore

/// A computer that answers only when the test says so.
private actor DelayedClient: RemoteCalling {
  /// The method and known revision of every request that was sent.
  private(set) var sent: [(method: String, known: String?)] = []
  private(set) var closed = false
  private var waiting: [CheckedContinuation<Data, Error>] = []

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    let object = try JSONSerialization.jsonObject(with: request.line(id: 0)) as? [String: Any]
    sent.append((object?["method"] as? String ?? "", known))
    let line = try await withCheckedThrowingContinuation { waiting.append($0) }
    return try decodeAnswer(line, as: type)
  }

  // Leaves what waits unanswered, so that a test can still deliver a success that was already on its way.
  func close() {
    closed = true
  }

  /// Waits until a request is pending.
  func arrival() async {
    while waiting.isEmpty { await Task.yield() }
  }

  /// Answers the oldest pending request with a line.
  func answer(_ line: String) async {
    await arrival()
    waiting.removeFirst().resume(returning: Data(line.utf8))
  }

  /// Fails the oldest pending request.
  func fail() async {
    await arrival()
    waiting.removeFirst().resume(throwing: RemoteError.unreachable)
  }
}

/// A list with one project of the given name.
private func overview(_ name: String) -> String {
  #"{"revision":"\#(name)","ok":{"projects":[{"path":"/\#(name)","name":"\#(name)"}],"threads":[]}}"#
}

private let detail = """
  {"revision":"d","ok":{"summary":{"id":"t","title":"T","project":"p","assistant":"x","status":"open","updated":1,"waiting":0,\
  "unseen":false,"pinned":false},"items":[],"earlier":0,"writing":"","queued":[],"requests":[],"working":false,"branch":null,\
  "changes":[]}}
  """

private let started = #"{"revision":"","ok":{"thread":"t"}}"#

/// A session on a computer of its own.
@MainActor private func paired(_ host: String) -> (Session, DelayedClient) {
  let client = DelayedClient()
  let pairing = Pairing(hosts: [host], port: 1, token: "secret", pin: "")
  return (Session(pairing: pairing, client: client), client)
}

/// Whether the late outcome is a success or a failure.
private func deliver(_ success: Bool, _ line: String, to client: DelayedClient) async {
  if success { await client.answer(line) } else { await client.fail() }
}

@MainActor @Test(arguments: [true, false])
func aLateListDoesNotReachTheNextPairing(success: Bool) async {
  let (a, first) = paired("a")
  let pending = Task { await a.refresh() }
  await first.arrival()
  a.close()
  let (b, second) = paired("b")
  let current = Task { await b.refresh() }
  await second.answer(overview("b"))
  await current.value

  await deliver(success, overview("a"), to: first)
  await pending.value

  #expect(a.overview == nil && a.problem == nil)
  #expect(b.overview?.projects.map(\.name) == ["b"] && b.problem == nil)
  // The revision the next look names is still the one of the new computer.
  let again = Task { await b.refresh() }
  await second.answer(#"{"unchanged":true}"#)
  await again.value
  #expect(await second.sent.map(\.known) == [nil, "b"])
}

@MainActor @Test(arguments: [true, false])
func aLateConversationIsDropped(success: Bool) async {
  let (session, client) = paired("a")
  let pending = Task { await session.look(at: "t", known: nil) }
  await client.arrival()
  session.close()

  await deliver(success, detail, to: client)

  #expect(await pending.value == nil)
  #expect(session.problem == nil)
}

@MainActor @Test(arguments: [true, false])
func aLateStartOpensNothing(success: Bool) async {
  let (session, client) = paired("a")
  let pending = Task { await session.start(project: "/a", text: "go") }
  await client.arrival()
  session.close()

  await deliver(success, started, to: client)

  #expect(await pending.value == nil)
  #expect(session.failure == nil)
  #expect(await client.sent.map(\.method) == ["start"])
}

@MainActor @Test func aStartCutOffWhileTheListIsReadOpensNothing() async {
  let (session, client) = paired("a")
  let pending = Task { await session.start(project: "/a", text: "go") }
  await client.answer(started)
  await client.arrival()
  session.close()

  await client.answer(overview("a"))

  #expect(await pending.value == nil)
  #expect(session.overview == nil)
}

@MainActor @Test(arguments: [true, false])
func aLateActionSaysNothing(success: Bool) async {
  let (session, client) = paired("a")
  let pending = Task { await session.perform(.stop(thread: "t")) }
  await client.arrival()
  session.close()

  await deliver(success, #"{"revision":"","ok":{}}"#, to: client)

  #expect(await pending.value == false)
  #expect(session.failure == nil)
}

@MainActor @Test func aClosedSessionSendsNothing() async {
  let (session, client) = paired("a")
  session.close()
  while await !client.closed { await Task.yield() }

  await session.refresh()
  #expect(await session.look(at: "t", known: nil) == nil)
  #expect(await session.perform(.stop(thread: "t")) == false)
  #expect(await session.start(project: "/a", text: "go") == nil)
  #expect(await client.sent.isEmpty)
}

/// A refused pairing is not mistaken for a computer that is asleep or offline, and an answer clears both.
@MainActor @Test func aRefusedPairingIsToldApartFromAnUnreachableComputer() async {
  let (session, client) = paired("a")
  let asleep = Task { await session.refresh() }
  await client.fail()
  await asleep.value
  #expect(session.problem != nil && !session.unpaired)

  let refused = Task { await session.refresh() }
  await client.answer(#"{"id":1,"error":"x","code":"unpaired"}"#)
  await refused.value
  #expect(session.unpaired)

  let accepted = Task { await session.refresh() }
  await client.answer(overview("a"))
  await accepted.value
  #expect(session.problem == nil && !session.unpaired)
}
