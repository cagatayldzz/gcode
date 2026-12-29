import Foundation

/// How often an automation runs.
public enum Frequency: String, Codable, CaseIterable, Sendable {
  case minute
  case fiveMinutes = "fiveminutes"
  case tenMinutes = "tenminutes"
  case fifteenMinutes = "fifteenminutes"
  case thirtyMinutes = "thirtyminutes"
  case hour, day, week

  /// Whether it repeats within a day: such a schedule counts from when it is saved and has no time of day.
  public var withinDay: Bool { self != .day && self != .week }
}

/// The scheduled tasks of the computer, with what a new one can be made of. The computer keeps the schedule and starts the runs;
/// the phone only shows them and asks for changes.
public struct AutomationList: Decodable, Equatable, Sendable {
  public struct Agent: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
  }

  public struct Template: Decodable, Hashable, Sendable {
    public let name: String
    public let every: Frequency
    public let prompt: String
  }

  /// Whether the computer runs automations; while its extension is off nothing changes or starts them.
  public let on: Bool
  /// The computer's time zone.
  public let zone: String
  public let projects: [Project]
  public let agents: [Agent]
  public let templates: [Template]
  public let automations: [Automation]

  public func automation(_ id: String) -> Automation? {
    automations.first { $0.id == id }
  }
}

/// Where a schedule stands. A state this app does not know yet reads as scheduled.
public enum AutomationState: String, Decodable, Sendable {
  case scheduled, due, running, paused, completed

  public init(from decoder: Decoder) throws {
    let name = try decoder.singleValueContainer().decode(String.self)
    self = AutomationState(rawValue: name) ?? .scheduled
  }
}

/// One run of an automation.
public struct AutomationRun: Decodable, Hashable, Sendable {
  public enum Outcome: String, Decodable, Sendable {
    case running, succeeded, failed
  }

  /// Seconds since 1970.
  public let started: UInt64
  /// Nil while it runs, or when the computer did not see it end.
  public let ended: UInt64?
  public let outcome: Outcome
  /// Why it failed; empty otherwise.
  public let reason: String
  /// Which try for its due time it is, from 1.
  public let attempt: Int
  /// The conversation it ran in; nil when it could not start or the computer no longer has it.
  public let conversation: String?
}

/// One scheduled task.
public struct Automation: Decodable, Equatable, Sendable, Identifiable {
  public let id: String
  public let name: String
  public let prompt: String
  public let project: String
  public let projectName: String
  public let agent: String
  public let agentName: String
  public let once: Bool
  public let every: Frequency
  /// `HH:MM` on the clock of the schedule's zone.
  public let time: String
  /// Monday is 0.
  public let weekday: Int
  /// Empty follows the computer's clock.
  public let zone: String
  public let enabled: Bool
  public let completed: Bool
  public let state: AutomationState
  /// Seconds since 1970; nil while paused or finished.
  public let nextRun: UInt64?
  /// When a failed run is tried again.
  public let retryAt: UInt64?
  /// The newest first.
  public let runs: [AutomationRun]

  enum CodingKeys: String, CodingKey {
    case id, name, prompt, project, agent, once, every, time, weekday, zone, enabled, completed, state, runs
    case projectName = "project_name"
    case agentName = "agent_name"
    case nextRun = "next_run"
    case retryAt = "retry_at"
  }
}

/// What the form of an automation holds, as it is sent to the computer.
public struct AutomationDraft: Equatable, Sendable {
  public var name = ""
  public var prompt = ""
  public var project = ""
  public var agent = ""
  public var once = false
  public var every = Frequency.day
  public var time = "09:00"
  public var weekday = 0
  public var zone = ""

  public init() {}

  /// The form of a saved automation.
  public init(_ automation: Automation) {
    (name, prompt, project, agent) = (automation.name, automation.prompt, automation.project, automation.agent)
    (once, every, time, weekday, zone) = (automation.once, automation.every, automation.time, automation.weekday, automation.zone)
  }

  /// A new one, in the first project and agent the computer offers unless `project` is one of them.
  public init(list: AutomationList, project: String?, template: AutomationList.Template? = nil) {
    let listed = list.projects.first { $0.path == project } ?? list.projects.first
    (self.project, agent) = (listed?.path ?? "", list.agents.first?.id ?? "")
    if let template {
      (name, prompt, every) = (template.name, template.prompt, template.every)
    }
  }

  public var isComplete: Bool {
    !project.isEmpty && !agent.isEmpty && [name, prompt].allSatisfy { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
  }

  var object: [String: Any] {
    [
      "name": name, "prompt": prompt, "project": project, "agent": agent, "once": once, "every": every.rawValue, "time": time,
      "weekday": weekday, "zone": zone,
    ]
  }
}

/// The zone a schedule's time of day is meant in: its own, or the computer's when it follows that clock.
public func scheduleZone(_ zone: String, computer: String) -> TimeZone? {
  TimeZone(identifier: zone.isEmpty ? computer : zone)
}
