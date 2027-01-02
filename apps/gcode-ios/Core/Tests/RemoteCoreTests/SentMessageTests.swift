import XCTest

@testable import RemoteCore

final class SentMessageTests: XCTestCase {
  func testTheLastParagraphOfMentionsIsTheAttachments() {
    let message = SentMessage("[Image #1] look\n\n@\"/a b/one shot.png\" @notes.txt")
    XCTAssertEqual(message.words, "[Image #1] look")
    XCTAssertEqual(message.files.map(\.path), ["/a b/one shot.png", "notes.txt"])
    XCTAssertEqual(message.files.map(\.isPicture), [true, false])
    XCTAssertEqual(message.files.map(\.number), [1, 2])
  }

  func testPicturesMentionedAmongWordsAreTakenOut() {
    let message = SentMessage("see @shot.png and @src/lib.rs")
    XCTAssertEqual(message.words, "see and @src/lib.rs")
    XCTAssertEqual(message.files.map(\.path), ["shot.png"])
  }

  func testAMessageWithoutAttachmentsStaysAsItIs() {
    let message = SentMessage("write to a@b.com   now")
    XCTAssertEqual(message.words, "write to a@b.com   now")
    XCTAssertTrue(message.files.isEmpty)
  }
}
