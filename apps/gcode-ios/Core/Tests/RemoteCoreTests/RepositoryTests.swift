import Foundation
import Testing

@testable import RemoteCore

/// A fixture shared with the computer's tests.
private func shared(_ name: String) throws -> [String: Any] {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/\(name)"))
  return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
}

private func read<Value: Decodable & Sendable>(_ name: String, as type: Value.Type) throws -> Value {
  let value = try #require(try shared("repository.json")[name])
  let line = try JSONSerialization.data(withJSONObject: ["id": 1, "revision": "a", "ok": value])
  guard case .value(let read, _) = try decodeAnswer(line, as: type) else { throw RemoteError.garbled }
  return read
}

@Test func writesTheRepositoryRequestsTheComputerReads() throws {
  let compared = RepositoryRequest.Compared(branch: "topic", remote: nil, current: "main", head: "abc", target: "def")
  let project = "/sample"
  let requests: [RepositoryRequest] = [
    .graph(project: project, offset: 200, bookmarked: false), .search(project: project, query: "fix", content: true),
    .commit(project: project, id: "abc"), .bookmark(project: project, commit: "abc", bookmarked: true), .branches(project: project),
    .create(project: project, name: "topic", carry: .bring),
    .switchBranch(project: project, name: "topic", current: "main", carry: .leave),
    .compare(project: project, branch: "topic", remote: "origin"), .merge(project: project, compared: compared),
    .rebase(project: project, compared: compared), .operation(project: project), .conflict(project: project, path: "a.txt"),
    .resolve(project: project, path: "a.txt", token: "t", revision: "r", choice: .text("a\n")),
    .step(project: project, token: "t", step: .abort),
    .revert(project: project, commit: "abc", current: "main", head: "def"),
    .cherryPick(project: project, commit: "abc", branch: "topic", current: "main", head: "def"),
    .reset(project: project, commit: "abc", mode: .hard, current: "main", head: "def"),
    .undoCommit(project: project, commit: "abc"), .deleteBranch(project: project, name: "topic"),
    .renameBranch(project: project, name: "topic", to: "other"),
    .amend(project: project, commit: "abc", summary: "Fix", description: ""),
  ]
  let all = try #require(try shared("wire.json")["requests"] as? [[String: Any]])
  let expected = all.filter { $0["method"] as? String == "repository" }
  #expect(requests.count == expected.count)
  for (request, expected) in zip(requests, expected) {
    let line = try Request.repository(request).line(id: 1)
    let sent = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
    #expect(NSDictionary(dictionary: sent) == NSDictionary(dictionary: expected))
  }
}

@Test func readsTheRepositoryAnswersTheComputerEncodes() throws {
  let graph = try read("graph", as: GraphPage.self)
  #expect(graph.rows.first?.lanes == 2)
  #expect(graph.rows.first?.bookmarked == true)
  #expect(try read("search", as: FoundCommits.self).commits.first?.short == "aaaaaaa")
  #expect(try read("commit", as: CommitDescription.self).files.map(\.path) == ["a.txt"])
  #expect(try read("branches", as: BranchList.self).branches.first?.name == "topic")
  #expect(try read("compare", as: BranchComparison.self).conflicts == ["a.txt"])
  let operation = try read("operation", as: RepositoryOperation.self)
  #expect(!operation.idle)
  #expect(operation.oursName == "Current branch")
  let conflict = try read("conflict", as: ConflictedFile.self)
  #expect(ConflictedFile.hasMarkers(try #require(conflict.result)))
  #expect(!ConflictedFile.hasMarkers("a\n=======\n"))
}

@Test func changesOfARepositoryKeepTheirOrderAndAreNotDoneTwice() {
  #expect(Request.repository(.graph(project: "/sample", offset: 0, bookmarked: false)).effect == .read)
  #expect(
    Request.repository(.step(project: "/sample", token: "t", step: .abort)).effect
      == .write(lane: "repository:/sample", keeps: true))
}
