import Foundation
import XCTest

@testable import RemoteCore

/// The approval of a conversation's work: what is sent, what only reads and when an approval or a discard can be asked.
final class WorkTests: XCTestCase {
  private func object(_ request: WorkRequest) throws -> NSDictionary {
    let line = try Request.work(request).line(id: 1)
    return try XCTUnwrap(JSONSerialization.jsonObject(with: line) as? NSDictionary)
  }

  private func review(
    step: String = "publish", files: [[String: Any]] = [], commits: Int = 0, blocked: String? = nil, busy: Bool = false
  ) throws -> WorkReview {
    var fields: [String: Any] = [
      "branch": "topic", "base": "main", "needs_branch": false, "step": step, "files": files, "committed": [], "commits": commits,
      "revision": "abc", "pushed": false, "busy": busy, "done": false, "points": [["at": 0, "text": "change", "files": 1]],
    ]
    fields["blocked"] = blocked
    return try JSONDecoder().decode(WorkReview.self, from: JSONSerialization.data(withJSONObject: fields))
  }

  private func file(_ path: String, secret: Bool = false) -> [String: Any] {
    ["path": path, "added": 1, "removed": 0, "notes": [], "secret": secret]
  }

  /// The lines the computer's tests read, so that both sides agree on every field.
  func testWritesTheRequestsTheComputerReads() throws {
    var folder = URL(filePath: #filePath)
    // Up from this file to the repository.
    for _ in 0..<6 { folder.deleteLastPathComponent() }
    let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/wire.json"))
    let fixtures = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    let all = try XCTUnwrap(fixtures["requests"] as? [NSDictionary])
    let expected = all.filter { $0["method"] as? String == "work" }
    let requests: [WorkRequest] = [
      .review(thread: "thread-1", branch: nil, file: nil), .review(thread: "thread-1", branch: "topic", file: "README.md"),
      .approve(thread: "thread-1", revision: "abc", branch: nil, files: ["README.md"]),
      .approve(thread: "thread-1", revision: "abc", branch: "topic", files: []), .restorePreview(thread: "thread-1", at: 0),
      .restore(thread: "thread-1", at: 0, revision: "abc"), .recover(thread: "thread-1", recovery: "refs/x"),
      .discardPreview(thread: "thread-1"), .discard(thread: "thread-1", revision: "abc", deleteBranch: nil, closeRequest: nil),
      .discard(thread: "thread-1", revision: "abc", deleteBranch: "topic", closeRequest: 4),
    ]
    XCTAssertEqual(try requests.map(object), expected)
  }

  func testPreviewsReadAndChangesKeepTheirOperation() {
    XCTAssertEqual(Request.work(.review(thread: "t", branch: nil, file: nil)).effect, .read)
    XCTAssertEqual(Request.work(.restorePreview(thread: "t", at: 0)).effect, .read)
    XCTAssertEqual(Request.work(.discardPreview(thread: "t")).effect, .read)
    let kept = Effect.write(lane: "thread:t", keeps: true)
    XCTAssertEqual(Request.work(.approve(thread: "t", revision: "a", branch: nil, files: [])).effect, kept)
    XCTAssertEqual(Request.work(.restore(thread: "t", at: 0, revision: "a")).effect, kept)
    XCTAssertEqual(Request.work(.recover(thread: "t", recovery: "r")).effect, kept)
    XCTAssertEqual(Request.work(.discard(thread: "t", revision: "a", deleteBranch: nil, closeRequest: nil)).effect, kept)
  }

  func testApprovesOnlyTheChosenFilesAndLeavesSecretsOut() throws {
    let review = try review(files: [file("b.txt"), file("a.txt"), file(".env", secret: true)])
    XCTAssertEqual(review.proposed, ["a.txt", "b.txt"])
    let request = try XCTUnwrap(review.approval(thread: "t", branch: "ignored", chosen: ["b.txt", "a.txt", "gone.txt"]))
    XCTAssertEqual(
      try object(request),
      ["id": 1, "method": "work", "thread": "t", "action": "approve", "revision": "abc", "files": ["a.txt", "b.txt"]])
    XCTAssertNil(review.approval(thread: "t", branch: nil, chosen: []))
  }

  func testFinishesWhatIsCommittedWithoutChoosingAFile() throws {
    XCTAssertNotNil(try review(commits: 1).approval(thread: "t", branch: nil, chosen: []))
    XCTAssertNotNil(try review(step: "open_pull_request").approval(thread: "t", branch: nil, chosen: []))
    XCTAssertNil(try review(step: "merge").approval(thread: "t", branch: nil, chosen: []))
    XCTAssertNil(try review(step: "something_new", commits: 1).approval(thread: "t", branch: nil, chosen: []))
    XCTAssertNil(try review(commits: 1, blocked: "Busy").approval(thread: "t", branch: nil, chosen: []))
    XCTAssertNil(try review(commits: 1, busy: true).approval(thread: "t", branch: nil, chosen: []))
  }

  func testADiscardTouchesTheRemoteOnlyWhenTicked() throws {
    let preview = try JSONDecoder().decode(
      DiscardPreview.self,
      from: Data(#"{"files":["a"],"kept":[],"commits":[],"pushed":"topic","pull_request":4,"revision":"abc"}"#.utf8))
    XCTAssertEqual(
      try object(try XCTUnwrap(preview.discard(thread: "t", deleteBranch: false, closeRequest: false))),
      ["id": 1, "method": "work", "thread": "t", "action": "discard", "revision": "abc"])
    XCTAssertEqual(
      try object(try XCTUnwrap(preview.discard(thread: "t", deleteBranch: true, closeRequest: true))),
      ["id": 1, "method": "work", "thread": "t", "action": "discard", "revision": "abc", "delete_branch": "topic", "close_request": 4])
  }

  func testReadsHowARestoreEnded() throws {
    let failed = try JSONDecoder().decode(
      RestoreOutcome.self,
      from: Data(#"{"ok":false,"changed":0,"message":"Denied","left":[{"path":"a","why":"locked"}],"recovery":null}"#.utf8))
    XCTAssertEqual(failed.left.map(\.path), ["a"])
    XCTAssertNil(failed.recovery)
  }
}
