import Foundation

/// The system's notifications, so that tests can stand in for them.
public protocol AlertCenter: Sendable {
  /// Whether the user currently lets the app show notifications.
  func isAllowed() async -> Bool
  /// Asks the user, once; says whether notifications are allowed.
  func requestPermission() async -> Bool
  func post(_ alert: Alert) async throws
  /// Takes back notifications by name; nil takes back all.
  func withdraw(_ ids: [String]?) async
}

/// What is kept between launches. The app is started anew for most looks in the background.
public struct AlertState: Codable, Equatable, Sendable {
  /// The user asked for notifications. Off until then.
  public var enabled = false
  /// Nil until the computer was looked at once.
  public var ledger: AlertLedger?

  public init(enabled: Bool = false, ledger: AlertLedger? = nil) {
    self.enabled = enabled
    self.ledger = ledger
  }

  /// Reads the file; a missing or unreadable one is the state of a new install.
  public static func load(from file: URL) -> AlertState {
    (try? JSONDecoder().decode(AlertState.self, from: Data(contentsOf: file))) ?? AlertState()
  }

  public func save(to file: URL) throws {
    try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    try JSONEncoder().encode(self).write(to: file, options: .atomic)
  }
}

/// Turns looks at the computer into notifications. The computer is only asked for its list: reading a conversation would mark
/// it as read there, and nothing here can send a message or answer a request.
@MainActor
public final class Notifier {
  /// How a check ended.
  public enum Outcome: Equatable, Sendable {
    /// Notifications are off, in the app or in the system's settings.
    case off
    case checked
    case unreachable
    /// The computer no longer accepts this phone.
    case unpaired
  }

  private let center: any AlertCenter
  private let file: URL
  private var state: AlertState
  /// Counts the times the state was given up, so that a look started before does not write it back.
  private var generation = 0
  /// The check in progress, which the next one waits for, so that two never report the same event.
  private var last: Task<Outcome, Never>?

  public init(center: any AlertCenter, file: URL) {
    self.center = center
    self.file = file
    state = AlertState.load(from: file)
  }

  public var isEnabled: Bool { state.enabled }

  /// Switches notifications on, which needs the user's permission; says whether they are on.
  public func enable() async -> Bool {
    let started = generation
    guard await center.requestPermission(), started == generation else { return false }
    state.enabled = true
    keep()
    return true
  }

  /// Switches them off and takes back what is shown.
  public func disable() async {
    generation += 1
    state = AlertState()
    keep()
    await center.withdraw(nil)
  }

  /// Forgets what is known of the computer, after unpairing or pairing with another one. The choice of the user stays.
  public func reset() async {
    generation += 1
    state.ledger = nil
    keep()
    await center.withdraw(nil)
  }

  /// Looks at the computer and reports what is new. `quietly` records it without notifying, for what the user has just had on
  /// screen. The first look of a pairing is always quiet. The connection is closed afterwards.
  @discardableResult
  public func check(pairing: Pairing, client: any RemoteCalling, quietly: Bool = false) async -> Outcome {
    let previous = last
    let task = Task {
      _ = await previous?.value
      let outcome = await self.look(pairing: pairing, client: client, quietly: quietly)
      await client.close()
      return outcome
    }
    last = task
    return await withTaskCancellationHandler {
      await task.value
    } onCancel: {
      // The system gives a background task a short time. The connection does its work in tasks of its own, so it is closed to end
      // the wait for the computer.
      Task { await client.close() }
    }
  }

  private func look(pairing: Pairing, client: any RemoteCalling, quietly: Bool) async -> Outcome {
    let started = generation
    guard state.enabled, await center.isAllowed() else { return .off }
    let overview: Overview
    do {
      guard case .value(let value, _) = try await client.call(.overview, as: Overview.self, known: nil) else { return .unreachable }
      overview = value
    } catch RemoteError.unpaired {
      // What was shown leads to a computer that no longer lets this phone in.
      if started == generation { await reset() }
      return .unpaired
    } catch {
      return .unreachable
    }
    // Switched off or paired anew while the computer answered.
    guard started == generation else { return .off }
    let known = state.ledger?.computer == pairing.pin ? state.ledger : nil
    var ledger = known ?? AlertLedger(computer: pairing.pin)
    let (new, gone) = ledger.take(overview)
    if !gone.isEmpty { await center.withdraw(gone) }
    if !quietly && known != nil {
      for alert in new {
        guard started == generation else { return .off }
        do {
          try await center.post(alert)
        } catch {
          ledger.forget(alert)
        }
      }
    }
    guard started == generation else { return .off }
    state.ledger = ledger
    keep()
    return .checked
  }

  /// A state that cannot be written only means that an event may be reported again after a restart, under the same name.
  private func keep() {
    try? state.save(to: file)
  }
}
