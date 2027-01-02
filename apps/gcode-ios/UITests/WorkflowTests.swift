// The app's main workflows on screen, against the scripted computer (`remote-fixture`). `scripts/ci/test-mobile-simulator.sh`
// starts it, names its pairing link in `FIXTURE_LINK` and runs these in a simulator of its own.

import XCTest

/// Pairing, reading, sending and approving, as a user does them.
final class WorkflowTests: XCTestCase {
  /// The longest something is waited for that the computer has to send.
  private let patience: TimeInterval = 20

  /// One run of the app from pairing on: the steps share the pairing, which is what a user's session does.
  @MainActor func testPairSendApproveAndComeBack() throws {
    continueAfterFailure = false
    let link = try XCTUnwrap(ProcessInfo.processInfo.environment["FIXTURE_LINK"], "Run scripts/ci/test-mobile-simulator.sh")
    let app = XCUIApplication()
    // The steps look for the English words, whatever language the simulator is set to.
    app.launchArguments += ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
    app.launch()

    let field = app.textFields["Pairing link"]
    XCTAssertTrue(field.waitForExistence(timeout: patience), "A fresh install asks to be paired.")
    field.tap()
    field.typeText(link)
    app.buttons["Pair"].tap()

    let talk = app.staticTexts["Talk"]
    XCTAssertTrue(talk.waitForExistence(timeout: patience), "The paired computer's conversations are listed.")
    talk.tap()
    XCTAssertTrue(text(app, containing: "Hello to you.").waitForExistence(timeout: patience))

    let message = app.descendants(matching: .any)["Message"].firstMatch
    XCTAssertTrue(message.waitForExistence(timeout: patience))
    message.tap()
    message.typeText("From the simulator")
    app.buttons["Send"].tap()
    XCTAssertTrue(text(app, containing: "changed nothing.").waitForExistence(timeout: patience), "The reply arrives as written.")

    // In the background and back: the conversation is read again and still holds the message once.
    XCUIDevice.shared.press(.home)
    app.activate()
    XCTAssertTrue(text(app, containing: "From the simulator").waitForExistence(timeout: patience))
    let said = app.staticTexts.matching(NSPredicate(format: "label == %@", "From the simulator"))
    XCTAssertEqual(said.count, 1)

    app.navigationBars.buttons.element(boundBy: 0).tap()
    let waiting = app.staticTexts["Needs permission"]
    XCTAssertTrue(waiting.waitForExistence(timeout: patience))
    waiting.tap()
    let allow = app.buttons["Allow"]
    XCTAssertTrue(allow.waitForExistence(timeout: patience))
    allow.tap()
    XCTAssertTrue(allow.waitForNonExistence(timeout: patience), "An answered request is gone.")
    app.navigationBars.buttons.element(boundBy: 0).tap()

    // The project's file opens in Code with what the computer holds.
    app.tabBars.buttons["Code"].tap()
    let file = app.staticTexts["notes.txt"].firstMatch
    XCTAssertTrue(file.waitForExistence(timeout: patience), "The project's files are listed.")
    file.tap()
    XCTAssertTrue(text(app, containing: "Second line").waitForExistence(timeout: patience))

    // The uncommitted line is offered for staging.
    app.tabBars.buttons["Git"].tap()
    let publish = app.buttons["Commit and publish"].firstMatch
    XCTAssertTrue(publish.waitForExistence(timeout: patience))
    publish.tap()
    XCTAssertTrue(app.staticTexts["Nothing is staged"].waitForExistence(timeout: patience))
    XCTAssertTrue(text(app, containing: "notes.txt").exists)
    app.buttons["Done"].tap()
  }

  /// A text on screen that holds these words, however the view groups them.
  @MainActor private func text(_ app: XCUIApplication, containing words: String) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", words, words)).firstMatch
  }
}
