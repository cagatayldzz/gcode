import Foundation
import Testing

@testable import RemoteCore

/// The answers shared with the computer's tests, which compare what it sends with the same file.
private func fixture<Value: Decodable & Sendable>(_ name: String, as type: Value.Type) throws -> Value {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/issues.json"))
  let all = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
  let line = try JSONSerialization.data(withJSONObject: ["id": 1, "revision": "a", "ok": try #require(all[name])])
  guard case .value(let value, _) = try decodeAnswer(line, as: type) else { throw RemoteError.garbled }
  return value
}

@Test func readsTheRepositoriesAndIssuesTheComputerSends() throws {
  let repositories = try fixture("repositories", as: IssueRepositories.self)
  #expect(repositories.repositories.map(\.repository) == ["octo/app"])
  #expect(repositories.providers.map(\.service) == ["GitHub"])
  let list = try fixture("issues", as: IssueList.self)
  #expect(list.write == true && list.issues.map(\.number) == [7] && !list.more)
  let detail = try fixture("issue", as: IssueDetail.self)
  #expect(detail.comments.map(\.body) == ["Seen it"])
  #expect(detail.task.hasPrefix("Work on this issue.\n\nIssue #7: "))
  #expect(detail.closeReasons && detail.write == true)
}

@Test func changesKeepTheirOperationAndEachIssueItsLane() {
  let comment = Request.tracker(.comment(project: "/p", number: 7, text: "x"))
  #expect(comment.effect == .write(lane: "issue:/p:7", keeps: true))
  #expect(Request.tracker(.create(project: "/p", title: "t", body: "", labels: [])).effect == .write(lane: "issues:/p", keeps: true))
  #expect(Request.tracker(.show(project: "/p", number: 7)).effect == .read)
}

@Test func onlyTheChangedPartsOfAnIssueAreSent() throws {
  let line = try Request.tracker(.edit(project: "/p", number: 7, seen: "r", title: nil, body: "new", labels: nil)).line(id: 1)
  let sent = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
  #expect(sent["method"] as? String == "edit_issue")
  #expect(sent["body"] as? String == "new" && sent["title"] == nil && sent["labels"] == nil)
}

@Test func theTaskComesFirstAndKeepsWhatWasWritten() {
  #expect(issueDraft(task: "Task", existing: "") == "Task")
  #expect(issueDraft(task: "Task", existing: "Mine") == "Task\n\nMine")
  #expect(issueDraft(task: "Task", existing: "Task\n\nMine") == "Task\n\nMine")
  #expect(issueLabels(" bug, ,ui ") == ["bug", "ui"])
}
