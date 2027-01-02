import Foundation

/// How a saved computer answered the last time it was asked. Each has its own remedy, so they are never merged into one error.
public enum HostState: String, Codable, Sendable {
  case unknown, reachable, unreachable, unpaired, outdated, untrusted

  /// The state in a few words.
  public var title: String {
    switch self {
    case .unknown: String(localized: "Not checked")
    case .reachable: String(localized: "Reachable")
    case .unreachable: String(localized: "Not reachable")
    case .unpaired: String(localized: "Pair again")
    case .outdated: String(localized: "Update needed")
    case .untrusted: String(localized: "Certificate mismatch")
    }
  }

  /// What the user can do about it; nil where nothing needs doing.
  public var advice: String? {
    switch self {
    case .unknown, .reachable: nil
    case .unreachable:
      String(localized: "Check that the computer is awake, its app is running and mobile access is on. Away from home, check the private network.")
    case .unpaired: String(localized: "The computer no longer accepts this phone. Scan its code again; drafts for it are kept.")
    case .outdated: String(localized: "The two apps speak different versions. Update the one that is behind.")
    case .untrusted:
      String(localized: "Something else answered at this address. Check the network you are on. If the computer was set up anew, scan its code again.")
    }
  }

  /// The state a failed request means.
  public init(failure: Error) {
    switch failure as? RemoteError {
    case .unpaired: self = .unpaired
    case .incompatible: self = .outdated
    case .untrusted: self = .untrusted
    default: self = .unreachable
    }
  }
}

/// One look at a computer, from a session or a probe.
public struct HostObservation: Equatable, Sendable {
  public let state: HostState
  /// What the computer said of itself; nil when it was not greeted.
  public let info: HostInfo?

  public init(state: HostState, info: HostInfo? = nil) {
    (self.state, self.info) = (state, info)
  }
}

/// A computer this phone is paired with. It is told apart by its certificate, so that pairing it again changes its address and
/// secret and keeps what the phone holds for it.
public struct SavedHost: Codable, Equatable, Identifiable, Sendable {
  public var pairing: Pairing
  /// The name the user gave it; empty to use the computer's own.
  public var name: String = ""
  /// What the computer called itself when it was last greeted.
  public var computer: String = ""
  public var lastSeen: Date?
  public var state: HostState = .unknown
  /// The protocol version and capabilities it listed last, which stay known while it is away.
  public var version: Int?
  public var capabilities: [String]?

  public init(pairing: Pairing) {
    self.pairing = pairing
  }

  public var id: String { pairing.pin }

  /// What the computer is called on screen. Before it was ever reached, its first address is all there is.
  public var title: String {
    if !name.isEmpty { return name }
    if !computer.isEmpty { return computer }
    return pairing.hosts.first ?? String(localized: "Computer")
  }

  /// Whether the computer listed everything an area needs; nil before it was greeted.
  public func offers(_ destination: Destination) -> Bool? {
    guard let capabilities else { return nil }
    let known = Set(capabilities.compactMap(Capability.init))
    return destination.needs.allSatisfy(known.contains)
  }
}

/// The saved computers and which one is shown. It holds their secrets, so it is only kept in the device's secure storage.
public struct HostCatalog: Codable, Equatable, Sendable {
  /// How often the time of the last answer alone is worth writing to secure storage again.
  static let seenInterval: TimeInterval = 60

  public private(set) var hosts: [SavedHost] = []
  /// The computer the app works with; nil while none was chosen.
  public private(set) var selected: String?

  public init() {}

  /// The catalog of an app that kept one pairing only.
  public init(single pairing: Pairing) {
    hosts = [SavedHost(pairing: pairing)]
    selected = pairing.pin
  }

  public subscript(id: String) -> SavedHost? { hosts.first { $0.id == id } }

  public var current: SavedHost? { selected.flatMap { self[$0] } }

  /// Adds a computer, or takes the new address and secret of a known one, and selects it. Pairing is an explicit choice.
  public mutating func pair(_ pairing: Pairing) {
    if let at = hosts.firstIndex(where: { $0.id == pairing.pin }) {
      hosts[at].pairing = pairing
      hosts[at].state = .unknown
    } else {
      hosts.append(SavedHost(pairing: pairing))
    }
    selected = pairing.pin
  }

  /// Chooses a saved computer; false for one that is not saved, which changes nothing.
  @discardableResult
  public mutating func select(_ id: String) -> Bool {
    guard self[id] != nil else { return false }
    selected = id
    return true
  }

  /// Forgets a computer. No other one is selected in its place, so that nothing goes to a computer the user did not choose.
  public mutating func remove(_ id: String) {
    hosts.removeAll { $0.id == id }
    if selected == id { selected = nil }
  }

  public mutating func rename(_ id: String, to name: String) {
    guard let at = hosts.firstIndex(where: { $0.id == id }) else { return }
    hosts[at].name = String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
  }

  /// Takes what a look found. Says whether it is worth writing, so that a look every few seconds does not rewrite the secrets.
  @discardableResult
  public mutating func observe(_ id: String, _ observation: HostObservation, at now: Date = .now) -> Bool {
    guard let index = hosts.firstIndex(where: { $0.id == id }) else { return false }
    var host = hosts[index]
    host.state = observation.state
    if observation.state == .reachable {
      if now.timeIntervalSince(host.lastSeen ?? .distantPast) >= Self.seenInterval { host.lastSeen = now }
      if let info = observation.info {
        host.computer = info.name
        host.version = info.version
        host.capabilities = info.capabilities.map(\.rawValue).sorted()
      }
    }
    guard host != hosts[index] else { return false }
    hosts[index] = host
    return true
  }
}
