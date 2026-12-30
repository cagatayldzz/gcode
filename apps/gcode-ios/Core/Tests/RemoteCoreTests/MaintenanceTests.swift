import Foundation
import Testing

@testable import RemoteCore

/// The fixture shared with the computer's tests.
private func fixture() throws -> [String: Any] {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/maintenance.json"))
  return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
}

private func read<Value: Decodable & Sendable>(_ name: String, as type: Value.Type) throws -> Value {
  let value = try #require(try fixture()[name])
  let line = try JSONSerialization.data(withJSONObject: ["id": 1, "revision": "a", "ok": value])
  guard case .value(let read, _) = try decodeAnswer(line, as: type) else { throw RemoteError.garbled }
  return read
}

private let requests: [MaintenanceRequest] = [
  .stashes, .stash(id: "abc"), .applyStash(id: "abc", state: "s"), .dropStash(id: "abc"), .tags,
  .createTag(name: "v1", commit: "abc", message: "First"), .deleteTag(name: "v1", object: "abc"), .exportPatch(commit: "abc"),
  .previewPatch(upload: "u"), .applyPatch(upload: "u", revision: "r", state: "s"), .reflog, .recovery(commit: "abc"),
  .recover(commit: "abc", name: "rescue", head: "def"), .bisect, .bisectStart(bad: "HEAD", good: "abc", state: "s"),
  .bisectMark(.good, state: "s"), .bisectReset(state: "s"), .status, .health, .updateSubmodules(task: "t", state: "s"),
  .lfsPull(task: "t", state: "s"),
]

@Test func writesTheMaintenanceRequestsTheComputerReads() throws {
  let expected = try #require(try fixture()["requests"] as? [[String: Any]])
  #expect(requests.count == expected.count)
  for (request, expected) in zip(requests, expected) {
    let line = try Request.repository(.maintenance(project: "/sample", request)).line(id: 1)
    let sent = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
    #expect(NSDictionary(dictionary: sent) == NSDictionary(dictionary: expected))
  }
}

@Test func readsTheMaintenanceAnswersTheComputerEncodes() throws {
  #expect(try read("stashes", as: StashList.self).entries.first?.selector == "stash@{0}")
  #expect(try read("stash", as: StashPatch.self).id == "abc")
  #expect(try read("tags", as: TagList.self).tags.first?.target == "def")
  #expect(try read("export_patch", as: PatchExport.self).data == Data("diff".utf8))
  #expect(try read("preview_patch", as: PatchCheck.self).problem == nil)
  #expect(try read("done", as: MaintenanceMessage.self).message == "Done.")
  #expect(try read("reflog", as: Reflog.self).entries.first?.lost == 1)
  #expect(try read("recovery", as: RecoveryPreview.self).commits.first?.summary == "two")
  #expect(try read("bisect", as: BisectStatus.self).running)
  let status = try read("status", as: MaintenanceStatus.self)
  #expect(status.submodulesUnavailable != nil)
  #expect(status.lfsUnavailable == nil)
  #expect(status.signing.key)
  #expect(status.hooks.first?.runs == false)
  #expect(try read("health", as: RepositoryHealth.self).findings.first?.healthy == true)
}

/// A computer that serves `repository` but not maintenance is sent none, and only changes keep their order.
@Test func maintenanceNeedsItsOwnCapability() {
  let status = Request.repository(.maintenance(project: "/sample", .status))
  #expect(status.capability == .maintenance)
  #expect(status.effect == .read)
  #expect(Request.repository(.branches(project: "/sample")).capability == .repository)
  #expect(
    Request.repository(.maintenance(project: "/sample", .dropStash(id: "abc"))).effect
      == .write(lane: "repository:/sample", keeps: true))
  #expect(
    Request.repository(.maintenance(project: "/sample", .lfsPull(task: "t", state: "s"))).effect
      == .write(lane: "repository:/sample", keeps: false))
}
