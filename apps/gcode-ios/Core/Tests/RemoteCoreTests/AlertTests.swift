import Foundation
import Testing

@testable import RemoteCore

/// Notifications that are only written down.
private actor Recorder: AlertCenter {
  private(set) var allowed: Bool
  private(set) var posted: [Alert] = []
  private(set) var withdrawn: [[String]?] = []
  private var failures = 0

  init(allowed: Bool = true) {
    self.allowed = allowed
  }

  func isAllowed() -> Bool { allowed }
  func requestPermission() -> Bool { allowed }
  func allow(_ on: Bool) { allowed = on }
  func failNext() { failures = 1 }

  func post(_ alert: Alert) throws {
    if failures > 0 {
      failures -= 1
      throw RemoteError.unreachable
    }
    posted.append(alert)
  }

  func withdraw(_ ids: [String]?) { withdrawn.append(ids) }
}

/// A computer with a list that the test sets, which keeps what it was asked.
private actor Computer: RemoteCalling {
  private var line = list()
  private(set) var methods: [String] = []

  func show(_ new: String) { line = new }

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    let object = try JSONSerialization.jsonObject(with: request.line(id: 0)) as? [String: Any]
    methods.append(object?["method"] as? String ?? "")
    return try decodeAnswer(Data(line.utf8), as: type)
  }

  func close() {}
}

/// A list with one conversation.
private func list(status: String = "working", pending: [String]? = [], waiting: Int? = nil, unseen: Bool = false) -> String {
  let ids = pending.map { #""pending":[\#($0.map { "\"\($0)\"" }.joined(separator: ","))],"# } ?? ""
  return #"""
    {"revision":"r","ok":{"projects":[],"threads":[{"id":"t","title":"Secret words","project":"site","assistant":"x",\#
    "status":"\#(status)","updated":1,"waiting":\#(waiting ?? pending?.count ?? 0),\#(ids)"unseen":\#(unseen),"pinned":false}]}}
    """#
}

private let pairing = Pairing(hosts: ["a"], port: 1, token: "secret", pin: "aa")
private let asking = list(status: "approval", pending: ["q1"])
private let revoked = #"{"error":"This phone is not paired.","code":"unpaired"}"#

/// A file of its own in a temporary directory.
private func scratch() -> URL {
  FileManager.default.temporaryDirectory.appending(path: UUID().uuidString).appending(path: "alerts.json")
}

/// Notifications switched on, with one quiet first look behind them.
@MainActor private func ready(_ center: Recorder, _ computer: Computer, file: URL = scratch()) async -> Notifier {
  let notifier = Notifier(center: center, file: file)
  _ = await notifier.enable()
  await notifier.check(pairing: pairing, client: computer)
  return notifier
}

@MainActor @Test func deniedPermissionKeepsThemOffAndAsksTheComputerNothing() async {
  let (center, computer) = (Recorder(allowed: false), Computer())
  let notifier = Notifier(center: center, file: scratch())

  #expect(await notifier.enable() == false && !notifier.isEnabled)
  #expect(await notifier.check(pairing: pairing, client: computer) == .off)
  #expect(await computer.methods.isEmpty)
}

@MainActor @Test func permissionTakenBackLaterIsHonoured() async {
  let (center, computer) = (Recorder(), Computer())
  let notifier = await ready(center, computer)
  await computer.show(asking)
  await center.allow(false)
  #expect(await notifier.check(pairing: pairing, client: computer) == .off)
  #expect(await center.posted.isEmpty)

  // Nothing was taken as told meanwhile.
  await center.allow(true)
  await notifier.check(pairing: pairing, client: computer)
  #expect(await center.posted.map(\.kind) == [.waiting(request: "q1")])
}

@MainActor @Test func aRevokedPairingWithdrawsWhatWasShown() async {
  let (center, computer, file) = (Recorder(), Computer(), scratch())
  let notifier = await ready(center, computer, file: file)
  await computer.show(asking)
  await notifier.check(pairing: pairing, client: computer)
  await computer.show(revoked)

  #expect(await notifier.check(pairing: pairing, client: computer) == .unpaired)
  #expect(await center.withdrawn.last == .some(nil))
  #expect(AlertState.load(from: file).ledger == nil)
}

@MainActor @Test func anEventIsToldOnceAlsoAfterARestart() async {
  let (center, computer, file) = (Recorder(), Computer(), scratch())
  let notifier = await ready(center, computer, file: file)
  await computer.show(asking)

  async let first = notifier.check(pairing: pairing, client: computer)
  async let second = notifier.check(pairing: pairing, client: computer)
  _ = await (first, second)
  await Notifier(center: center, file: file).check(pairing: pairing, client: computer)

  #expect(await center.posted.map(\.id) == ["aa/t/waiting/q1"])
}

@MainActor @Test func anAnsweredRequestIsWithdrawnAndANewOneIsTold() async {
  let (center, computer) = (Recorder(), Computer())
  let notifier = await ready(center, computer)
  await computer.show(asking)
  await notifier.check(pairing: pairing, client: computer)
  await computer.show(list(status: "approval", pending: ["q2"]))
  await notifier.check(pairing: pairing, client: computer)

  #expect(await center.withdrawn == [["aa/t/waiting/q1"]])
  #expect(await center.posted.map(\.id) == ["aa/t/waiting/q1", "aa/t/waiting/q2"])
  // Only the list is ever asked for: nothing is read as seen and nothing is answered.
  #expect(await computer.methods.allSatisfy { $0 == "overview" })
}

@MainActor @Test func finishedWorkIsToldOnceAndCarriesNoConversationText() async {
  let (center, computer) = (Recorder(), Computer())
  let notifier = await ready(center, computer)
  await computer.show(list(status: "done", unseen: true))
  await notifier.check(pairing: pairing, client: computer)
  await notifier.check(pairing: pairing, client: computer)

  let posted = await center.posted
  #expect(posted.map(\.kind) == [.finished])
  #expect(posted.allSatisfy { !($0.title + $0.body).contains("Secret") })
}

@MainActor @Test func aQuietLookAndTheFirstLookReportNothing() async {
  let (center, computer) = (Recorder(), Computer())
  await computer.show(asking)
  let notifier = await ready(center, computer)
  await computer.show(list(status: "done", unseen: true))
  await notifier.check(pairing: pairing, client: computer, quietly: true)
  await notifier.check(pairing: pairing, client: computer)

  #expect(await center.posted.isEmpty)
}

@MainActor @Test func anAlertThatCouldNotBeShownIsTriedAgain() async {
  let (center, computer) = (Recorder(), Computer())
  let notifier = await ready(center, computer)
  await computer.show(asking)
  await center.failNext()
  await notifier.check(pairing: pairing, client: computer)
  await notifier.check(pairing: pairing, client: computer)

  #expect(await center.posted.count == 1)
}

@MainActor @Test func aComputerThatListsNoRequestIdsIsToldOfOncePerWait() async {
  let (center, computer) = (Recorder(), Computer())
  let notifier = await ready(center, computer)
  await computer.show(list(status: "approval", pending: nil, waiting: 1))
  await notifier.check(pairing: pairing, client: computer)
  await notifier.check(pairing: pairing, client: computer)

  #expect(await center.posted.map(\.kind) == [.waiting(request: nil)])
}

@Test func aRouteSurvivesTheNotificationAndKnowsWhenItsRequestIsGone() throws {
  let alert = Alert(kind: .waiting(request: "q1"), thread: "t", project: "", computer: "aa")
  let route = try #require(AlertRoute(values: alert.route.values))
  #expect(route == alert.route)

  let detail = #"""
    {"revision":"d","ok":{"summary":{"id":"t","title":"T","project":"p","assistant":"x","status":"open","updated":1,"waiting":0,
    "unseen":false,"pinned":false},"items":[],"earlier":0,"writing":"","queued":[],"requests":[],"working":false,"branch":null,
    "changes":[]}}
    """#
  guard case .value(let value, _) = try decodeAnswer(Data(detail.utf8), as: ThreadDetail.self) else {
    Issue.record("The conversation was not read")
    return
  }
  #expect(route.isAnswered(in: value))
}
