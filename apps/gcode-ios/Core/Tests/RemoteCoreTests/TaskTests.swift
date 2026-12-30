import Foundation
import XCTest

@testable import RemoteCore

/// Parallel work: what is sent, what a lost answer means, how lines are grouped and when a merge is offered.
final class TaskTests: XCTestCase {
  private func object(_ request: TaskRequest) throws -> NSDictionary {
    let line = try Request.tasks(request).line(id: 1)
    return try XCTUnwrap(JSONSerialization.jsonObject(with: line) as? NSDictionary)
  }

  private func line(_ id: String, parent: String? = nil, status: String = "working", cost: Double? = nil) throws -> TaskLine {
    var fields: [String: Any] = [
      "id": id, "title": id, "project": "p", "assistant": "a", "status": status, "updated": 1, "waiting": 0, "unseen": false,
      "pinned": false, "held": false,
    ]
    fields["parent"] = parent
    fields["cost"] = cost
    return try JSONDecoder().decode(TaskLine.self, from: JSONSerialization.data(withJSONObject: fields))
  }

  private func review(blocked: String?, merging: Bool = false) throws -> TaskReview {
    var fields: [String: Any] = [
      "branch": "s-1", "base": "main", "revision": "abc", "commits": 1, "files": [], "more": false, "conflicts": [],
      "uncommitted": 0, "merging": merging, "done": false, "pull_request": 4,
    ]
    fields["blocked"] = blocked
    return try JSONDecoder().decode(TaskReview.self, from: JSONSerialization.data(withJSONObject: fields))
  }

  func testRequestsNameTheirMethod() throws {
    XCTAssertEqual(try object(.list(before: nil)), ["id": 1, "method": "tasks"])
    XCTAssertEqual(try object(.review(thread: "t", file: "a.txt")), ["id": 1, "method": "task_review", "thread": "t", "file": "a.txt"])
    XCTAssertEqual(
      try object(.merge(thread: "t", revision: "abc")), ["id": 1, "method": "task_merge", "thread": "t", "revision": "abc"])
    XCTAssertEqual(Request.tasks(.worktrees(project: "p")).capability, .worktrees)
  }

  /// The lines the computer's tests read, so that both sides agree on every field.
  func testWritesTheRequestsTheComputerReads() throws {
    var folder = URL(filePath: #filePath)
    // Up from this file to the repository.
    for _ in 0..<6 { folder.deleteLastPathComponent() }
    let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/wire.json"))
    let fixtures = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    let all = try XCTUnwrap(fixtures["requests"] as? [NSDictionary])
    let methods: Set<String> = ["tasks", "worktrees", "task_review", "task_merge"]
    let expected = all.filter { methods.contains($0["method"] as? String ?? "") }
    let requests: [TaskRequest] = [
      .list(before: nil), .list(before: "1700000000:thread-1"), .worktrees(project: "/sample"),
      .review(thread: "thread-1", file: nil), .review(thread: "thread-1", file: "README.md"),
      .merge(thread: "thread-1", revision: "0123456789abcdef0123456789abcdef01234567"),
    ]
    XCTAssertEqual(try requests.map(object), expected)
  }

  func testOnlyAMergeKeepsItsOperation() {
    XCTAssertEqual(Request.tasks(.list(before: nil)).effect, .read)
    XCTAssertEqual(Request.tasks(.review(thread: "t", file: nil)).effect, .read)
    XCTAssertEqual(Request.tasks(.merge(thread: "t", revision: "abc")).effect, .write(lane: "thread:t", keeps: true))
  }

  func testLinesStandUnderWhoOpenedThemAndAreListedOnce() throws {
    let lines = [
      try line("child", parent: "root", cost: 0.5), try line("root", status: "done", cost: 1), try line("lone", parent: "gone"),
      try line("root", status: "done"),
    ]
    let groups = taskGroups(lines)
    XCTAssertEqual(groups.map(\.id), ["root", "lone"])
    XCTAssertEqual(groups[0].children.map(\.id), ["child"])
    XCTAssertEqual(groups[0].working.map(\.id), ["child"])
    XCTAssertEqual(groups[0].cost, 1.5)
    XCTAssertNil(groups[1].cost)
  }

  func testAMergeIsOfferedOnlyForAReviewedCommitThatMayBeMerged() throws {
    XCTAssertEqual(try review(blocked: nil).mergeable, "abc")
    XCTAssertNil(try review(blocked: "Off").mergeable)
    XCTAssertNil(try review(blocked: nil, merging: true).mergeable)
  }
}
