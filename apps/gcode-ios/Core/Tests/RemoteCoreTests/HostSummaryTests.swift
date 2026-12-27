import Foundation
import Testing

@testable import RemoteCore

/// A computer that answers a look at usage with the profile that was asked for, after doing something first.
private actor Computer: RemoteCalling {
  var host: HostInfo? { nil }
  private var meanwhile: (@Sendable () async -> Void)?

  func before(_ step: @escaping @Sendable () async -> Void) {
    meanwhile = step
  }

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    guard case .usage(let profile, let days) = request else { throw RemoteError.unsupported }
    await meanwhile?()
    let id = profile ?? "default"
    let line = """
      {"id":1,"revision":"r","ok":{"profile":{"id":"\(id)","name":"\(id)","open":true},"days":\(days),"from":0,"to":1,\
      "total":null,"assistants":[],"accounts":[]}}
      """
    return try decodeAnswer(Data(line.utf8), as: type)
  }

  func watch(thread: String, known: String?) async throws -> any ThreadStream { throw RemoteError.unsupported }
  func close() async {}
}

@MainActor private func session(_ computer: Computer) throws -> Session {
  let link = "sample://pair?host=localhost&port=1&token=a&pin=\(String(repeating: "0", count: 64))"
  return Session(pairing: try #require(Pairing(link: link)), client: computer)
}

@MainActor @Test func anotherProfileOrPeriodDropsTheOldTotals() async throws {
  let session = try session(Computer())
  let host = HostSummary()
  await host.readUsage(from: session)
  #expect(host.usage?.profile.id == "default")

  host.choose(profile: "work")
  #expect(host.usage == nil)
  await host.readUsage(from: session)
  #expect(host.usage?.profile.id == "work")

  host.choose(days: 30)
  #expect(host.usage == nil)
}

@MainActor @Test func anAnswerForAProfileLeftMeanwhileIsDropped() async throws {
  let computer = Computer()
  let session = try session(computer)
  let host = HostSummary()
  await computer.before { await host.choose(profile: "work") }

  await host.readUsage(from: session)

  #expect(host.usage == nil)
}
