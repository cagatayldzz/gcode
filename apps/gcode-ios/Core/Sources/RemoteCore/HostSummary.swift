import Foundation
import Observation

/// A profile of the computer. Only one with a window open there can be read.
public struct ProfileEntry: Decodable, Hashable, Sendable, Identifiable {
  public let id: String
  public let name: String
  public let open: Bool
}

/// The tokens and the estimated cost of a period.
public struct Totals: Decodable, Equatable, Sendable {
  public let tokens: Int
  public let input: Int
  public let written: Int
  public let cached: Int
  public let output: Int
  public let thinking: Int
  /// Dollars at list prices; nil when no model used has a price.
  public let cost: Double?
  public let saved: Double
  public let sessions: Int
  /// Tokens of models without a price, which the cost leaves out.
  public let unpriced: Int
}

/// One of the two limit windows of an account.
public struct LimitWindow: Decodable, Equatable, Sendable {
  public let window: String
  /// The share used, where 1 is all of it.
  public let used: Double
  /// When it starts again, in seconds since 1970.
  public let resets: Int?
  /// The assistant's words for that time.
  public let said: String?

  public var title: String {
    switch window {
    case "five_hours": String(localized: "5 hours")
    case "week": String(localized: "Week")
    default: window
    }
  }

  /// The share as the computer shows it.
  public var percent: Int { Int((used * 100).rounded()) }
}

/// One sign-in of an assistant.
public struct AccountUsage: Decodable, Equatable, Sendable, Identifiable {
  public enum Limits: String, Decodable, Sendable {
    case known, waiting, silent
  }

  public let id: String
  public let assistant: String
  public let account: String
  public let chosen: Bool
  public let limits: Limits
  public let read: Int
  public let windows: [LimitWindow]
  /// Nil when the computer has no session logs of the account.
  public let totals: Totals?
}

/// The totals of one assistant over all its sign-ins.
public struct AssistantTotals: Decodable, Equatable, Sendable {
  public let name: String
  public let totals: Totals
}

/// The usage of a profile's accounts over one period.
public struct UsageSummary: Decodable, Equatable, Sendable {
  public let profile: ProfileEntry
  public let days: Int
  public let from: Int
  public let to: Int
  public let total: Totals?
  public let assistants: [AssistantTotals]
  public let accounts: [AccountUsage]

  /// Whether an assistant is still being asked, so that another look will bring its figures.
  public var waiting: Bool { accounts.contains { $0.limits == .waiting } }
}

/// The settings of the computer in force for a profile.
public struct HostSettings: Decodable, Equatable, Sendable {
  public struct Assistant: Decodable, Equatable, Sendable {
    public let name: String?
    public let conversations: Bool
    public let mode: String?
    public let plan: Bool
  }

  public struct General: Decodable, Equatable, Sendable {
    public let checkUpdates: Bool
    public let autoSave: Bool
    public let confirmQuit: Bool
    public let keepAwake: String
    public let persistentTerminals: Bool
    public let shellIntegration: Bool
    public let branchAfterTurn: Bool
    public let mergeAfterTurn: Bool
    public let commentOnIssues: Bool
    public let verifyIssues: Bool
    /// The spending limits in tokens, 0 for none; nil from a computer that does not send them.
    public let capTurn: Int?
    public let capThread: Int?
    public let capWorkflow: Int?

    enum CodingKeys: String, CodingKey {
      case checkUpdates = "check_updates"
      case autoSave = "auto_save"
      case confirmQuit = "confirm_quit"
      case keepAwake = "keep_awake"
      case persistentTerminals = "persistent_terminals"
      case shellIntegration = "shell_integration"
      case branchAfterTurn = "branch_after_turn"
      case mergeAfterTurn = "merge_after_turn"
      case commentOnIssues = "comment_on_issues"
      case verifyIssues = "verify_issues"
      case capTurn = "cap_turn"
      case capThread = "cap_thread"
      case capWorkflow = "cap_workflow"
    }
  }

  public struct Language: Decodable, Equatable, Sendable, Identifiable {
    public let family: String
    public let name: String
    public let enabled: Bool
    /// `found`, `missing` or `project`.
    public let program: String
    public let chosen: Bool
    public let running: Int
    public var id: String { family }

    /// What the server is doing, in words.
    public var status: String {
      if running > 0 { return String(localized: "Running") }
      let where_ =
        switch program {
        case "found": String(localized: "Installed")
        case "project": String(localized: "Looked for in each project")
        default: String(localized: "Not installed")
        }
      return enabled ? where_ : String(localized: "Off · \(where_)")
    }
  }

  public let profiles: [ProfileEntry]
  public let profile: String
  public let assistant: Assistant
  public let general: General
  public let languages: [Language]
  /// Whether the computer lets this phone change settings; nil from one that cannot.
  public let editable: Bool?
}

/// How the computer's backups stand.
public struct BackupStatus: Decodable, Equatable, Sendable {
  public let health: String
  /// How old the last backup is, when it is too old.
  public let days: Int?
  public let running: Bool
  /// The choices about automatic backups; nil from an earlier computer.
  public let interval: String?
  public let onQuit: Bool?
  public let afterChanges: Bool?
  public let remind: Bool?

  private enum CodingKeys: String, CodingKey {
    case health, days, running, interval, remind
    case onQuit = "on_quit"
    case afterChanges = "after_changes"
  }

  public var words: String {
    if running { return String(localized: "Backing up…") }
    return switch health {
    case "fine": String(localized: "Up to date")
    case "missing": String(localized: "Never backed up")
    case "stale": String(localized: "Last backup \(days ?? 0) days ago")
    case "failed": String(localized: "The last backup failed. See your computer.")
    default: String(localized: "Unknown")
    }
  }
}

/// The value a setting is changed to.
public enum SettingValue: Equatable, Sendable {
  case flag(Bool)
  case text(String)
  case number(Int)

  var object: Any {
    switch self {
    case .flag(let value): value
    case .text(let value): value
    case .number(let value): value
    }
  }
}

/// What the phone has read about the computer itself, for one profile and period. Choosing another drops what was read at once,
/// so that figures of one profile or period are never shown under another. The choice stays on the phone: nothing on the
/// computer changes with it.
@MainActor @Observable
public final class HostSummary {
  /// The chosen profile; nil for the one the computer used last.
  public private(set) var profile: String?
  /// The chosen period.
  public private(set) var days = 7
  public private(set) var usage: UsageSummary?
  public private(set) var settings: HostSettings?
  /// The profiles of the computer, which outlive a change of the choice.
  public private(set) var profiles: [ProfileEntry] = []
  /// Why the last read failed.
  public private(set) var problem: String?

  /// The periods the computer offers.
  public static let periods = [1, 7, 30, 90]

  public init() {}

  /// The profile shown: the chosen one, else the one the computer answered for.
  public var shownProfile: String? { profile ?? usage?.profile.id ?? settings?.profile }

  public func choose(profile: String?) {
    guard profile != self.profile else { return }
    self.profile = profile
    (usage, settings, problem) = (nil, nil, nil)
  }

  public func choose(days: Int) {
    guard days != self.days else { return }
    self.days = days
    (usage, problem) = (nil, nil)
  }

  /// Reads the usage of the choice. An answer for a choice left meanwhile is dropped.
  public func readUsage(from session: Session) async {
    let asked = (profile, days)
    do {
      let answer = try await session.read(.usage(profile: asked.0, days: asked.1), as: UsageSummary.self)
      guard asked == (profile, days) else { return }
      if let answer { usage = answer.value }
      problem = nil
    } catch {
      guard asked == (profile, days), !Task.isCancelled else { return }
      problem = error.localizedDescription
    }
  }

  /// Reads the settings in force for the chosen profile.
  public func readSettings(from session: Session) async {
    let asked = profile
    do {
      let answer = try await session.read(.settings(profile: asked), as: HostSettings.self)
      guard asked == profile else { return }
      if let answer {
        settings = answer.value
        profiles = answer.value.profiles
      }
      problem = nil
    } catch {
      guard asked == profile, !Task.isCancelled else { return }
      problem = error.localizedDescription
    }
  }
}

/// Dollars as the computer writes them, with cents and grouped thousands.
public func money(_ value: Double) -> String {
  let cents = Int((value * 100).rounded())
  var whole = String(cents / 100)
  var at = whole.count
  while at > 3 {
    at -= 3
    whole.insert(",", at: whole.index(whole.startIndex, offsetBy: at))
  }
  return "$\(whole).\(cents % 100 < 10 ? "0" : "")\(cents % 100)"
}

/// A count in few characters, as the computer writes it.
public func short(_ count: Int) -> String {
  // The computer always writes a point, whatever the phone's region writes.
  let scaled = { (by: Double, places: Int, unit: String) in
    String(format: "%.\(places)f\(unit)", locale: Locale(identifier: "en_US_POSIX"), Double(count) / by)
  }
  return switch count {
  case ..<1_000: String(count)
  case ..<1_000_000: scaled(1e3, 1, "K")
  case ..<1_000_000_000: scaled(1e6, 1, "M")
  default: scaled(1e9, 2, "B")
  }
}
