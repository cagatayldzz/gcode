import XCTest

/// The paired workflow on a clean simulator, against the scripted host of `scripts/ci/test-mobile.sh`: pairing, starting a
/// conversation, a reply as it is written, a lost connection, a permission, stopping, opening the app again and unpairing. The
/// host goes on only when it is asked to, so each wait is for something that is bound to happen.
final class PairedWorkflowTests: XCTestCase {
  /// The longest something is waited for. A slow runner needs far less.
  private static let patience: TimeInterval = 30

  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testPairedWorkflow() throws {
    let link = try XCTUnwrap(ProcessInfo.processInfo.environment["PAIRING_LINK"], "Run scripts/ci/test-mobile.sh, which starts the host.")
    let app = XCUIApplication()
    app.launch()

    // Pair by pasting the link, as a user without a camera does.
    type(link, into: field("Pairing link", in: app))
    tap(app.buttons["Pair"])

    // Start a conversation in the listed project.
    tap(app.buttons["New conversation"])
    type("Look around", into: field("What should be done?", in: app))
    tap(app.buttons["Start"])

    // The reply grows while the conversation is on screen.
    see("Reading the files one by one", in: app)

    // The host now loses the connection, finishes the reply and asks for a permission before it lets the phone back.
    type("continue", into: field("Message for after this turn", in: app))
    tap(app.buttons["Send"])
    see("Every file was read while you were away.", in: app)
    see("Back after a lost connection.", in: app)

    // A long input cannot be agreed to before all of it has been asked for.
    let allow = app.buttons["Allow"]
    XCTAssertTrue(allow.waitForExistence(timeout: Self.patience))
    XCTAssertFalse(allow.isEnabled, "Allow is offered for an input that is not on screen.")
    tap(app.buttons["Show the whole input"])
    see("end-of-command", in: app)
    tap(allow)
    see("Checking the result", in: app)

    tap(app.buttons["Stop"])
    see("Stopped by the phone.", in: app)
    XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: Self.patience))

    // The pairing outlives the app, and the conversation is read again.
    app.terminate()
    app.launch()
    tap(app.staticTexts["Look around"].firstMatch)
    see("Stopped by the phone.", in: app)

    // Unpairing leaves nothing behind, also after another launch.
    tap(app.buttons["BackButton"])
    tap(app.buttons["Settings"])
    // The last row of the form is not made until it is scrolled to, so waiting alone never finds it on a small screen.
    let unpair = app.buttons["Unpair"]
    XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: Self.patience))
    for _ in 0..<5 where !unpair.exists { app.swipeUp() }
    tap(unpair)
    // The question it asks has a button of the same name, which comes on top.
    let confirm = app.buttons.matching(identifier: "Unpair")
    XCTAssertTrue(confirm.element(boundBy: 1).waitForExistence(timeout: Self.patience))
    tap(confirm.element(boundBy: 1))
    XCTAssertTrue(app.navigationBars["Pair a computer"].waitForExistence(timeout: Self.patience))
    app.terminate()
    app.launch()
    XCTAssertTrue(app.navigationBars["Pair a computer"].waitForExistence(timeout: Self.patience))
  }

  /// A field by its placeholder. One that grows with its text is a text view to the system.
  @MainActor
  private func field(_ placeholder: String, in app: XCUIApplication) -> XCUIElement {
    let matches = NSPredicate(format: "placeholderValue == %@ AND (elementType == %d OR elementType == %d)", placeholder,
      XCUIElement.ElementType.textField.rawValue, XCUIElement.ElementType.textView.rawValue)
    return app.descendants(matching: .any).matching(matches).firstMatch
  }

  /// Waits for text on screen that contains this.
  @MainActor
  private func see(_ text: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
    let found = app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    XCTAssertTrue(found.waitForExistence(timeout: Self.patience), "Not on screen: \(text)", file: file, line: line)
  }

  /// Taps an element once it can be tapped, scrolling down to one below the screen's edge.
  @MainActor
  private func tap(_ element: XCUIElement, file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertTrue(element.waitForExistence(timeout: Self.patience), "Missing: \(element)", file: file, line: line)
    let ready = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == true"), object: element)
    XCTAssertEqual(XCTWaiter().wait(for: [ready], timeout: Self.patience), .completed, "Disabled: \(element)", file: file, line: line)
    for _ in 0..<5 where !element.isHittable { XCUIApplication().swipeUp() }
    element.tap()
  }

  @MainActor
  private func type(_ text: String, into element: XCUIElement) {
    tap(element)
    element.typeText(text)
  }
}
