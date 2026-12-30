import Foundation
import os

/// The kind of way an address leads, which can be told without telling the address.
public enum ConnectionRoute: String, Sendable {
  case privateNetwork = "private network (Tailscale)"
  case localName = "local name"
  case localNetwork = "local network"
  case other

  public init(address: String) {
    let lower = address.lowercased()
    let parts = lower.split(separator: ".").compactMap { UInt8($0) }
    if lower.hasSuffix(".ts.net") || lower.hasPrefix("fd7a:115c:a1e0:") {
      self = .privateNetwork
    } else if lower.hasSuffix(".local") {
      self = .localName
    } else if parts.count == 4, lower.split(separator: ".").count == 4 {
      // Tailscale gives addresses out of 100.64.0.0/10.
      if parts[0] == 100 && (64...127).contains(parts[1]) {
        self = .privateNetwork
      } else if parts[0] == 10 || (parts[0] == 192 && parts[1] == 168) || (parts[0] == 172 && (16...31).contains(parts[1])) {
        self = .localNetwork
      } else {
        self = .other
      }
    } else {
      self = .other
    }
  }
}

/// Why a connection could not be made. These are fixed words: nothing the computer or the user wrote can get into them.
public enum ConnectionFailure: String, Error, Sendable {
  case certificate = "certificate does not match the pairing"
  case tls = "TLS handshake failed (protocol or version)"
  case refused = "connection refused"
  case noRoute = "no route to the address"
  case name = "name not found"
  case timeout = "no answer in time"
  case unpaired = "pairing refused"
  case incompatible = "versions do not fit"
  case unreachable = "not reachable"
  case garbled = "answer not understood"
}

/// Why a connection that had been made was given up, which is why the next one had to be opened.
public enum ConnectionDrop: String, Sendable {
  case idle = "quiet for too long"
  case timeout = "request not answered in time"
  case lost = "connection lost"
  case garbled = "answer not understood"
}

/// What the phone's own network is, as the system tells it.
public enum NetworkKind: String, Sendable {
  case none = "no network"
  case wifi = "Wi-Fi"
  case cellular
  case wired
  case other
}

/// One thing that happened to the connection with a computer.
public struct ConnectionEvent: Identifiable, Equatable, Sendable {
  public enum Kind: Equatable, Sendable {
    /// `after` is why the connection before this one was given up.
    case connected(ConnectionRoute, milliseconds: Int, after: ConnectionDrop?)
    case failed(ConnectionRoute, ConnectionFailure)
    case dropped(ConnectionDrop)
    case network(NetworkKind, vpn: Bool)
  }

  public let id: Int
  public let at: Date
  public let kind: Kind
  /// The address that was tried; shown and exported only when the user asks for it.
  public let address: String?

  /// The event in words, with or without the address it was about.
  public func text(includeAddress: Bool = false) -> String {
    let to = includeAddress ? address.map { " [\($0)]" } ?? "" : ""
    switch kind {
    case .connected(let route, let milliseconds, let after):
      let why = after.map { ", reconnected after: \($0.rawValue)" } ?? ""
      return "Connected over \(route.rawValue)\(to), greeting \(milliseconds) ms\(why)"
    case .failed(let route, let failure): return "Failed over \(route.rawValue)\(to): \(failure.rawValue)"
    case .dropped(let reason): return "Dropped: \(reason.rawValue)"
    case .network(let kind, let vpn): return "Network: \(kind.rawValue)\(vpn ? " with VPN" : "")"
    }
  }
}

/// What the connections to one computer did since the app started: the last events, when it last answered and how much went
/// each way. It is kept in memory only, is bounded and can hold no token, file name or message, since it takes none.
public final class ConnectionLog: Sendable {
  public static let limit = 200

  public struct Snapshot: Equatable, Sendable {
    public fileprivate(set) var events: [ConnectionEvent] = []
    public fileprivate(set) var bytesSent = 0
    public fileprivate(set) var bytesReceived = 0
    public fileprivate(set) var lastSuccess: Date?
    /// How long the last greeting took to be answered.
    public fileprivate(set) var roundTrip: Int?
    fileprivate var number = 0
    fileprivate var dropped: ConnectionDrop?
  }

  private let state = OSAllocatedUnfairLock(initialState: Snapshot())

  public init() {}

  public var snapshot: Snapshot { state.withLock { $0 } }

  public func sent(_ bytes: Int) { state.withLock { $0.bytesSent += bytes } }

  public func received(_ bytes: Int) { state.withLock { $0.bytesReceived += bytes } }

  public func answered(at now: Date = .now) { state.withLock { $0.lastSuccess = now } }

  public func connected(address: String, roundTrip: Duration, at now: Date = .now) {
    let parts = roundTrip.components
    let milliseconds = Int(parts.seconds) * 1000 + Int(parts.attoseconds / 1_000_000_000_000_000)
    state.withLock { state in
      state.roundTrip = milliseconds
      state.lastSuccess = now
      let after = state.dropped
      state.dropped = nil
      Self.add(.connected(ConnectionRoute(address: address), milliseconds: milliseconds, after: after), address, now, to: &state)
    }
  }

  public func failed(address: String, _ failure: ConnectionFailure, at now: Date = .now) {
    state.withLock { Self.add(.failed(ConnectionRoute(address: address), failure), address, now, to: &$0) }
  }

  public func dropped(_ reason: ConnectionDrop, at now: Date = .now) {
    state.withLock { state in
      state.dropped = reason
      Self.add(.dropped(reason), nil, now, to: &state)
    }
  }

  public func network(_ kind: NetworkKind, vpn: Bool, at now: Date = .now) {
    state.withLock { Self.add(.network(kind, vpn: vpn), nil, now, to: &$0) }
  }

  /// The text the user exports. Addresses and the port are left out unless asked for; names of computers never appear.
  public func report(for host: SavedHost, includeAddresses: Bool, app: String, at now: Date = .now) -> String {
    let taken = snapshot
    let stamp = { (date: Date) in date.formatted(.iso8601) }
    var lines = [
      "Connection report, \(stamp(now))",
      "App version: \(app); protocol \(HostInfo.version)",
      "Computer: protocol \(host.version.map(String.init) ?? "unknown"), \(host.capabilities?.count ?? 0) capabilities listed",
      "State: \(host.state.title)",
      "Last success: \(taken.lastSuccess.map(stamp) ?? "none since the app started")",
      "Greeting round trip: \(taken.roundTrip.map { "\($0) ms" } ?? "unknown")",
      "Bytes sent: \(taken.bytesSent); received: \(taken.bytesReceived) (before TLS; previews not counted)",
    ]
    if includeAddresses {
      lines.append("Addresses: \(host.pairing.hosts.joined(separator: ", ")); port \(host.pairing.port)")
    }
    lines.append("Events, oldest first:")
    lines += taken.events.map { "\(stamp($0.at)) \($0.text(includeAddress: includeAddresses))" }
    return lines.joined(separator: "\n") + "\n"
  }

  private static func add(_ kind: ConnectionEvent.Kind, _ address: String?, _ now: Date, to state: inout Snapshot) {
    state.number += 1
    state.events.append(ConnectionEvent(id: state.number, at: now, kind: kind, address: address))
    if state.events.count > limit { state.events.removeFirst(state.events.count - limit) }
  }
}
