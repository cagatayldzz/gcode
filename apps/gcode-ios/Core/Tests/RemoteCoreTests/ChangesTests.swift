import Foundation
import Testing

@testable import RemoteCore

/// The answers shared with the computer's tests.
private func fixture(_ name: String) throws -> String {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/git.json"))
  let all = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
  let value = try JSONSerialization.data(withJSONObject: try #require(all[name]))
  return String(decoding: value, as: UTF8.self)
}

/// A computer that answers each method with what the test lined up.
private actor Computer: RemoteCalling {
  private(set) var sent: [[String: Any]] = []
  private var answers: [String: [String]]

  init(_ answers: [String: [String]]) { self.answers = answers }

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    let object = try #require(try JSONSerialization.jsonObject(with: request.line(id: 0)) as? [String: Any])
    sent.append(object)
    let method = object["method"] as? String ?? ""
    guard var waiting = answers[method], !waiting.isEmpty else { throw RemoteError.unreachable }
    let value = waiting.count > 1 ? waiting.removeFirst() : waiting[0]
    answers[method] = waiting
    return try decodeAnswer(Data(#"{"id":0,"revision":"r","ok":\#(value)}"#.utf8), as: type)
  }

  func close() {}
  var methods: [String] { sent.compactMap { $0["method"] as? String } }
  func field(_ name: String, of method: String) -> String? {
    sent.first { $0["method"] as? String == method }?[name] as? String
  }
}

@MainActor private func panel(_ computer: Computer) -> (Session, ChangesPanel) {
  let session = Session(pairing: Pairing(hosts: ["a"], port: 1, token: "secret", pin: ""), client: computer)
  return (session, session.changes(for: .project("/sample")))
}

@MainActor @Test func previewsNameWhatWasRead() async throws {
  let computer = Computer(["git_status": [try fixture("status")]])
  let (session, panel) = panel(computer)
  await panel.refresh()
  let status = try #require(panel.status)
  #expect(status.pushAction == .push(branch: "main", head: status.head, remote: "origin", remoteBranch: "main"))
  #expect(status.pullAction == nil)
  #expect(status.commit(summary: "  ", description: "") == nil)
  #expect(
    status.commit(summary: "Change", description: "")
      == .commit(summary: "Change", description: "", branch: "main", head: status.head, index: status.index))
  // The same pairing keeps the same panel, with what was written in it.
  panel.summary = "Kept"
  #expect(session.changes(for: .project("/sample")).summary == "Kept")
}

@MainActor @Test func aStaleSelectionMovesNothingAndSaysSo() async throws {
  let computer = Computer(["git_stage": [try fixture("refused")], "git_status": [try fixture("status")]])
  let (session, panel) = panel(computer)
  defer { _ = session }
  let diff = try JSONDecoder().decode(GitDiff.self, from: Data(try fixture("diff").utf8))
  #expect(await panel.stage("src/new.rs", .unstaged, of: diff, hunks: [0]) == false)
  #expect(panel.failed)
  #expect(panel.notice?.contains("changed since") == true)
  #expect(await computer.field("revision", of: "git_stage") == diff.revision)
}

@MainActor @Test func followsATaskAndKeepsWhatWasTyped() async throws {
  let computer = Computer([
    "git_run": [try fixture("running")], "git_task": [try fixture("running"), try fixture("message")],
    "git_status": [try fixture("status")],
  ])
  let (session, panel) = panel(computer)
  defer { _ = session }
  let writing = Task { await panel.run(.message(index: "i", reviewed: false)) }
  while !panel.busy { await Task.yield() }
  panel.summary = "My own words"
  await writing.value
  #expect(!panel.busy)
  #expect(panel.summary == "My own words")
  // The task asked about is the one that was started.
  #expect(await computer.field("task", of: "git_run") == (await computer.field("task", of: "git_task")))
}

@MainActor @Test func showsCredentialsBeforeAMessageAndForgottenTasks() async throws {
  let computer = Computer(["git_run": [try fixture("review"), try fixture("unknown")], "git_status": [try fixture("status")]])
  let (session, panel) = panel(computer)
  defer { _ = session }
  await panel.run(.message(index: "i", reviewed: false))
  #expect(panel.findings?.map(\.file) == ["src/staged.rs"])
  await panel.run(.fetch(remote: "origin"))
  #expect(panel.failed)
  #expect(panel.notice?.contains("no longer knows") == true)
}
