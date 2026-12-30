import XCTest

@testable import RemoteCore

/// What a dictation keeps, drops and where it puts it.
final class DictationTests: XCTestCase {
  /// A dictation whose microphone is on, with the number of its stretch.
  private func recording() throws -> (Dictation, Int) {
    var dictation = Dictation()
    let run = try XCTUnwrap(dictation.start())
    dictation.started(run)
    return (dictation, run)
  }

  func testPauseKeepsWordsAndResumeAddsToThem() throws {
    var (dictation, first) = try recording()
    XCTAssertNil(dictation.start())
    dictation.heard("fix the", utteranceEnded: false, first)
    dictation.pause()
    XCTAssertEqual(dictation.phase, .stopping)
    dictation.heard("fix the test", utteranceEnded: true, first)
    dictation.finished(first)
    XCTAssertEqual(dictation.phase, .paused)
    let second = try XCTUnwrap(dictation.start())
    dictation.started(second)
    dictation.heard("and the docs", utteranceEnded: false, second)
    XCTAssertEqual(dictation.transcript, "fix the test and the docs")
  }

  func testStaleCallbacksChangeNothing() throws {
    var (dictation, run) = try recording()
    dictation.heard("one", utteranceEnded: false, run)
    dictation.interrupt()
    dictation.edit("corrected")
    dictation.heard("late", utteranceEnded: false, run)
    dictation.failed("late", run)
    XCTAssertEqual(dictation.transcript, "corrected")
    XCTAssertEqual(dictation.phase, .paused)
    dictation.cancel()
    dictation.heard("later", utteranceEnded: false, run)
    XCTAssertEqual(dictation.transcript, "")
    XCTAssertEqual(dictation.phase, .idle)
  }

  func testCancelOrPauseWhileAskingForPermissionNeverRecords() {
    var dictation = Dictation()
    let cancelled = dictation.start()!
    dictation.cancel()
    XCTAssertFalse(dictation.isCurrent(cancelled))
    dictation.started(cancelled)
    XCTAssertEqual(dictation.phase, .idle)
    let paused = dictation.start()!
    dictation.pause()
    XCTAssertFalse(dictation.isCurrent(paused))
  }

  func testDenialKeepsEarlierWordsAndCanBeTriedAgain() throws {
    var dictation = Dictation()
    dictation.edit("kept")
    let run = try XCTUnwrap(dictation.start())
    dictation.failed("Not allowed.", run)
    XCTAssertEqual(dictation.phase, .failed("Not allowed."))
    XCTAssertEqual(dictation.transcript, "kept")
    XCTAssertNotNil(dictation.start())
  }

  func testRecogniserStartingOverAfterSilenceLosesNothing() throws {
    var (dictation, run) = try recording()
    dictation.heard("Open the file", utteranceEnded: true, run)
    dictation.heard("then", utteranceEnded: false, run)
    dictation.heard("then run it", utteranceEnded: true, run)
    XCTAssertEqual(dictation.transcript, "Open the file then run it")
  }

  func testCumulativeResultsAreNotRepeated() throws {
    var (dictation, run) = try recording()
    dictation.heard("open the file", utteranceEnded: true, run)
    dictation.heard("Open the file. Then run it", utteranceEnded: false, run)
    XCTAssertEqual(dictation.transcript, "Open the file. Then run it")
  }

  func testWordsReplaceTheSelection() {
    let target = DictationTarget(text: "run all tests now", selection: 4..<7)
    XCTAssertEqual(target.inserting("the Swift", into: "run all tests now"), "run the Swift tests now")
  }

  func testWithoutSelectionWordsGoToTheEnd() {
    XCTAssertEqual(DictationTarget(text: "Hi", selection: nil).inserting(" there ", into: "Hi"), "Hi there")
    XCTAssertEqual(DictationTarget(text: "", selection: nil).inserting("there", into: ""), "there")
  }

  func testDraftChangedMeanwhileLosesNothing() {
    let target = DictationTarget(text: "please fix it", selection: 7..<10)
    XCTAssertEqual(target.inserting("check", into: "please fix it today"), "please check fix it today")
    XCTAssertEqual(target.inserting("check", into: "something else"), "something else check")
    // What was sent meanwhile is gone, so the words follow what is left.
    XCTAssertEqual(DictationTarget(text: "sent", selection: 0..<4).inserting("new", into: "rest"), "rest new")
  }

  func testEmptyTranscriptAndSplitCharacters() {
    let target = DictationTarget(text: "a👍b", selection: 2..<2)
    XCTAssertEqual(target.inserting("  ", into: "a👍b"), "a👍b")
    XCTAssertEqual(target.inserting("ok", into: "a👍b"), "a ok 👍b")
  }
}
