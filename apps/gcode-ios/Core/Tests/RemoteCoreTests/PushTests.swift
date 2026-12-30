import Foundation
import Testing

@testable import RemoteCore

/// A computer that takes registrations and remembers one event.
private actor Computer: RemoteCalling {
  private(set) var requests: [Request] = []
  private(set) var closed = 0
  var failure: RemoteError?

  func fail(with failure: RemoteError?) { self.failure = failure }

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    requests.append(request)
    if let failure { throw failure }
    let answer =
      if case .push(.event) = request { #"{"id":1,"revision":"a","ok":{"thread":"t1","request":"r1","waits":true}}"# }
      else { #"{"id":1,"revision":"a","ok":{"problem":null}}"# }
    return try decodeAnswer(Data(answer.utf8), as: type)
  }

  func close() async { closed += 1 }
  var host: HostInfo? { nil }
  func dedicated() async -> any RemoteCalling { self }
  func openTunnel(port: Int) async throws -> Tunnel { throw RemoteError.unsupported }
}

private func stateFile() -> URL {
  FileManager.default.temporaryDirectory.appending(path: "\(UUID().uuidString)/push.json")
}

/// What was registered, as the parts that matter.
private func registration(_ request: Request?) -> (device: String, token: String, tag: String)? {
  guard case .push(.register(let device, let token, _, let tag, _)) = request else { return nil }
  return (device, token, tag)
}

@MainActor @Test func registersOnlyWhenAskedAndRotatesTheToken() async throws {
  let (file, computer) = (stateFile(), Computer())
  let registrar = PushRegistrar(file: file, environment: .sandbox)
  #expect(await registrar.register(computer: "pin", client: computer) == .off)
  registrar.enable()
  #expect(await registrar.register(computer: "pin", client: computer) == .waitingForToken)
  #expect(await computer.requests.isEmpty)
  registrar.received(token: Data([0xAB, 0x01]))
  #expect(await registrar.register(computer: "pin", client: computer) == .registered)
  // A later launch keeps its names; a new token takes the old one's place under the same device.
  let later = PushRegistrar(file: file, environment: .sandbox)
  later.received(token: Data([0xCD]))
  #expect(await later.register(computer: "pin", client: computer) == .registered)
  let sent = await computer.requests
  let (first, second) = (try #require(registration(sent.first)), try #require(registration(sent.last)))
  #expect((first.token, second.token) == ("ab01", "cd"))
  #expect((first.device, first.tag) == (second.device, second.tag))
  // Another computer gets other names.
  _ = await later.register(computer: "other", client: computer)
  #expect(registration(await computer.requests.last)?.tag != first.tag)
  #expect(await computer.closed == 5)
}

@MainActor @Test func saysWhyItIsNotRegistered() async {
  let computer = Computer()
  let registrar = PushRegistrar(file: stateFile(), environment: .production)
  registrar.enable()
  registrar.received(token: Data([1]))
  await computer.fail(with: .unreachable)
  #expect(await registrar.register(computer: "pin", client: computer) == .unreachable)
  await computer.fail(with: .refused("No sender."))
  #expect(await registrar.register(computer: "pin", client: computer) == .problem("No sender."))
}

@MainActor @Test func followsOnlyItsOwnPairingAndForgetsOnRevocation() async throws {
  let computer = Computer()
  let registrar = PushRegistrar(file: stateFile(), environment: .sandbox)
  registrar.enable()
  registrar.received(token: Data([1]))
  _ = await registrar.register(computer: "pin", client: computer)
  let route = try #require(PushRoute(values: ["event": "e1", "host": registrar.state.tag]))
  #expect(registrar.accepts(route))
  #expect(!registrar.accepts(try #require(PushRoute(values: ["event": "e1", "host": "earlier"]))))
  #expect(PushRoute(values: ["computer": "pin", "thread": "t"]) == nil)
  let target = await registrar.resolve(route, client: computer)
  #expect(target == AlertRoute(computer: "pin", thread: "t1", request: "r1", waits: true))
  // With the computer away the phone still forgets, and takes nothing further.
  await computer.fail(with: .unreachable)
  await registrar.disable(client: computer)
  #expect(!registrar.accepts(route))
  #expect(registrar.state == PushState())
}

/// The computer names events the same way (`crates/push/tests/host.rs`).
@Test func namesEventsAsTheComputerDoes() {
  let alert = Alert(kind: .waiting(request: "permission-1"), thread: "thread-1", project: "", computer: "pin")
  #expect(PushRoute.eventID(tag: "tag", alert: alert) == "c4fee26fc66437d3ebab01514fe2b194")
}
