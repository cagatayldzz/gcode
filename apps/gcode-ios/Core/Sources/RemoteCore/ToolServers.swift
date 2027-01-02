import Foundation

/// The file a tool server is defined in.
public enum ToolSource: String, Decodable, Sendable, CaseIterable {
  /// The profile's own file, offered to every project.
  case profile
  /// The project's `.mcp.json`.
  case project
}

/// A server as the phone writes it. There is no field for a credential: those are set up on the computer.
public enum ToolDraft: Equatable, Sendable {
  case http(url: String)
  case command(program: String, arguments: [String])

  /// What was typed, read as an address or as a program with arguments. The words go to the program as they are, so quotes
  /// mean nothing. Nil while nothing is written.
  public init?(typed: String) {
    let words = typed.split(whereSeparator: \.isWhitespace).map(String.init)
    guard let first = words.first else { return nil }
    self =
      first.hasPrefix("https://") || first.hasPrefix("http://")
      ? .http(url: typed.trimmingCharacters(in: .whitespacesAndNewlines))
      : .command(program: first, arguments: Array(words.dropFirst()))
  }

  var fields: [String: Any] {
    switch self {
    case .http(let url): ["kind": "http", "url": url]
    case .command(let program, let arguments): ["kind": "command", "command": program, "args": arguments]
    }
  }
}

/// One change to the tool servers of a project.
public enum ToolChange: Equatable, Sendable {
  /// A new server, which is off until it is switched on.
  case add(source: ToolSource, name: String, draft: ToolDraft)
  /// A new definition, which switches the server off.
  case edit(server: String, draft: ToolDraft)
  case remove(server: String)
  case enable(server: String)
  case disable(server: String)

  var fields: [String: Any] {
    switch self {
    case .add(let source, let name, let draft):
      ["action": "add", "source": source.rawValue, "name": name, "draft": draft.fields]
    case .edit(let server, let draft): ["action": "edit", "server": server, "draft": draft.fields]
    case .remove(let server): ["action": "remove", "server": server]
    case .enable(let server): ["action": "enable", "server": server]
    case .disable(let server): ["action": "disable", "server": server]
    }
  }
}

/// What is asked about the tool servers of a listed project.
public enum ToolServerRequest: Sendable {
  case list(project: String)
  /// The revision is that of the list the user looked at; the computer refuses the change once that is gone.
  case change(project: String, revision: String, ToolChange)

  var capability: Capability {
    switch self {
    case .list: .toolServers
    case .change: .changeToolServer
    }
  }

  var fields: [String: Any] {
    switch self {
    case .list(let project): return ["project": project]
    case .change(let project, let revision, let change):
      var fields = change.fields
      fields["project"] = project
      fields["revision"] = revision
      return fields
    }
  }

  /// A change keeps its operation id, so that a lost answer never repeats it.
  var effect: Effect {
    switch self {
    case .list: .read
    case .change(let project, _, _): .write(lane: "tools:\(project)", keeps: true)
    }
  }
}

/// One server as the computer shows it. What could hold a credential or a folder of the computer is masked there.
public struct ToolServerEntry: Decodable, Equatable, Sendable, Identifiable {
  public let id: String
  public let name: String
  public let source: ToolSource
  /// `http`, `command` or `other`.
  public let kind: String
  public let url: String?
  public let command: String?
  public let args: [String]
  /// The environment variables and headers, with their values only when they are references.
  public let settings: [String]
  /// Part of the definition is masked, so it can only be switched on or changed on the computer.
  public let hidden: Bool
  /// Whether the phone may write its file.
  public let writable: Bool
  public let enabled: Bool
  /// `found`, `missing` or `unchecked`; nothing is started or contacted to find out.
  public let health: String

  /// The address or command line as far as it is shown.
  public var runs: String {
    url ?? ([command].compactMap { $0 } + args).joined(separator: " ")
  }

  /// What the phone says about whether it would start.
  public var healthNote: String {
    switch health {
    case "found": String(localized: "Program installed")
    case "missing": String(localized: "Program not installed")
    default: String(localized: "Not checked")
    }
  }

  /// Whether its definition can be written again from the phone without losing anything.
  public var editable: Bool { writable && !hidden && settings.isEmpty }
}

/// The tool servers of one project as last read.
public struct ToolServerList: Decodable, Equatable, Sendable {
  public let trusted: Bool
  /// Whether the computer lets phones change them.
  public let manageable: Bool
  public let revision: String
  public let servers: [ToolServerEntry]
  /// How many further servers are not listed.
  public let more: Int

  /// Whether a change can be asked for at all.
  public var changeable: Bool { trusted && manageable }
}
