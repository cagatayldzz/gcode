import CryptoKit
import Foundation

#if os(iOS)
  import ActivityKit
#endif

/// Push notifications through the computer's configured sender. They are a choice of their own beside the local notifications:
/// the phone hands Apple's delivery token to the paired computer, and what arrives carries an opaque event id only, so that
/// everything shown after a tap is read from the computer.

/// Which of Apple's push services issued the token of this build.
public enum PushEnvironment: String, Sendable {
  case sandbox, production
}

/// What the phone asks of the computer about push.
public enum PushRequest: Sendable, Equatable {
  /// Where to tell this phone; `activity` is the token of a running Live Activity.
  case register(device: String, token: String, environment: PushEnvironment, tag: String, activity: String?)
  case revoke(device: String)
  /// Where the event of a notification leads.
  case event(String)

  public var capability: Capability {
    switch self {
    case .register: .pushRegister
    case .revoke: .pushRevoke
    case .event: .pushEvent
    }
  }

  var fields: [String: Any] {
    switch self {
    case .register(let device, let token, let environment, let tag, let activity):
      var fields: [String: Any] = ["device": device, "token": token, "environment": environment.rawValue, "tag": tag]
      fields["activity"] = activity
      return fields
    case .revoke(let device): return ["device": device]
    case .event(let event): return ["event": event]
    }
  }
}

/// The answer to a registration: why the last delivery through the sender failed, if it did.
struct PushRegistered: Decodable, Sendable {
  let problem: String?
}

/// Where an event leads, as the computer remembers it.
struct PushTarget: Decodable, Sendable {
  let thread: String
  let request: String?
  let waits: Bool
}

/// What a push notification carries. It names no conversation: the computer is asked.
public struct PushRoute: Equatable, Sendable {
  public let event: String
  /// The phone's own name for the pairing the event belongs to.
  public let tag: String

  public init?(values: [AnyHashable: Any]) {
    guard let event = values["event"] as? String, let tag = values["host"] as? String else { return nil }
    (self.event, self.tag) = (event, tag)
  }

  /// The computer's name of an event, so that a local notification is not made for what already arrived by push.
  public static func eventID(tag: String, alert: Alert) -> String {
    let what =
      switch alert.kind {
      case .waiting(let request): request ?? ""
      case .finished: "finished:\(alert.updated)"
      }
    let digest = SHA256.hash(data: Data("\(tag)\n\(alert.thread)\n\(what)".utf8))
    return digest.prefix(16).map { String(format: "%02x", $0) }.joined()
  }
}

/// What the computer is doing, in counts only: all that a Live Activity shows and all that its pushes carry.
public struct WorkState: Codable, Hashable, Sendable {
  public var working: Int
  public var waiting: Int

  public init(working: Int, waiting: Int) {
    (self.working, self.waiting) = (working, waiting)
  }

  /// Counted as the computer counts: a conversation that waits is not also counted as working.
  public init(_ overview: Overview) {
    working = overview.threads.filter { $0.status == .working && $0.waiting == 0 }.count
    waiting = overview.threads.reduce(0) { $0 + $1.waiting }
  }

  public var isActive: Bool { working + waiting > 0 }
}

#if os(iOS)
  /// The Live Activity of ongoing work, shared by the app and its widget extension.
  public struct WorkAttributes: ActivityAttributes {
    public typealias ContentState = WorkState

    public init() {}
  }
#endif

/// What is kept of push between launches.
public struct PushState: Codable, Equatable, Sendable {
  /// The user asked for push. Off until then.
  public var enabled = false
  /// This phone's id for the computer, and the tag of the pairing it registered with.
  public var device = ""
  public var tag = ""
  public var computer = ""
  public var token = ""
  /// The user asked for a Live Activity too.
  public var live = false
}

/// Keeps the computer told where to push to this phone.
@MainActor
public final class PushRegistrar {
  /// How the latest registration ended.
  public enum Status: Equatable, Sendable {
    case off
    /// Apple has not given a token yet.
    case waitingForToken
    case registered
    /// Registered, or refused: what the computer said, to be shown.
    case problem(String)
    case unreachable
  }

  private let file: URL
  public private(set) var state: PushState
  /// The token of the running Live Activity, which lasts no longer than the activity and is not kept.
  public var activity: String?
  private let environment: PushEnvironment

  public init(file: URL, environment: PushEnvironment) {
    self.file = file
    self.environment = environment
    state = (try? JSONDecoder().decode(PushState.self, from: Data(contentsOf: file))) ?? PushState()
  }

  public var isEnabled: Bool { state.enabled }

  public func enable() {
    state.enabled = true
    keep()
  }

  public func setLive(_ live: Bool) {
    state.live = live
    keep()
  }

  /// A new or rotated token from Apple.
  public func received(token: Data) {
    state.token = token.map { String(format: "%02x", $0) }.joined()
    keep()
  }

  /// Sends the registration, which also tells the computer that this phone is still there. The connection is closed afterwards.
  public func register(computer: String, client: any RemoteCalling) async -> Status {
    guard state.enabled else { return await finish(.off, client) }
    guard !state.token.isEmpty else { return await finish(.waitingForToken, client) }
    // Another pairing gets another tag, so that what the earlier computer still sends is ignored.
    if state.computer != computer {
      (state.computer, state.tag, state.device) = (computer, UUID().uuidString, UUID().uuidString)
      keep()
    }
    let request = PushRequest.register(
      device: state.device, token: state.token, environment: environment, tag: state.tag, activity: activity)
    do {
      let answer = try await client.call(.push(request), as: PushRegistered.self, known: nil)
      guard case .value(let registered, _) = answer else { return await finish(.unreachable, client) }
      return await finish(registered.problem.map(Status.problem) ?? .registered, client)
    } catch RemoteError.unsupported {
      return await finish(.problem(String(localized: "Update the app on your computer to use push notifications.")), client)
    } catch RemoteError.refused(let reason) {
      return await finish(.problem(reason), client)
    } catch {
      return await finish(.unreachable, client)
    }
  }

  /// Ends the tie to the computer registered with and keeps the choice and the token, for moving to another computer. Returns
  /// the revocation to send to the one left; nil when nothing was registered. The state changes before this returns, so that a
  /// registration with the next computer cannot be undone by it.
  public func leave() -> PushRequest? {
    let device = state.device
    (state.device, state.tag, state.computer) = ("", "", "")
    activity = nil
    keep()
    return device.isEmpty ? nil : .revoke(device: device)
  }

  /// Switches push off and tells the computer, when it can be reached. The caller also gives up the token with the system,
  /// which stops delivery when the computer cannot be told.
  public func disable(client: (any RemoteCalling)?) async {
    let device = state.device
    state = PushState()
    activity = nil
    keep()
    guard let client else { return }
    if !device.isEmpty {
      _ = try? await client.call(.push(.revoke(device: device)), as: Nothing.self, known: nil)
    }
    await client.close()
  }

  /// Whether a notification belongs to the pairing this phone has now.
  public func accepts(_ route: PushRoute) -> Bool {
    state.enabled && route.tag == state.tag
  }

  /// Where a tapped notification leads; nil when the computer cannot be asked or no longer knows the event.
  public func resolve(_ route: PushRoute, client: any RemoteCalling) async -> AlertRoute? {
    let answer = try? await client.call(.push(.event(route.event)), as: PushTarget.self, known: nil)
    await client.close()
    guard case .value(let target, _) = answer else { return nil }
    return AlertRoute(computer: state.computer, thread: target.thread, request: target.request, waits: target.waits)
  }

  private func finish(_ status: Status, _ client: any RemoteCalling) async -> Status {
    await client.close()
    return status
  }

  /// A state that cannot be written only means registering anew after a restart.
  private func keep() {
    try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    try? JSONEncoder().encode(state).write(to: file, options: .atomic)
  }
}
