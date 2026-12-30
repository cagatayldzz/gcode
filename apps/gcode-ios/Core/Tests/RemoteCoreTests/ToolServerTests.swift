import Foundation
import XCTest

@testable import RemoteCore

/// The tool servers of a project: what is sent, what only reads and what may be offered for a listed server.
final class ToolServerTests: XCTestCase {
  private func object(_ request: ToolServerRequest) throws -> NSDictionary {
    let line = try Request.toolServers(request).line(id: 1)
    return try XCTUnwrap(JSONSerialization.jsonObject(with: line) as? NSDictionary)
  }

  /// The lines the computer's tests read, so that both sides agree on every field.
  func testWritesTheRequestsTheComputerReads() throws {
    var folder = URL(filePath: #filePath)
    // Up from this file to the repository.
    for _ in 0..<6 { folder.deleteLastPathComponent() }
    let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/wire.json"))
    let fixtures = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    let all = try XCTUnwrap(fixtures["requests"] as? [NSDictionary])
    let expected = all.filter { ["tool_servers", "change_tool_server"].contains($0["method"] as? String) }
    let change = { (change: ToolChange) in ToolServerRequest.change(project: "/work/app", revision: "abc", change) }
    let requests: [ToolServerRequest] = [
      .list(project: "/work/app"),
      change(.add(source: .profile, name: "docs", draft: .http(url: "https://example.com/mcp"))),
      change(.edit(server: "s1", draft: .command(program: "npx", arguments: ["-y", "@scope/server"]))),
      change(.remove(server: "s1")), change(.enable(server: "s1")), change(.disable(server: "s1")),
    ]
    XCTAssertEqual(try requests.map(object), expected)
  }

  func testTheListReadsAndAChangeKeepsItsOperation() {
    XCTAssertEqual(Request.toolServers(.list(project: "p")).effect, .read)
    let request = ToolServerRequest.change(project: "p", revision: "r", .enable(server: "s"))
    XCTAssertEqual(Request.toolServers(request).effect, .write(lane: "tools:p", keeps: true))
  }

  func testReadsWhatWasTypedAsAnAddressOrAProgram() {
    XCTAssertEqual(ToolDraft(typed: " https://example.com/mcp "), .http(url: "https://example.com/mcp"))
    XCTAssertEqual(ToolDraft(typed: "npx  -y @scope/server"), .command(program: "npx", arguments: ["-y", "@scope/server"]))
    XCTAssertNil(ToolDraft(typed: "  "))
  }

  func testOffersEditingOnlyWhereNothingWouldBeLost() throws {
    let text = """
      {"trusted":true,"manageable":false,"revision":"r","more":0,"servers":[
      {"id":"1","name":"a","source":"profile","kind":"command","url":null,"command":"npx","args":["-y"],"settings":[],
      "hidden":false,"writable":true,"enabled":false,"health":"found"},
      {"id":"2","name":"b","source":"project","kind":"http","url":"https://x/•••","command":null,"args":[],
      "settings":["T = ${T}"],"hidden":true,"writable":true,"enabled":true,"health":"unchecked"}]}
      """
    let list = try JSONDecoder().decode(ToolServerList.self, from: Data(text.utf8))
    XCTAssertFalse(list.changeable)
    XCTAssertEqual(list.servers.map(\.editable), [true, false])
    XCTAssertEqual(list.servers.map(\.runs), ["npx -y", "https://x/•••"])
  }
}
