import Foundation
import Testing

@testable import RemoteCore

/// The answers and requests shared with the computer's tests, which hold its encoder and its reader against the same file.
private func fixtures() throws -> [String: Any] {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/wire.json"))
  return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
}

/// An answer line that carries this value.
private func answer(_ value: Any) throws -> Data {
  try JSONSerialization.data(withJSONObject: ["id": 1, "revision": "a", "ok": value])
}

/// Reads an answer that has to carry a value.
private func read<Value: Decodable & Sendable>(_ value: Any, as type: Value.Type) throws -> Value {
  guard case .value(let read, _) = try decodeAnswer(try answer(value), as: type) else { throw RemoteError.garbled }
  return read
}

/// The same content with a field nobody knows in every object, as a newer computer may send it.
private func extended(_ value: Any) -> Any {
  if let list = value as? [Any] { return list.map(extended) }
  guard let fields = value as? [String: Any] else { return value }
  var object = fields.mapValues(extended)
  object["added_later"] = ["nested": [1, 2]]
  return object
}

@Test func readsWhatTheComputerEncodes() throws {
  let fixtures = try fixtures()
  let overview = try read(try #require(fixtures["overview"]), as: Overview.self)
  #expect(overview.projects.map(\.name) == ["Sample"])
  #expect(overview.threads.first?.status == .approval)
  #expect(overview.threads.first?.pending == ["permission-1", "question-1", "plan-1"])
  let detail = try read(try #require(fixtures["thread"]), as: ThreadDetail.self)
  #expect(detail.items.map(\.kind) == [.user, .thought, .reply, .tool, .tool, .worked, .notice])
  #expect(detail.requests.map(\.kind) == [.permission, .question, .plan])
  // What an approval needs has arrived.
  #expect(detail.requests.first?.approvalRevision(loaded: nil) != nil)
  #expect(detail.changes.map(\.path) == ["README.md"])
}

@Test func fieldsOfANewerComputerChangeNothing() throws {
  let fixtures = try fixtures()
  let overview = try #require(fixtures["overview"])
  let thread = try #require(fixtures["thread"])
  #expect(try read(extended(overview), as: Overview.self) == read(overview, as: Overview.self))
  #expect(try read(extended(thread), as: ThreadDetail.self) == read(thread, as: ThreadDetail.self))
}

@MainActor @Test(arguments: [false, true])
func appliesTheChangeTheComputerSends(newer: Bool) throws {
  let fixtures = try fixtures()
  var change = try #require(fixtures["change"] as? [String: Any])
  (change["from"], change["cursor"]) = ("a", "b")
  var line: Any = ["id": 1, "change": change]
  if newer { line = extended(line) }
  let feed = ThreadFeed()
  feed.show(try read(try #require(fixtures["thread"]), as: ThreadDetail.self), revision: "a")

  try feed.take(try decodeWatchLine(try JSONSerialization.data(withJSONObject: line)))

  #expect(feed.detail == (try read(try #require(fixtures["later"]), as: ThreadDetail.self)))
}

@Test func writesTheRequestsTheComputerReads() throws {
  let requests: [Request] = [
    .overview, .thread("thread-1"), .watch("thread-1"), .send(thread: "thread-1", text: "Go on"),
    .start(project: "/sample", text: "Look around"), .input(thread: "thread-1", request: "permission-1"),
    .answer(thread: "thread-1", request: "permission-1", decision: .allow, revision: "abc"),
    .reply(thread: "thread-1", request: "question-1", answers: [(question: "Which?", answer: "A")]), .stop(thread: "thread-1"),
    .folder(.project("/sample"), path: ""), .file(.thread("thread-1"), path: "README.md"), .git(.project("/sample")),
    .terminals(project: "/sample"), .screen(project: "/sample", terminal: "1"),
  ]
  let expected = try #require(try fixtures()["requests"] as? [[String: Any]])
  #expect(requests.count == expected.count)
  for (request, expected) in zip(requests, expected) {
    let sent = try #require(try JSONSerialization.jsonObject(with: try request.line(id: 1)) as? [String: Any])
    #expect(NSDictionary(dictionary: sent) == NSDictionary(dictionary: expected))
  }
  // Every capability has its line above.
  #expect(Set(requests.compactMap(\.capability)) == Set(Capability.allCases))
}

@Test func refusesMalformedAnswers() throws {
  for malformed in try #require(try fixtures()["malformed"] as? [[String: String]]) {
    let name = try #require(malformed["case"])
    let line = Data(try #require(malformed["line"]).utf8)
    #expect(throws: RemoteError.garbled, "\(name)") {
      switch malformed["reader"] {
      case "overview": _ = try decodeAnswer(line, as: Overview.self)
      case "watch": _ = try decodeWatchLine(line)
      default: _ = try decodeAnswer(line, as: ThreadDetail.self)
      }
    }
  }
}
