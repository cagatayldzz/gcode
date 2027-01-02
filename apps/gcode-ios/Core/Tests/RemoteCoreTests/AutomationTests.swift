import Foundation
import Testing

@testable import RemoteCore

/// A file of the computer's test fixtures.
private func fixture(_ name: String) throws -> Data {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  return try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/\(name)"))
}

/// The list the computer's encoder is tested against.
private func list() throws -> AutomationList {
  let value = try JSONSerialization.jsonObject(with: try fixture("automations.json"))
  let line = try JSONSerialization.data(withJSONObject: ["id": 1, "revision": "a", "ok": value])
  guard case .value(let list, _) = try decodeAnswer(line, as: AutomationList.self) else { throw RemoteError.garbled }
  return list
}

@Test func readsTheAutomationsTheComputerEncodes() throws {
  let list = try list()
  let automation = try #require(list.automation("1"))
  #expect(list.on)
  #expect(list.templates.map(\.every) == [.week])
  #expect(automation.time == "09:00")
  #expect(automation.zone == "UTC")
  #expect(automation.nextRun == 1_799_139_600)
  #expect(automation.runs.map(\.outcome) == [.running, .failed])
  // Only a conversation the computer still has is linked.
  #expect(automation.runs.map(\.conversation) == [nil, "thread-1"])
}

@Test func writesTheAutomationRequestsTheComputerReads() throws {
  var draft = AutomationDraft()
  (draft.name, draft.prompt, draft.project, draft.agent) = ("Nightly", "Check the build", "/sample", "assistant")
  draft.zone = "Europe/London"
  let requests: [Request] = [
    .automations, .saveAutomation(id: "1", draft: draft), .switchAutomation(id: "1", enabled: false), .runAutomation(id: "1"),
    .deleteAutomation(id: "1"),
  ]
  let wire = try #require(try JSONSerialization.jsonObject(with: try fixture("wire.json")) as? [String: Any])
  let lines = try #require(wire["requests"] as? [[String: Any]])
  for request in requests {
    let sent = try #require(try JSONSerialization.jsonObject(with: try request.line(id: 1)) as? [String: Any])
    let method = try #require(sent["method"] as? String)
    let expected = try #require(lines.first { $0["method"] as? String == method })
    #expect(NSDictionary(dictionary: sent) == NSDictionary(dictionary: expected))
  }
}

@Test func aFormStartsFromATemplateOrASavedAutomation() throws {
  let list = try list()
  let fromTemplate = AutomationDraft(list: list, project: "/elsewhere", template: list.templates.first)
  #expect(fromTemplate.project == "/sample")
  #expect(fromTemplate.every == .week)
  #expect(fromTemplate.isComplete)
  #expect(!AutomationDraft(list: list, project: nil).isComplete)
  let saved = AutomationDraft(try #require(list.automation("1")))
  #expect((saved.time, saved.zone) == ("09:00", "UTC"))
}

@Test func theScheduleZoneFollowsTheComputerUnlessNamed() {
  #expect(scheduleZone("", computer: "Europe/London")?.identifier == "Europe/London")
  #expect(scheduleZone("Asia/Tokyo", computer: "Europe/London")?.identifier == "Asia/Tokyo")
}
