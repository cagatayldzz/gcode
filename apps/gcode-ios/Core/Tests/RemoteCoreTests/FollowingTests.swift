import Foundation
import Testing

@testable import RemoteCore

private let summary =
  #"{"id":"t","title":"T","project":"p","assistant":"x","status":"working","updated":1,"waiting":0,"unseen":false,"pinned":false}"#

private func entry(_ position: Int, _ text: String) -> String {
  #"{"kind":"reply","position":\#(position),"text":"\#(text)"}"#
}

private func snapshot(_ revision: String, writing: String, items: [String]) -> String {
  #"{"id":1,"revision":"\#(revision)","ok":{"summary":\#(summary),"items":[\#(items.joined(separator: ","))],"earlier":0,"#
    + #""writing":"\#(writing)","queued":[],"requests":[],"working":true,"branch":"main","changes":[]}}"#
}

private func change(_ from: String, _ cursor: String, _ fields: String) -> String {
  #"{"id":1,"change":{"from":"\#(from)","cursor":"\#(cursor)",\#(fields)}}"#
}

/// A subscription that gives the listed lines and then breaks off.
private actor ScriptedStream: ThreadStream {
  private var lines: [String]

  init(_ lines: [String]) {
    self.lines = lines
  }

  func next() async throws -> WatchLine {
    guard !lines.isEmpty else { throw RemoteError.unreachable }
    return try decodeWatchLine(Data(lines.removeFirst().utf8))
  }

  func close() {}
}

/// A computer with one script for each subscription. When they are used up it cannot subscribe, and is asked instead.
private actor ScriptedClient: RemoteCalling {
  private var scripts: [[String]]
  private(set) var cursors: [String?] = []
  private(set) var asked = 0

  init(_ scripts: [[String]]) {
    self.scripts = scripts
  }

  func watch(thread: String, known: String?) async throws -> any ThreadStream {
    cursors.append(known)
    guard !scripts.isEmpty else { throw RemoteError.unsupported }
    return ScriptedStream(scripts.removeFirst())
  }

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    asked += 1
    return .unchanged
  }

  func close() {}
}

/// Follows the scripts to their end and returns what is on screen then.
@MainActor private func follow(_ scripts: [[String]]) async -> (ThreadFeed, ScriptedClient) {
  let client = ScriptedClient(scripts)
  let session = Session(pairing: Pairing(hosts: ["a"], port: 1, token: "s", pin: ""), client: client)
  let feed = ThreadFeed()
  let task = Task { await session.follow("t", into: feed, retry: .milliseconds(1)) }
  while await client.asked == 0 { await Task.yield() }
  task.cancel()
  await task.value
  return (feed, client)
}

@MainActor @Test func aLongReplySurvivesADisconnect() async throws {
  let (feed, client) = await follow([
    [snapshot("a", writing: "One ", items: []), change("a", "b", #""writing":{"append":"two "}"#), #"{"id":1,"ping":true}"#],
    // Written on while the phone was away: the whole of it arrives once, in place of what was there.
    [snapshot("c", writing: "One two three ", items: []), change("c", "d", #""writing":{"append":"four"}"#)],
    [#"{"id":1,"unchanged":true}"#],
  ])
  #expect(feed.detail?.writing == "One two three four")
  #expect(feed.cursor == "d")
  #expect(await client.cursors == [nil, "b", "d", "d"])
}

@MainActor @Test func aGapBringsOneFreshSnapshot() async {
  let (feed, client) = await follow([
    [snapshot("a", writing: "x", items: []), change("lost", "c", #""writing":{"append":"z"}"#)],
    [snapshot("c", writing: "xyz", items: [])],
  ])
  #expect(feed.detail?.writing == "xyz")
  #expect(await client.cursors == [nil, nil, "c"])
}

@MainActor @Test func appliesChangesInOrder() async {
  let (feed, _) = await follow([
    [
      snapshot("a", writing: "Hel", items: [entry(0, "hi")]),
      change("a", "b", #""writing":{"set":""},"items":[\#(entry(1, "Hello"))],"earlier":0,"total":2,"queued":["next"]"#),
      change("b", "c", #""items":[],"earlier":0,"total":1,"working":false,"branch":null"#),
    ]
  ])
  #expect(feed.detail?.items.map(\.text) == ["hi"])
  #expect(feed.detail?.queued == ["next"])
  #expect(feed.detail?.working == false)
  #expect(feed.detail?.branch == nil)
  #expect(feed.cursor == "c")
}

@MainActor @Test func entriesThatDoNotAddUpAreAGap() async {
  let (_, client) = await follow([
    [snapshot("a", writing: "", items: []), change("a", "b", #""items":[\#(entry(2, "late"))],"earlier":0,"total":3"#)]
  ])
  #expect(await client.cursors == [nil, nil])
}

@MainActor @Test(.timeLimit(.minutes(1))) func aSubscriptionThatHadHeldIsOpenedAgainSoon() async {
  let client = ScriptedClient([[snapshot("a", writing: "", items: [])]])
  let session = Session(pairing: Pairing(hosts: ["a"], port: 1, token: "s", pin: ""), client: client)
  let feed = ThreadFeed()
  // The long pause would outlast the test, so only the short one can bring the second subscription.
  let task = Task { await session.follow("t", into: feed, retry: .seconds(600), soon: .milliseconds(1), settled: .zero) }
  while await client.cursors.count < 2 { await Task.yield() }
  task.cancel()
  await task.value
  #expect(await client.cursors == [nil, "a"])
}

@MainActor @Test func aComputerThatCannotSubscribeIsAsked() async {
  let (_, client) = await follow([])
  #expect(await client.asked > 0)
  #expect(await client.cursors == [nil])
}
