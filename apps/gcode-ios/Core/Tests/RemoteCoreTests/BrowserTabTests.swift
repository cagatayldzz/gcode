import Foundation
import Testing

@testable import RemoteCore

/// A computer with one shared tab, which answers pictures as it is told and records the inputs.
private actor Computer: RemoteCalling {
  private(set) var inputs: [String] = []
  private(set) var closed = 0
  private var blocked: String?
  private var refusal: String?

  func block(_ reason: String?) { blocked = reason }
  func refuse(_ reason: String?) { refusal = reason }

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    let line = try request.line(id: 1, known: known)
    let object = try JSONSerialization.jsonObject(with: line) as? [String: Any] ?? [:]
    var ok: [String: Any] = [:]
    var revision = "input"
    if object["method"] as? String == "browser_frame" {
      ok = blocked.map { ["blocked": $0] } ?? ["view": "v1", "width": 10, "height": 20, "image": "AAAA"]
      revision = blocked ?? "v1"
      if known == revision { return .unchanged }
    } else {
      inputs.append([object["kind"], object["view"]].compactMap { $0 as? String }.joined(separator: " "))
      if let refusal { ok = ["blocked": refusal] }
    }
    let answer = try JSONSerialization.data(withJSONObject: ["id": 1, "ok": ok, "revision": revision])
    return try decodeAnswer(answer, as: type)
  }

  func close() { closed += 1 }
  func dedicated() -> any RemoteCalling { self }
}

@MainActor private func until(_ met: () async -> Bool) async {
  for _ in 0..<500 where await !met() {
    try? await Task.sleep(for: .milliseconds(5))
  }
}

@MainActor @Test func aPageThatMayNotBeShownTakesThePictureAndInputAway() async {
  let computer = Computer()
  let viewer = BrowserViewer(tab: "7") { computer }
  viewer.send(.key("enter"))
  let running = Task { await viewer.run(pause: .milliseconds(1)) }
  await until { viewer.live }
  viewer.send(.tap(TouchPlace(x: 1, y: 2)))
  await viewer.settle()
  #expect(await computer.inputs == ["tap v1"])
  // A page that asks for a password is neither kept on screen nor driven.
  await computer.block("sensitive")
  await until { viewer.block == .sensitive }
  #expect(viewer.frame == nil)
  viewer.send(.text("secret"))
  await viewer.settle()
  #expect(await computer.inputs.count == 1)
  running.cancel()
  await running.value
  #expect(!viewer.live && viewer.frame == nil)
  #expect(await computer.closed == 2)
  viewer.send(.key("enter"))
  #expect(await computer.inputs.count == 1)
}

@MainActor @Test func aRefusedInputDropsTheOnesThatWait() async {
  let computer = Computer()
  await computer.refuse("revoked")
  let viewer = BrowserViewer(tab: "7") { computer }
  let running = Task { await viewer.run(pause: .seconds(30)) }
  await until { viewer.live }
  viewer.send(.key("enter"))
  viewer.send(.key("backspace"))
  await viewer.settle()
  #expect(await computer.inputs.count == 1)
  #expect(viewer.block == .revoked)
  running.cancel()
  await running.value
}

@Test func aBrowserRequestNamesItsTabAndIsNotRepeated() throws {
  let request = Request.browser(.input(tab: "7", view: "v", .scroll(TouchPlace(x: 3, y: 4), dx: 0, dy: -500)))
  let line = try request.line(id: 2)
  let object = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
  #expect(object["method"] as? String == "browser_input")
  #expect(object["tab"] as? String == "7")
  #expect(object["dy"] as? Int == -500)
  #expect(request.effect == .live(lane: "browser:7"))
  #expect(Request.browser(.frame(tab: "7", max: 640, quality: 45)).effect == .read)
  // A reason this version does not know still stops the touches.
  #expect(BrowserFrame(blocked: "new", view: nil, width: nil, height: nil, image: nil).block == .other)
}
