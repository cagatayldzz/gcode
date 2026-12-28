import Foundation
import Testing

@testable import RemoteCore

/// The answers and requests the computer is tested against.
private func projectFixture() throws -> [String: Any] {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/projects.json"))
  return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
}

/// Reads one of the fixture's answers as the line the computer would send.
private func answer<Value: Decodable & Sendable>(_ name: String, as type: Value.Type) throws -> Value {
  let value = try #require(try projectFixture()[name])
  let line = try JSONSerialization.data(withJSONObject: ["id": 1, "revision": "a", "ok": value])
  guard case .value(let decoded, _) = try decodeAnswer(line, as: type) else { throw RemoteError.garbled }
  return decoded
}

/// One request of every kind about projects, in the order of the fixture.
let projectRequests: [ProjectRequest] = [
  .list, .favorite("/work/app", true), .open("/work/app"),
  .clone(destination: "/work", url: "https://example.com/app.git", task: "task-1"),
  .create(destination: "/work", name: "new", template: "Service", task: "task-2"), .importFolder("/work/tool"),
  .cancel(task: "task-1"), .actions("/work/app"), .run(project: "/work/app", name: "Test", command: "cargo test"),
  .stop(project: "/work/app", name: "Test"),
]

@Test func readsTheProjectListAndActions() throws {
  let board = try answer("projects", as: ProjectBoard.self)
  #expect(board.favorites.map(\.path) == ["/work/app"])
  // A favorite is not listed a second time among the recent ones.
  #expect(board.recentEntries.isEmpty)
  #expect(board.tasks.map(\.state) == ["running", "failed"])
  let actions = try answer("actions", as: ProjectActions.self)
  #expect(actions.actions.map { $0.run?.code } == [1, nil])
}

@Test func writesTheProjectRequestsTheComputerReads() throws {
  let expected = try #require(try projectFixture()["requests"] as? [[String: Any]])
  #expect(projectRequests.count == expected.count)
  for (request, expected) in zip(projectRequests, expected) {
    let line = try Request.managed(request).line(id: 1)
    let sent = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
    #expect(NSDictionary(dictionary: sent) == NSDictionary(dictionary: expected))
  }
}

@Test func eachProjectKeepsItsOwnNewDraft() throws {
  var navigation = Navigation()
  navigation.setNewDraft("Fix the build", in: "/work/app")
  navigation.setNewDraft("Add tests", in: "/work/tool")
  let kept = try JSONDecoder().decode(Navigation.self, from: try JSONEncoder().encode(navigation))
  #expect(kept.newDraft(in: "/work/app") == "Fix the build")
  #expect(kept.newDraft(in: "/work/tool") == "Add tests")
}
