import Foundation
import XCTest

@testable import RemoteCore

/// Moving a conversation between the chat and a terminal: what is sent, what only reads and what the computer's answers allow.
final class ContinuationTests: XCTestCase {
  private func fixtures(_ name: String = "continuation") throws -> [String: Any] {
    var folder = URL(filePath: #filePath)
    // Up from this file to the repository.
    for _ in 0..<6 { folder.deleteLastPathComponent() }
    let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/\(name).json"))
    return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
  }

  private func answer(_ name: String) throws -> Continuation {
    let object = try XCTUnwrap(fixtures()[name])
    return try JSONDecoder().decode(Continuation.self, from: JSONSerialization.data(withJSONObject: object))
  }

  private func object(_ request: ContinuationRequest) throws -> [String: Any] {
    let line = try Request.continuation(request).line(id: 1)
    return try XCTUnwrap(JSONSerialization.jsonObject(with: line) as? [String: Any])
  }

  /// The lines the computer's tests read, so that both sides agree on every field.
  func testWritesTheRequestsTheComputerReads() throws {
    let all = try XCTUnwrap(fixtures("wire")["requests"] as? [NSDictionary])
    let expected = all.filter { $0["method"] as? String == "continuation" }
    let requests: [ContinuationRequest] = [
      .look(thread: "thread-1"), .find(TerminalRef(project: "/sample", id: "1")),
      .toTerminal(thread: "thread-1", revision: "abc"), .toChat(thread: "thread-1", revision: "abc"),
    ]
    XCTAssertEqual(try requests.map { try object($0) as NSDictionary }, expected)
    XCTAssertEqual(Request.continuation(.look(thread: "t")).capability, .continuation)
  }

  func testLooksReadAndMovesKeepTheirOperation() {
    XCTAssertEqual(Request.continuation(.look(thread: "t")).effect, .read)
    XCTAssertEqual(Request.continuation(.find(TerminalRef(project: "", id: "1"))).effect, .read)
    let kept = Effect.write(lane: "thread:t", keeps: true)
    XCTAssertEqual(Request.continuation(.toTerminal(thread: "t", revision: "r")).effect, kept)
    XCTAssertEqual(Request.continuation(.toChat(thread: "t", revision: "r")).effect, kept)
  }

  func testOffersOnlyTheMoveTheAnswerAllows() throws {
    let chat = try answer("chat")
    XCTAssertFalse(chat.inTerminal)
    guard case .toTerminal(_, "REVISION") = chat.move(of: "t") else { return XCTFail("no move to the terminal") }
    let terminal = try answer("terminal")
    XCTAssertTrue(terminal.inTerminal)
    XCTAssertEqual(terminal.terminal?.ref, TerminalRef(project: "/work", id: "7"))
    guard case .toChat = terminal.move(of: "t") else { return XCTFail("no move to the chat") }
    let refused = try answer("refused")
    XCTAssertNil(refused.move(of: "t"))
    XCTAssertTrue(refused.offersNewConversation)
    XCTAssertFalse(chat.offersNewConversation)
  }
}
