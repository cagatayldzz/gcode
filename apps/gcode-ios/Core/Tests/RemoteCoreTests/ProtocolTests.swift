import Foundation
import Testing

@testable import RemoteCore

private let pin = String(repeating: "ab", count: 32)

@Test func readsAPairingLink() throws {
  let pairing = try #require(Pairing(link: " app://pair?host=mac.local,10.0.0.2&port=47821&token=secret&pin=\(pin.uppercased())\n"))
  #expect(pairing == Pairing(hosts: ["mac.local", "10.0.0.2"], port: 47821, token: "secret", pin: pin))
}

@Test(arguments: [
  "https://example.com",
  "app://pair?host=&port=1&token=a&pin=\(pin)",
  "app://pair?host=a&port=0&token=a&pin=\(pin)",
  "app://pair?host=a&port=1&token=&pin=\(pin)",
  "app://pair?host=a&port=1&token=a&pin=short",
])
func refusesAnIncompleteLink(link: String) {
  #expect(Pairing(link: link) == nil)
}

@Test func writesOneLinePerRequest() throws {
  let request = Request.reply(thread: "t", request: "r", answers: [(question: "Which?", answer: "First\nline")])
  let line = try request.line(id: 3, known: "abc")
  #expect(line.filter { $0 == 0x0A }.count == 1)
  #expect(line.last == 0x0A)
  let object = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
  #expect(object["method"] as? String == "reply")
  #expect(object["known"] as? String == "abc")
  #expect(object["answers"] as? [[String]] == [["Which?", "First\nline"]])
}

@Test func readsAConversation() throws {
  let line = """
    {"id":1,"revision":"r1","ok":{"summary":{"id":"a","title":"T","project":"p","assistant":"x","status":"brand-new",\
    "updated":1,"waiting":1,"unseen":false,"pinned":false},"items":[{"kind":"user","text":"hi","at":1,"position":0},\
    {"kind":"tool","id":"1","name":"Bash","summary":"ls","output":null,"failed":false,"position":1}],"earlier":0,"writing":"",\
    "queued":[],"requests":[{"id":"q","kind":"question","tool":"Ask","summary":"","detail":"{}","plan":"",\
    "questions":[{"text":"?","several":false,"options":[{"label":"A","description":""}]}]}],"working":true,"branch":null,\
    "changes":[{"path":"a.rs","added":1,"removed":0}]}}
    """
  guard case .value(let detail, let revision) = try decodeAnswer(Data(line.utf8), as: ThreadDetail.self) else {
    Issue.record("expected a value")
    return
  }
  #expect(revision == "r1")
  #expect(detail.summary.status == .open)
  #expect(detail.items.map(\.kind) == [.user, .tool])
  #expect(detail.requests.first?.questions.first?.options.first?.label == "A")
}

@Test func tellsRefusalsApart() throws {
  let answer = { (line: String) throws in _ = try decodeAnswer(Data(line.utf8), as: Overview.self) }
  #expect(throws: RemoteError.refused("No.")) { try answer(#"{"id":1,"error":"No."}"#) }
  #expect(throws: RemoteError.unpaired) { try answer(#"{"id":1,"error":"x","code":"unpaired"}"#) }
  #expect(throws: RemoteError.garbled) { try answer("nonsense") }
  guard case .unchanged = try decodeAnswer(Data(#"{"id":1,"unchanged":true}"#.utf8), as: Overview.self) else {
    Issue.record("expected unchanged")
    return
  }
}
