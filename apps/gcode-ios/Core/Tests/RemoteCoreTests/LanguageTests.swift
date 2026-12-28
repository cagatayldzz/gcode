import Foundation
import Testing

@testable import RemoteCore

/// The Unicode source and requests shared with the computer's tests.
private func fixture() throws -> [String: Any] {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/language.json"))
  return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
}

@Test func namesTheSymbolAsTheComputerDoes() throws {
  let shared = try fixture()
  let source = try #require(shared["source"] as? String)
  let symbol = try #require(shared["symbol"] as? [String: Any])
  let place = TextPlace(line: try #require(symbol["line"] as? Int), column: try #require(symbol["column"] as? Int))
  let offset = place.offset(in: source)
  let name = try #require(symbol["name"] as? String)
  #expect((source as NSString).substring(with: NSRange(location: offset, length: (name as NSString).length)) == name)
  #expect(TextPlace(offset: offset, in: source) == place)
}

@Test func staysOnTheLineItNames() {
  let text = "a🦀\r\nbc\r\n"
  #expect(TextPlace(line: 0, column: 99).offset(in: text) == 3)
  #expect(TextPlace(line: 1, column: 1).offset(in: text) == 6)
  #expect(TextPlace(offset: 6, in: text) == TextPlace(line: 1, column: 1))
}

@Test func writesTheLanguageRequestsTheComputerReads() throws {
  let requests: [Request] = [
    .language(.project("/p"), path: "src/a.ts", version: "v1", .diagnostics),
    .language(.project("/p"), path: "src/a.ts", version: "v1", .definition(TextPlace(line: 2, column: 17))),
    .language(.thread("t"), path: "a.ts", version: "v1", .rename(TextPlace(line: 1, column: 6), name: "size")),
    .language(.project("/p"), path: "a.ts", version: "v1", .symbols(query: "gr")),
    .applyEdit(plan: "abc"),
  ]
  let expected = try #require(try fixture()["requests"] as? [[String: Any]])
  #expect(requests.count == expected.count)
  for (request, expected) in zip(requests, expected) {
    var sent = try #require(try JSONSerialization.jsonObject(with: try request.line(id: 1)) as? [String: Any])
    sent.removeValue(forKey: "id")
    #expect(NSDictionary(dictionary: sent) == NSDictionary(dictionary: expected))
    #expect(request.capability?.rawValue == sent["method"] as? String)
  }
}

@Test func keepsTheVersionAnAnswerIsAbout() throws {
  let line = Data(
    #"{"id":1,"revision":"r","ok":{"version":"v1","reported":true,"problems":[{"line":1,"column":0,"severity":"error","message":"m"}]}}"#
      .utf8)
  guard case .value(let about, _) = try decodeAnswer(line, as: About<Diagnostics>.self) else { throw RemoteError.garbled }
  #expect(about.version == "v1")
  #expect(about.value.problems.first?.place == TextPlace(line: 1, column: 0))
}
