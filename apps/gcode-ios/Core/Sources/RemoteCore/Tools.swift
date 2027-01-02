import Foundation

/// One of the computer's small tools.
public enum ToolRequest: Equatable, Sendable {
  case packages(project: String)
  case runningCommands
  /// Sends Ctrl+C to a listed terminal, or with `force` ends its shell.
  case stopCommand(id: Int, force: Bool)
  case notices
  /// Removes one notification, or all of them without one.
  case dismissNotice(time: Int?, message: String?)
  case snippets(language: String)
  case feedback
  /// Something about the debugger of a project.
  case debug(project: String, DebugCommand)
  case trustList
  case distrust(project: String)
  case environment(project: String, EnvironmentCommand)
  case secrets(SecretCommand)
  case profiles(ProfileCommand)
  case skills
  /// The sizes of the app's data, after removing one leftover when named.
  case storage(clean: String?)
  case backup(BackupCommand)
  case workspaceExport
  case workspaceImport(text: String)
  case hostingAccounts(HostingAccountCommand)
  case agentAccounts(AgentAccountCommand)
  case computerTerminal(ComputerTerminalCommand)
  case deviceSetup(DeviceSetupCommand)
  case design(project: String, DesignCommand)
  case spotify(SpotifyCommand)

  var capability: Capability {
    switch self {
    case .packages: .packages
    case .runningCommands: .runningCommands
    case .stopCommand: .stopCommand
    case .notices: .notices
    case .dismissNotice: .dismissNotice
    case .snippets: .snippets
    case .feedback: .feedback
    case .debug: .debug
    case .trustList: .trustList
    case .distrust: .distrust
    case .environment: .environment
    case .secrets: .secrets
    case .profiles: .profiles
    case .skills: .skills
    case .storage: .storage
    case .backup: .backup
    case .workspaceExport: .workspaceExport
    case .workspaceImport: .workspaceImport
    case .hostingAccounts: .hostingAccounts
    case .agentAccounts: .agentAccounts
    case .computerTerminal: .computerTerminal
    case .deviceSetup: .deviceSetup
    case .design: .design
    case .spotify: .spotify
    }
  }

  var effect: Effect {
    switch self {
    case .packages, .runningCommands, .notices, .snippets, .feedback, .trustList, .skills, .storage(nil), .workspaceExport,
      .environment(_, .list), .secrets(.list), .profiles(.list), .backup(.check), .backup(.preview), .hostingAccounts(.list),
      .agentAccounts(.list), .computerTerminal(.look), .deviceSetup(.options), .design, .spotify(.look):
      .read
    case .distrust, .environment, .secrets, .profiles, .storage, .workspaceImport: .write(lane: "computer", keeps: false)
    case .backup: .write(lane: "backup", keeps: false)
    case .hostingAccounts, .agentAccounts: .write(lane: "accounts", keeps: false)
    case .computerTerminal: .write(lane: "computer-terminal", keeps: false)
    case .deviceSetup: .write(lane: "devices", keeps: false)
    case .spotify: .write(lane: "spotify", keeps: false)
    case .stopCommand: .write(lane: "commands", keeps: false)
    case .dismissNotice: .write(lane: "notices", keeps: false)
    case .debug(_, .look): .read
    // A step is taken once and in order.
    case .debug(let project, _): .write(lane: "debug:\(project)", keeps: false)
    }
  }

  var fields: [String: Any] {
    switch self {
    case .packages(let project): ["project": project]
    case .stopCommand(let id, let force): ["terminal": id, "force": force]
    case .snippets(let language): ["language": language]
    case .dismissNotice(let time?, let message?): ["time": time, "message": message]
    case .distrust(let project): ["project": project]
    case .environment(let project, let command): command.fields.merging(["project": project]) { first, _ in first }
    case .secrets(let command): command.fields
    case .profiles(let command): command.fields
    case .storage(let clean?): ["clean": clean]
    case .backup(let command): command.fields
    case .workspaceImport(let text): ["text": text]
    case .hostingAccounts(let command): command.fields
    case .agentAccounts(let command): command.fields
    case .computerTerminal(let command): command.fields
    case .deviceSetup(let command): command.fields
    case .design(let project, let command): command.fields.merging(["project": project]) { first, _ in first }
    case .spotify(let command): ["action": command.rawValue]
    case .runningCommands, .notices, .dismissNotice, .feedback, .trustList, .skills, .storage, .workspaceExport: [:]
    case .debug(let project, let command): command.fields.merging(["project": project]) { first, _ in first }
    }
  }
}

/// A snippet's body as the text to insert, with where the cursor goes, read as the computer reads it.
public struct SnippetText: Equatable, Sendable {
  public let text: String
  /// The place of the first numbered stop, or of `$0`, or the end; in UTF-16 units as text views count.
  public let cursor: Int

  public init(_ body: String, indent: String, unit: String) {
    var text = ""
    var first: (number: Int, at: Int)?
    var last: Int?
    var rest = Substring(body)
    let stop = /^\$(?:\{(\d+)(?::([^}]*))?\}|(\d+))/
    while let character = rest.first {
      if let found = rest.prefixMatch(of: stop), let number = Int(found.1 ?? found.3 ?? "") {
        let at = text.utf16.count
        if number == 0 {
          last = at
        } else if number < first?.number ?? .max {
          first = (number, at)
        }
        text += found.2 ?? ""
        rest = rest[found.range.upperBound...]
        continue
      }
      switch character {
      case "\n": text += "\n" + indent
      case "\t": text += unit
      default: text.append(character)
      }
      rest = rest.dropFirst()
    }
    self.text = text
    cursor = first?.at ?? last ?? text.utf16.count
  }
}

/// What is asked of the debugger.
public enum DebugCommand: Equatable, Sendable {
  case look
  case start(file: String, name: String)
  case resume, pause, stepOver, stepInto, stepOut, stop
  case select(frame: Int)
  case toggle(key: String)
  case breakpoint(file: String, line: Int)

  var fields: [String: Any] {
    switch self {
    case .look: ["action": "look"]
    case .start(let file, let name): ["action": "start", "file": file, "name": name]
    case .resume: ["action": "continue"]
    case .pause: ["action": "pause"]
    case .stepOver: ["action": "step_over"]
    case .stepInto: ["action": "step_into"]
    case .stepOut: ["action": "step_out"]
    case .stop: ["action": "stop"]
    case .select(let frame): ["action": "select", "frame": frame]
    case .toggle(let key): ["action": "toggle", "key": key]
    case .breakpoint(let file, let line): ["action": "breakpoint", "file": file, "line": line]
    }
  }
}

/// How the debugger stands.
public struct DebugState: Decodable, Equatable, Sendable {
  public struct Frame: Decodable, Equatable, Identifiable, Sendable {
    public let id: Int
    public let name: String
    public let file: String?
    public let line: Int
  }

  public struct Row: Decodable, Equatable, Identifiable, Sendable {
    public let key: String
    public let name: String
    public let value: String?
    public let depth: Int
    public let open: Bool
    public let expandable: Bool
    public var id: String { key }
  }

  public struct Mark: Decodable, Hashable, Sendable {
    public let file: String
    public let line: Int
  }

  public let status: String
  public let reason: String?
  public let title: String?
  public let frames: [Frame]
  public let selected: Int?
  public let rows: [Row]
  public let output: String
  public let breakpoints: [Mark]
}

/// What is done with a project's environment profiles. Values are only ever written.
public enum EnvironmentCommand: Equatable, Sendable {
  case list
  case set(profile: String, name: String, value: String)
  case remove(profile: String, name: String)
  case activate(profile: String)

  var fields: [String: Any] {
    switch self {
    case .list: ["action": "list"]
    case .set(let profile, let name, let value): ["action": "set", "profile": profile, "name": name, "value": value]
    case .remove(let profile, let name): ["action": "remove", "profile": profile, "name": name]
    case .activate(let profile): ["action": "activate", "profile": profile]
    }
  }
}

/// What is done with the computer's named secrets. Values are only ever written.
public enum SecretCommand: Equatable, Sendable {
  case list
  case set(name: String, category: String, value: String)
  case remove(name: String)

  var fields: [String: Any] {
    switch self {
    case .list: ["action": "list"]
    case .set(let name, let category, let value): ["action": "set", "name": name, "category": category, "value": value]
    case .remove(let name): ["action": "remove", "name": name]
    }
  }
}

/// What is done with the app's profiles.
public enum ProfileCommand: Equatable, Sendable {
  case list
  case add(name: String)
  case rename(id: String, name: String)
  case delete(id: String)

  var fields: [String: Any] {
    switch self {
    case .list: ["action": "list"]
    case .add(let name): ["action": "add", "name": name]
    case .rename(let id, let name): ["action": "rename", "profile": id, "name": name]
    case .delete(let id): ["action": "delete", "profile": id]
    }
  }
}

/// What is done with the newest backup.
public enum BackupCommand: Equatable, Sendable {
  case check, preview, undo
  case restore(merge: Bool)

  var fields: [String: Any] {
    switch self {
    case .check: ["action": "check"]
    case .preview: ["action": "preview"]
    case .undo: ["action": "undo"]
    case .restore(let merge): ["action": "restore", "merge": merge]
    }
  }
}

/// What is done with the Git hosting accounts. A token is only ever written.
public enum HostingAccountCommand: Equatable, Sendable {
  case list
  case connect(provider: String, host: String, organization: String, token: String)
  case disconnect(key: String)

  var fields: [String: Any] {
    switch self {
    case .list: ["action": "list"]
    case .connect(let provider, let host, let organization, let token):
      ["action": "connect", "provider": provider, "host": host, "organization": organization, "token": token]
    case .disconnect(let key): ["action": "disconnect", "key": key]
    }
  }
}

/// What is done with the assistants' sign-ins; a nil account is the built-in one.
public enum AgentAccountCommand: Equatable, Sendable {
  case list
  case add(agent: String)
  case signIn(agent: String, account: String?)
  case signOut(agent: String, account: String?)
  case remove(account: String)

  var fields: [String: Any] {
    var fields: [String: Any]
    switch self {
    case .list: fields = ["action": "list"]
    case .add(let agent): fields = ["action": "add", "agent": agent]
    case .signIn(let agent, let account):
      fields = ["action": "sign_in", "agent": agent]
      if let account { fields["account"] = account }
    case .signOut(let agent, let account):
      fields = ["action": "sign_out", "agent": agent]
      if let account { fields["account"] = account }
    case .remove(let account): fields = ["action": "remove", "account": account]
    }
    return fields
  }
}

/// What is done with the computer's own terminal.
public enum ComputerTerminalCommand: Equatable, Sendable {
  case look
  case line(String)
  case interrupt

  var fields: [String: Any] {
    switch self {
    case .look: ["action": "look"]
    case .line(let text): ["action": "line", "text": text]
    case .interrupt: ["action": "interrupt"]
    }
  }
}

/// Making devices and downloading what they run on.
public enum DeviceSetupCommand: Equatable, Sendable {
  case options
  case create(platform: String, name: String, kind: String, system: String)
  case download(platform: String, system: String)

  var fields: [String: Any] {
    switch self {
    case .options: ["action": "options"]
    case .create(let platform, let name, let kind, let system):
      ["action": "create", "platform": platform, "name": name, "kind": kind, "system": system]
    case .download(let platform, let system): ["action": "download", "platform": platform, "system": system]
    }
  }
}

/// What is looked at among a project's designs.
public enum DesignCommand: Equatable, Sendable {
  case list
  case board(file: String, board: String)

  var fields: [String: Any] {
    switch self {
    case .list: ["action": "list"]
    case .board(let file, let board): ["action": "board", "file": file, "board": board]
    }
  }
}

/// A button of the computer's Spotify player.
public enum SpotifyCommand: String, Equatable, Sendable {
  case look, toggle, next, previous
}
