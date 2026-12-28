import Foundation
import Testing

@testable import RemoteCore

/// One request of each kind about searching, replacing and changing entries.
let findRequests: [FindRequest] = [
  .search(.project("/sample"), SearchQuery(query: "needle", caseSensitive: true, include: "src")),
  .preview(.project("/sample"), SearchQuery(query: "a"), replacement: "b", preserveCase: true),
  .replace(
    .thread("thread-1"), SearchQuery(query: "a"), replacement: "b", preserveCase: false,
    files: [ReviewedFile(path: "a.txt", revision: "abc")]),
  .plan(.project("/sample"), .move("a.txt", to: "b.txt")),
  .change(.project("/sample"), .delete("a.txt"), revision: "abc"),
]

/// The same requests as the computer's tests read.
@Test func writesSearchAndChangeRequests() throws {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/find.json"))
  let expected = try #require(try JSONSerialization.jsonObject(with: data) as? [[String: Any]])
  #expect(findRequests.count == expected.count)
  for (request, expected) in zip(findRequests, expected) {
    let line = try Request.find(request).line(id: 1)
    let sent = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
    #expect(NSDictionary(dictionary: sent) == NSDictionary(dictionary: expected))
  }
}

@Test func readsTheLinesOfASearch() throws {
  let match = #"{"id":1,"matches":[{"path":"a.rs","line":3,"column":0,"before":"","match":"fn","after":" main"}]}"#
  guard case .matches(let matches) = try decodeSearchLine(Data(match.utf8)) else {
    Issue.record("not matches")
    return
  }
  #expect(matches.map(\.line) == [3])
  #expect(try decodeSearchLine(Data(#"{"id":1,"ping":true}"#.utf8)) == .ping)
  let done = #"{"id":1,"done":{"files":1,"occurrences":2,"truncated":false}}"#
  #expect(try decodeSearchLine(Data(done.utf8)) == .done(SearchSummary(files: 1, occurrences: 2, truncated: false)))
  #expect(throws: RemoteError.refused("No.")) { try decodeSearchLine(Data(#"{"id":1,"error":"No."}"#.utf8)) }
}
