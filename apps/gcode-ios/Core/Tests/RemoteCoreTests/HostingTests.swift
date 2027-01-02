import Foundation
import Testing

@testable import RemoteCore

/// The answers shared with the computer's tests, which compare what it sends with the same file.
private func fixture<Value: Decodable & Sendable>(_ name: String, as type: Value.Type) throws -> Value {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/hosting.json"))
  let all = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
  let line = try JSONSerialization.data(withJSONObject: ["id": 1, "revision": "a", "ok": try #require(all[name])])
  guard case .value(let value, _) = try decodeAnswer(line, as: type) else { throw RemoteError.garbled }
  return value
}

@Test func readsTheChecksAsTheComputerJudgesThem() throws {
  let status = try fixture("pull", as: PullStatus.self)
  #expect(status.head == "aaaaaaa1")
  #expect(status.merge == .unstable)
  #expect(status.checks.map(\.state) == [.failed, .passed, .incomplete, .pending, .failed])
  #expect(status.summary == "2 failed, 1 pending, 1 without a result, 1 passed")
}

@Test func marksOutdatedCommentsAndNumbersTheLines() throws {
  let diff = try fixture("pull_diff", as: PullDiff.self)
  #expect(diff.comments.map(\.outdated) == [false, true])
  #expect(diff.comments[1].place == "src/a.rs, outdated (was line 14)")
  let lines = diffLines(try #require(diff.files[0].patch))
  #expect(lines.map(\.kind) == [.header, .context, .removed, .added])
  #expect(lines[2].note(path: "src/a.rs", body: "x") == LineNote(path: "src/a.rs", line: 2, old: true, body: "x"))
  #expect(lines[3].note(path: "src/a.rs", body: "x") == LineNote(path: "src/a.rs", line: 2, old: false, body: "x"))
}

@Test func dropsLineCommentsWhenTheHeadChanges() {
  var draft = ReviewDraft()
  draft.body = "Looks right"
  let first = draft.adopt(head: "a")
  draft.add(LineNote(path: "a.rs", line: 1, old: false, body: "?"))
  let same = draft.adopt(head: "a")
  #expect(!first && !same && draft.comments.count == 1)
  let moved = draft.adopt(head: "b")
  #expect(moved)
  #expect(draft.comments.isEmpty && draft.body == "Looks right" && draft.head == "b")
}

@Test func tellsAFailedJobApartAndNamesTheAttemptOfARerun() throws {
  let state = try fixture("run_jobs", as: RunJobs.self)
  #expect(state.run.finished && state.run.attempt == 1)
  #expect(state.jobs.map(\.state) == [.failed, .passed])
  #expect(state.jobs[0].failed == ["Compile"])
  let line = try Request.hosted(.rerun(project: "/p", run: 9, attempt: 1, job: 41)).line(id: 1)
  let sent = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
  #expect(sent["method"] as? String == "rerun_run")
  #expect(sent["attempt"] as? Int == 1 && sent["job"] as? Int == 41)
}

@Test func aMergeNamesTheCommitThatWasRead() throws {
  let line = try Request.hosted(.merge(project: "/p", number: 7, head: "abc")).line(id: 1)
  let sent = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
  #expect(sent["method"] as? String == "merge_pull")
  #expect(sent["head"] as? String == "abc" && sent["number"] as? Int == 7)
  #expect(MergeCheck.ready.mergeable && !MergeCheck.conflicts.mergeable && !MergeCheck.unknown.mergeable)
}
