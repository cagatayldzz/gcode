import Foundation
import Testing

@testable import RemoteCore

/// A waiting permission request as the computer sends it, with these fields added.
private func pending(_ fields: String) throws -> PendingRequest {
  let line = """
    {"id":"q","kind":"permission","tool":"Bash","summary":"ls","detail":"{…","plan":"","questions":[]\(fields)}
    """
  return try JSONDecoder().decode(PendingRequest.self, from: Data(line.utf8))
}

@Test func agreesToACompleteRequest() throws {
  let request = try pending(#","complete":true,"desktop":false,"revision":"r1""#)
  #expect(request.approvalRevision(loaded: nil) == "r1")
}

@Test func agreesToACutRequestOnlyWithItsWholeInput() throws {
  let request = try pending(#","complete":false,"desktop":false,"revision":"r1""#)
  #expect(request.approvalRevision(loaded: nil) == nil)
  let loaded = FullInput(input: "rm -rf ğ🙂", revision: "r1")
  #expect(request.wholeInput(loaded: loaded) == loaded.input)
  #expect(request.approvalRevision(loaded: loaded) == "r1")
}

@Test func forgetsTheInputOfAReplacedRequest() throws {
  let replaced = try pending(#","complete":false,"desktop":false,"revision":"r2""#)
  let stale = FullInput(input: "ls", revision: "r1")
  #expect(replaced.wholeInput(loaded: stale) == nil)
  #expect(replaced.approvalRevision(loaded: stale) == nil)
}

@Test(arguments: [
  #","complete":false,"desktop":true,"revision":"r1""#,
  #","complete":true,"desktop":false"#,
  #","revision":"r1""#,
  "",
])
func doesNotAgreeWithoutEnoughFromTheComputer(fields: String) throws {
  #expect(try pending(fields).approvalRevision(loaded: nil) == nil)
}

@Test func namesTheReviewedRevision() throws {
  let line = try Request.answer(thread: "t", request: "q", decision: .allow, revision: "r1").line(id: 1)
  let object = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
  #expect(object["revision"] as? String == "r1")
}

@Test(arguments: ["", "short", String(repeating: "ğ🙂\n", count: 40), String(repeating: "x", count: 101)])
func cutsATextIntoPiecesThatMakeItAgain(text: String) {
  let cut = pieces(of: text, limit: 10)
  #expect(cut.joined() == text)
  #expect(cut.allSatisfy { !$0.isEmpty && $0.count <= 10 })
}
