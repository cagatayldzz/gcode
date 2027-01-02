// The layout of a transcript and the blocks of a reply.

import Foundation
import XCTest

@testable import RemoteCore

/// Turns are folded and grouped as the computer shows them.
final class TranscriptTests: XCTestCase {
  private func items(_ json: String) throws -> [Item] {
    try JSONDecoder().decode([Item].self, from: Data(json.utf8))
  }

  private func turn() throws -> [Item] {
    try items(
      """
      [{"kind":"user","position":0,"text":"Look","at":1},
       {"kind":"reply","position":1,"text":"Listing.","at":2},
       {"kind":"tool","position":2,"id":"a","name":"Bash","summary":"ls","output":"x","failed":false},
       {"kind":"thought","position":3,"text":"Next"},
       {"kind":"tool","position":4,"id":"b","name":"Read","summary":"a.txt","output":"y","failed":false},
       {"kind":"reply","position":5,"text":"Done.","at":3},
       {"kind":"worked","position":6,"milliseconds":4000}]
      """)
  }

  private func ids(_ rows: [TranscriptRow]) -> [TranscriptRow.ID] { rows.map(\.id) }

  func testAFinishedTurnShowsOnlyItsAnswerUntilUnfolded() throws {
    let folded = transcriptRows(try turn(), working: false, writing: "", toggled: [])
    XCTAssertEqual(ids(folded), [.asked(0), .work(0), .answer(0)])
    let open = transcriptRows(try turn(), working: false, writing: "", toggled: [0])
    XCTAssertEqual(ids(open), [.asked(0), .work(0), .said(1), .steps(2), .answer(0)])
    guard case .answer(let answer) = open.last else { return XCTFail("no answer") }
    XCTAssertEqual(answer.reply?.position, 5)
    XCTAssertEqual(answer.text, "Listing.\n\nDone.")
  }

  func testARunningTurnListsItsWorkAndTheCallAtWork() throws {
    var entries = Array(try turn().prefix(4))
    entries += try items(#"[{"kind":"tool","position":4,"id":"b","name":"Read","summary":"a.txt","output":null,"failed":false}]"#)
    let rows = transcriptRows(entries, working: true, writing: "", toggled: [])
    XCTAssertEqual(ids(rows), [.asked(0), .work(0), .said(1), .steps(2)])
    guard case .steps(let steps) = rows.last else { return XCTFail("no steps") }
    XCTAssertTrue(steps.live)
    XCTAssertEqual(steps.running, 4)
  }

  func testThoughtsAloneMakeNoLineAndAWaitingTurnThinks() throws {
    let entries = try items(#"[{"kind":"user","position":0,"text":"Hi","at":1},{"kind":"thought","position":1,"text":"Hm"}]"#)
    XCTAssertEqual(ids(transcriptRows(entries, working: true, writing: "", toggled: [])), [.asked(0), .work(0), .thinking])
    XCTAssertEqual(ids(transcriptRows(entries, working: true, writing: "Hel", toggled: [])), [.asked(0), .work(0), .writing])
  }

  func testCallsAreSummedUpByKind() throws {
    let calls = try items(
      """
      [{"kind":"tool","position":1,"id":"a","name":"Read","summary":"a.txt","output":"","failed":false},
       {"kind":"tool","position":2,"id":"b","name":"Read","summary":"a.txt","output":"","failed":false},
       {"kind":"tool","position":3,"id":"c","name":"Bash","summary":"ls","output":"","failed":false}]
      """)
    XCTAssertEqual(ToolWords.group(calls).words, "Read 1 file, ran 1 command")
    XCTAssertEqual(ToolWords.target("mcp__server__tool", "{\"a\":1}"), "")
    XCTAssertEqual(modelName("claude-opus-5-1-20260101"), "Opus 5.1")
    XCTAssertEqual(modelName("gpt-test"), "gpt-test")
  }

  func testAReplyIsSplitIntoItsBlocks() {
    let blocks = markdownBlocks(
      """
      # Title

      Some words
      on two lines.
      - one
        - [x] two
      1. first

      > said

      | a | b |
      |---|---|
      | 1 \\| 2 |

      ---
      ```swift
      let a = 1
      """)
    XCTAssertEqual(
      blocks,
      [
        .heading(level: 1, words: "Title"),
        .paragraph("Some words\non two lines."),
        .list([
          ListLine(level: 0, number: nil, done: nil, words: "one"),
          ListLine(level: 1, number: nil, done: true, words: "two"),
          ListLine(level: 0, number: "1", done: nil, words: "first"),
        ]),
        .quote("said"),
        .table(header: ["a", "b"], rows: [["1 | 2", ""]]),
        .rule,
        .code(language: "swift", text: "let a = 1"),
      ])
  }
}
