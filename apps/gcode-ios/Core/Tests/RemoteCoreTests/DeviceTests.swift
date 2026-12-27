import Foundation
import Testing

@testable import RemoteCore

@Test func aPointOfThePictureIsTheSamePlaceAtEverySize() {
  #expect(TouchPlace(at: (50, 100), width: 100, height: 400) == TouchPlace(x: 5_000, y: 2_500))
  // Turned on its side, the same point is another place; one beyond the edge is taken to it.
  #expect(TouchPlace(at: (50, 100), width: 400, height: 100) == TouchPlace(x: 1_250, y: 10_000))
  #expect(TouchPlace(at: (-5, 500), width: 100, height: 100) == TouchPlace(x: 0, y: 10_000))
}

@Test func slowPicturesAreAskedForSmallerAndQuickOnesLargerAgain() {
  var quality = FrameQuality()
  let largest = quality.max
  quality.took(.milliseconds(600))
  quality.took(.milliseconds(600))
  quality.took(.milliseconds(600))
  #expect(quality.max == 640)
  for _ in 0..<7 { quality.took(.milliseconds(50)) }
  #expect(quality.max == 640)
  for _ in 0..<9 { quality.took(.milliseconds(50)) }
  #expect(quality.max == largest)
}

@Test func aDeviceRequestNamesItsDeviceAndAction() throws {
  let line = try Request.device("android:Pixel_9", .install(project: "/p", build: "a.apk")).line(id: 3)
  let object = try #require(try JSONSerialization.jsonObject(with: line) as? [String: Any])
  #expect(object["method"] as? String == "device")
  #expect(object["action"] as? String == "install")
  #expect(object["device"] as? String == "android:Pixel_9")
  #expect(object["build"] as? String == "a.apk")
}

/// A computer with one running device, which records what it is sent.
private actor Computer: RemoteCalling {
  private(set) var sent: [String] = []
  private(set) var closed = 0
  private var attached = false

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    let line = try request.line(id: 1, known: known)
    let object = try JSONSerialization.jsonObject(with: line) as? [String: Any] ?? [:]
    let method = object["method"] as? String ?? ""
    sent.append([method, object["device"], object["action"], object["stroke"]].compactMap { $0 as? String }.joined(separator: " "))
    var ok: [String: Any] = [:]
    switch method {
    case "devices":
      let device: [String: Any] = [
        "id": "one", "name": "One", "detail": "iOS", "platform": "ios", "state": "on", "attached": attached, "touch": true,
        "recording": false, "video": false, "failed": false,
      ]
      ok = ["devices": [device], "problems": []]
    case "frame": ok = attached ? ["width": 100, "height": 200, "image": "AAAA"] : ["detached": true]
    case "device": attached = object["action"] as? String == "start"
    default: break
    }
    let answer = try JSONSerialization.data(withJSONObject: ["id": 1, "ok": ok, "revision": "\(sent.count)"])
    return try decodeAnswer(answer, as: type)
  }

  func close() async { closed += 1 }
}

@MainActor @Test func aViewerConnectsTouchesItsOwnDeviceAndReleasesItWhenLeft() async throws {
  let computer = Computer()
  let viewer = DeviceViewer(device: "one") { computer }
  let task = Task { await viewer.run(pause: .milliseconds(5)) }
  while viewer.frame == nil { try await Task.sleep(for: .milliseconds(5)) }
  viewer.touch(.down, at: TouchPlace(x: 1, y: 1))
  viewer.touch(.move, at: TouchPlace(x: 2, y: 2))
  // Left while the finger is down, as when the app goes to the back.
  task.cancel()
  await task.value
  let sent = await computer.sent
  #expect(sent.contains("device one start"))
  #expect(sent.filter { $0.hasPrefix("touch") } == ["touch one down", "touch one move", "touch one up"])
  #expect(sent.last == "device one release")
  #expect(await computer.closed == 2)
  #expect(viewer.frame == nil)
}
