import Foundation
import Testing

@testable import RemoteCore

private let first = Pairing(hosts: ["studio.local", "100.101.102.103"], port: 47821, token: "secret-of-studio", pin: String(repeating: "a", count: 64))
private let second = Pairing(hosts: ["192.168.1.20"], port: 47821, token: "secret-of-laptop", pin: String(repeating: "b", count: 64))
private let hello = #"{"id":1,"ok":{"version":1,"name":"Studio","capabilities":["overview","thread"]}}"#

/// A computer's end of one connection: it answers the greeting with a fixed line, after a delay as a slow link would, and can cut
/// the connection instead of answering.
private final class ScriptedWire: Wire, @unchecked Sendable {
  private let lock = NSLock()
  private let lines: AsyncStream<Data>
  private let arrive: AsyncStream<Data>.Continuation
  private var iterator: AsyncStream<Data>.Iterator
  private var cancelled = false
  private let greeting: String
  private let delay: Duration

  init(greeting: String, delay: Duration = .zero) {
    (self.greeting, self.delay) = (greeting, delay)
    (lines, arrive) = AsyncStream.makeStream(of: Data.self)
    iterator = lines.makeAsyncIterator()
  }

  var usable: Bool { lock.withLock { !cancelled } }

  func send(_ data: Data, done: @escaping @Sendable (Error?) -> Void) {
    let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
    done(nil)
    guard object["method"] as? String == "hello" else {
      // Every other request is lost with the connection, as when the network goes.
      return cancel()
    }
    let (arrive, line, delay) = (arrive, greeting, delay)
    Task {
      try? await Task.sleep(for: delay)
      arrive.yield(Data((line + "\n").utf8))
    }
  }

  func receive() async throws -> Data {
    var next = iterator
    let data = await next.next()
    iterator = next
    guard let data else { throw RemoteError.unreachable }
    return data
  }

  func cancel() {
    lock.withLock { cancelled = true }
    arrive.finish()
  }
}

private func client(
  _ pairing: Pairing, log: ConnectionLog? = nil, dial: @escaping @Sendable (String) async throws -> any Wire
) -> Client {
  Client(pairing: pairing, diagnostics: log, dial: dial)
}

@Test func pairsTwoComputersAndSwitchesByChoiceOnly() {
  var catalog = HostCatalog(single: first)
  catalog.pair(second)
  #expect(catalog.hosts.map(\.id) == [first.pin, second.pin])
  #expect(catalog.current?.pairing == second)
  let (known, unknown) = (catalog.select(first.pin), catalog.select("unknown"))
  #expect(known && !unknown)
  #expect(catalog.current?.pairing == first)
  catalog.remove(first.pin)
  // Nothing else is chosen for the user.
  #expect(catalog.selected == nil && catalog.hosts.count == 1)
}

@Test func pairingAKnownComputerAgainKeepsItsRecord() {
  var catalog = HostCatalog(single: first)
  catalog.rename(first.pin, to: "  Desk  ")
  catalog.observe(first.pin, HostObservation(state: .unpaired))
  let renewed = Pairing(hosts: ["studio.local"], port: 47821, token: "new", pin: first.pin)
  catalog.pair(renewed)
  #expect(catalog.hosts.count == 1)
  #expect(catalog.current?.title == "Desk")
  #expect(catalog.current?.pairing.token == "new")
  #expect(catalog.current?.state == .unknown)
}

@Test func remembersWhatAComputerSaidWhileItIsAway() {
  var catalog = HostCatalog(single: first)
  let info = HostInfo(name: "Studio", version: 1, capabilities: [.overview, .thread])
  let now = Date(timeIntervalSince1970: 1000)
  let greeted = catalog.observe(first.pin, HostObservation(state: .reachable, info: info), at: now)
  // The same a few seconds later is not worth writing the secrets again.
  let again = catalog.observe(first.pin, HostObservation(state: .reachable, info: info), at: now + 3)
  let lost = catalog.observe(first.pin, HostObservation(state: .unreachable), at: now + 90)
  #expect(greeted && !again && lost)
  let host = catalog.current
  #expect(host?.title == "Studio" && host?.lastSeen == now && host?.capabilities == ["overview", "thread"])
  #expect(host?.offers(.activity) == true && host?.offers(.terminal) == false)
}

@Test func keepsTheCatalogAsItWas() throws {
  var catalog = HostCatalog(single: first)
  catalog.pair(second)
  #expect(try JSONDecoder().decode(HostCatalog.self, from: JSONEncoder().encode(catalog)) == catalog)
}

@Test func tellsEachFailureApart() {
  #expect(HostState(failure: RemoteError.unreachable) == .unreachable)
  #expect(HostState(failure: RemoteError.unpaired) == .unpaired)
  #expect(HostState(failure: RemoteError.incompatible("Update")) == .outdated)
  #expect(HostState(failure: RemoteError.untrusted) == .untrusted)
  let advice = [HostState.unreachable, .unpaired, .outdated, .untrusted].compactMap(\.advice)
  #expect(Set(advice).count == 4)
}

@Test func keepsTheDraftsOfEachComputerApart() throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let file = FileRef(place: .project("/p"), path: "a.txt")
  for pin in [first.pin, second.pin] {
    try DraftStore(root: root, pin: pin).save(Draft(file: file, text: pin, baseText: "", base: nil))
    MessageDraftStore(root: root.appending(path: "messages")).save(pin, of: "t", pin: pin)
  }
  DraftStore(root: root, pin: first.pin).removeAll()
  MessageDraftStore(root: root.appending(path: "messages")).removeAll(pin: first.pin)
  #expect(DraftStore(root: root, pin: first.pin).all().isEmpty)
  #expect(DraftStore(root: root, pin: second.pin).draft(of: file)?.text == second.pin)
  #expect(MessageDraftStore(root: root.appending(path: "messages")).text(of: "t", pin: first.pin) == "")
  #expect(MessageDraftStore(root: root.appending(path: "messages")).text(of: "t", pin: second.pin) == second.pin)
}

@Test func waitsLongerAfterEachFailureUpToALimit() {
  var backoff = Backoff(base: .seconds(3), limit: .seconds(20))
  var waits: [Duration] = []
  for _ in 0..<5 {
    backoff.failed()
    waits.append(backoff.delay)
  }
  #expect(waits == [.seconds(3), .seconds(6), .seconds(12), .seconds(20), .seconds(20)])
  backoff.succeeded()
  #expect(backoff.delay == .seconds(3))
}

@Test(.timeLimit(.minutes(1))) func measuresASlowLinkAndNotesWhyItReconnected() async throws {
  let log = ConnectionLog()
  let remote = client(first, log: log) { _ in ScriptedWire(greeting: hello, delay: .milliseconds(60)) }
  #expect(try await remote.greet().name == "Studio")
  #expect((log.snapshot.roundTrip ?? 0) >= 60)
  // The connection goes while a request waits, and once more for the one retry of a read.
  await #expect(throws: RemoteError.unreachable) {
    _ = try await remote.call(.overview, as: Nothing.self, known: nil)
  }
  _ = try await remote.greet()
  let taken = log.snapshot
  #expect(taken.events.contains { $0.kind == .dropped(.lost) })
  #expect(
    taken.events.contains {
      if case .connected(.localName, _, after: .lost) = $0.kind { true } else { false }
    })
  #expect(taken.bytesSent > 0 && taken.bytesReceived > 0 && taken.lastSuccess != nil)
  await remote.close()
}

@Test(.timeLimit(.minutes(1))) func saysThatAnotherCertificateAnswered() async {
  let log = ConnectionLog()
  let remote = client(first, log: log) { address in
    throw address == "studio.local" ? ConnectionFailure.certificate : ConnectionFailure.refused
  }
  await #expect(throws: RemoteError.untrusted) { _ = try await remote.greet() }
  #expect(log.snapshot.events.map(\.kind) == [.failed(.localName, .certificate), .failed(.privateNetwork, .refused)])
}

@Test(.timeLimit(.minutes(1))) func anotherAddressStillServesWhenOneAnswersWrongly() async throws {
  let remote = client(first) { address in
    guard address != "studio.local" else { throw ConnectionFailure.certificate }
    return ScriptedWire(greeting: hello)
  }
  #expect(try await remote.greet().name == "Studio")
  await remote.close()
}

@Test(.timeLimit(.minutes(1))) @MainActor func asksSavedComputersOnceAndLeavesAbsentOnesAlone() async {
  var catalog = HostCatalog(single: first)
  catalog.pair(second)
  let asked = Counter()
  let probe = HostProbe { pairing in
    client(pairing) { _ in
      asked.add(pairing.pin)
      guard pairing == first else { throw ConnectionFailure.refused }
      return ScriptedWire(greeting: hello)
    }
  }
  var found: [String: HostState] = [:]
  await probe.look(at: catalog.hosts) { found[$0] = $1.state }
  #expect(found == [first.pin: .reachable, second.pin: .unreachable])
  let after = asked.all
  // Asked a moment ago, so neither is asked again until it is due or the user asks.
  await probe.look(at: catalog.hosts) { _, _ in }
  #expect(asked.all == after)
  await probe.look(at: catalog.hosts, force: true) { _, _ in }
  #expect(asked.all.count > after.count)
}

/// What was dialed, from any thread.
private final class Counter: @unchecked Sendable {
  private let lock = NSLock()
  private var values: [String] = []

  var all: [String] { lock.withLock { values } }

  func add(_ value: String) { lock.withLock { values.append(value) } }
}

@Test func exportsNoSecretAndAddressesOnlyWhenAsked() {
  let log = ConnectionLog()
  log.connected(address: "100.101.102.103", roundTrip: .milliseconds(1250))
  log.failed(address: "studio.local", .noRoute)
  log.network(.cellular, vpn: true)
  var catalog = HostCatalog(single: first)
  catalog.rename(first.pin, to: "Private name")
  catalog.observe(first.pin, HostObservation(state: .reachable, info: HostInfo(name: "Somebody's Mac", version: 1, capabilities: [.overview])))
  let host = catalog.current!

  let plain = log.report(for: host, includeAddresses: false, app: "1.2")
  for secret in [first.token, first.pin, "studio.local", "100.101.102.103", "47821", "Private name", "Somebody"] {
    #expect(!plain.contains(secret), "\(secret)")
  }
  #expect(plain.contains("greeting 1250 ms") && plain.contains("private network") && plain.contains("cellular with VPN"))

  let full = log.report(for: host, includeAddresses: true, app: "1.2")
  #expect(full.contains("studio.local") && full.contains("47821"))
  #expect(!full.contains(first.token) && !full.contains(first.pin))
}

@Test func keepsTheLogBounded() {
  let log = ConnectionLog()
  for _ in 0..<(ConnectionLog.limit + 50) { log.dropped(.idle) }
  #expect(log.snapshot.events.count == ConnectionLog.limit)
}

@Test(arguments: [
  ("mac.tail1234.ts.net", ConnectionRoute.privateNetwork), ("100.64.0.1", .privateNetwork), ("100.128.0.1", .other),
  ("Studio.local", .localName), ("10.0.0.4", .localNetwork), ("172.31.0.1", .localNetwork), ("172.32.0.1", .other),
  ("192.168.1.2", .localNetwork), ("8.8.8.8", .other), ("example.com", .other),
])
func tellsTheKindOfAnAddress(address: String, route: ConnectionRoute) {
  #expect(ConnectionRoute(address: address) == route)
}
