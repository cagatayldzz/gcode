import Foundation
import Testing

@testable import RemoteCore

/// A whole terminal of one row per word, as the computer sends it.
private func snapshot(_ words: [String]) -> Data {
  let rows = words.map { "[[\"\($0)\",null,null,0]]" }.joined(separator: ",")
  return Data(
    """
    {"id":2,"revision":"a","ok":{"rows":[\(rows)],"caret":[0,1],"columns":80,"lines":24,"earlier":0,"title":"sh","ended":false,
    "status":null,"commands":[{"number":1,"command":"make","status":null}],"input":true}}
    """.replacingOccurrences(of: "\n", with: "").utf8)
}

private func texts(_ screen: ConsoleScreen?) -> [String] {
  screen?.rows.map { $0.map(\.text).joined() } ?? []
}

@MainActor @Test func scrolledRowsAreDroppedKeptAndAdded() throws {
  let feed = ConsoleFeed()
  try feed.take(decodeConsoleLine(snapshot(["one", "two", "three"])))
  let change = """
    {"id":2,"change":{"from":"a","cursor":"b","caret":null,"rows":{"drop":1,"keep":2,"add":[[["four",65280,null,1]]]}}}
    """
  try feed.take(decodeConsoleLine(Data(change.utf8)))
  #expect(texts(feed.screen) == ["two", "three", "four"])
  #expect(feed.screen?.caret == nil)
  #expect(feed.screen?.title == "sh")
  #expect(feed.screen?.rows.last?.first?.bold == true)
  #expect(feed.cursor == "b")
}

@MainActor @Test func aChangeThatDoesNotFollowDropsTheCursorAndKeepsTheScreen() throws {
  let feed = ConsoleFeed()
  try feed.take(decodeConsoleLine(snapshot(["one"])))
  for change in [#"{"from":"x","cursor":"b"}"#, #"{"from":"a","cursor":"b","rows":{"drop":1,"keep":1,"add":[]}}"#] {
    let line = Data("{\"id\":2,\"change\":\(change)}".utf8)
    #expect(throws: RemoteError.self) { try feed.take(decodeConsoleLine(line)) }
    #expect(feed.cursor == nil)
    #expect(texts(feed.screen) == ["one"])
    try feed.take(decodeConsoleLine(snapshot(["one"])))
  }
}

@Test func terminalRequestsNameWhatTheyMean() throws {
  func fields(_ request: TerminalRequest) throws -> NSDictionary {
    let line = try Request.terminal(request).line(id: 1)
    return try #require(JSONSerialization.jsonObject(with: line) as? NSDictionary)
  }
  let ref = TerminalRef(project: "", id: "7")
  #expect(
    try fields(.open(project: "/p", request: "r", start: .split(terminal: "7", down: true)))
      == ["id": 1, "method": "open_shell", "project": "/p", "request": "r", "kind": "shell", "split": "7", "down": true])
  #expect(
    try fields(.type(ref, Typed(key: "c", control: true)))
      == ["id": 1, "method": "shell_input", "project": "", "terminal": "7", "key": "c", "control": true])
  // Without a size the computer keeps its own.
  #expect(
    try fields(.console(ref, history: 200, size: nil)) == ["id": 1, "method": "console", "project": "", "terminal": "7", "history": 200])
}
