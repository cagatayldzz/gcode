import Foundation
import XCTest

@testable import RemoteCore

/// Organizing conversations: what is sent, what a lost answer means, and drafts that survive.
final class ThreadActionTests: XCTestCase {
  private func object(_ request: ThreadRequest) throws -> NSDictionary {
    let line = try Request.organizing(request).line(id: 1)
    return try XCTUnwrap(JSONSerialization.jsonObject(with: line) as? NSDictionary)
  }

  func testRequestsNameTheirMethodAndLeaveUnchangedMarksOut() throws {
    XCTAssertEqual(
      try object(.organize(thread: "a", pinned: nil, archived: true)), ["id": 1, "method": "organize", "thread": "a", "archived": true])
    XCTAssertEqual(
      try object(.regenerate(thread: "a", position: 3, at: 9)), ["id": 1, "method": "regenerate", "thread": "a", "position": 3, "at": 9])
  }

  func testSendingAgainIsSortedByWhatItWouldDoTwice() {
    XCTAssertEqual(Request.organizing(.find(query: "", archived: true)).effect, .read)
    XCTAssertEqual(Request.organizing(.branch(thread: "a", text: "x")).effect, .write(lane: "branch:a", keeps: true))
    XCTAssertEqual(Request.organizing(.cancelQueued(thread: "a", id: "q")).effect, .write(lane: "thread:a", keeps: false))
  }

  func testQuoteStandsAboveWhatIsWritten() {
    XCTAssertEqual(quoting("one\ntwo\n", in: "why?"), "> one\n> two\n\nwhy?")
    XCTAssertEqual(quoting("  ", in: "why?"), "why?")
  }

  @MainActor
  func testDraftsSurviveARelaunchAndStayWithTheirComputer() throws {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let drafts = ComposerDrafts(root: root)
    let draft = drafts.draft(of: "t", pin: "one")
    draft.text = "half a thought"
    draft.keep()
    XCTAssertEqual(ComposerDrafts(root: root).draft(of: "t", pin: "one").text, "half a thought")
    XCTAssertEqual(ComposerDrafts(root: root).draft(of: "t", pin: "two").text, "")
    XCTAssertEqual(ComposerDrafts(root: root).draft(of: "u", pin: "one").text, "")
    XCTAssertTrue(drafts.draft(of: "t", pin: "one") === draft)
  }

  @MainActor
  func testADraftOfAGivenUpPairingIsNotWrittenBack() {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let drafts = ComposerDrafts(root: root)
    let draft = drafts.draft(of: "t", pin: "one")
    draft.text = "secret"
    drafts.close()
    draft.keep()
    XCTAssertEqual(ComposerDrafts(root: root).draft(of: "t", pin: "one").text, "")
  }

  @MainActor
  func testTypingDuringASendIsKept() {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    let draft = ComposerDrafts(root: root).draft(of: "t", pin: "one")
    draft.text = "first and more"
    draft.sent("first")
    XCTAssertEqual(draft.text, "and more")
    draft.text = "rewritten"
    draft.sent("first")
    XCTAssertEqual(draft.text, "rewritten")
    draft.sent("rewritten")
    XCTAssertEqual(draft.text, "")
  }
}
