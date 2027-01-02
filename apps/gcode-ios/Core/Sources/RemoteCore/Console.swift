import Foundation
import Observation

/// What a new terminal runs.
public enum ShellStart: Hashable, Sendable {
  /// The login shell, in a tab of its own.
  case shell
  /// The login shell in a pane split off a terminal, beside it or below it.
  case split(terminal: String, down: Bool)
  /// One of the project's tasks, by the id it was listed with.
  case task(String)
  /// A saved SSH connection, by its name.
  case ssh(String)
}

/// Keys or text for a terminal: the text is pasted first, then the key is pressed.
public struct Typed: Hashable, Sendable {
  public var text: String?
  public var key: String?
  public var control: Bool

  public init(text: String? = nil, key: String? = nil, control: Bool = false) {
    self.text = text
    self.key = key
    self.control = control
  }
}

/// How many characters fit on the phone.
public struct ConsoleSize: Hashable, Sendable {
  public let columns: Int
  public let lines: Int

  public init(columns: Int, lines: Int) {
    self.columns = columns
    self.lines = lines
  }
}

/// A request about the terminals of the computer. An empty project is the home folder.
public enum TerminalRequest: Sendable {
  case shells(project: String)
  /// `request` is an id of the phone's own, so that asking again opens no second terminal.
  case open(project: String, request: String, start: ShellStart)
  case close(TerminalRef)
  case type(TerminalRef, Typed)
  /// The terminal with up to `history` rows above its screen, followed by its changes. With a size the program takes it.
  case console(TerminalRef, history: Int, size: ConsoleSize?)

  var capability: Capability {
    switch self {
    case .shells: .shells
    case .open: .openShell
    case .close: .closeShell
    case .type: .shellInput
    case .console: .console
    }
  }

  /// The fields of the request beside its method.
  var fields: [String: Any] {
    var object: [String: Any] = [:]
    switch self {
    case .shells(let project):
      object["project"] = project
    case .open(let project, let request, let start):
      (object["project"], object["request"]) = (project, request)
      switch start {
      case .shell:
        object["kind"] = "shell"
      case .split(let terminal, let down):
        (object["kind"], object["split"], object["down"]) = ("shell", terminal, down)
      case .task(let task):
        (object["kind"], object["task"]) = ("task", task)
      case .ssh(let profile):
        (object["kind"], object["profile"]) = ("ssh", profile)
      }
    case .close(let ref):
      (object["project"], object["terminal"]) = (ref.project, ref.id)
    case .type(let ref, let typed):
      (object["project"], object["terminal"]) = (ref.project, ref.id)
      object["text"] = typed.text
      object["key"] = typed.key
      if typed.control { object["control"] = true }
    case .console(let ref, let history, let size):
      (object["project"], object["terminal"]) = (ref.project, ref.id)
      object["history"] = history
      object["columns"] = size?.columns
      object["lines"] = size?.lines
    }
    return object
  }
}

/// The terminals of a folder and what can be started there.
public struct ShellList: Decodable, Equatable, Sendable {
  public struct Shell: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let title: String
    public let program: String?
    /// Which tab and pane of the computer show it; nil for one beside a conversation.
    public let tab: Int?
    public let pane: Int?
  }

  public struct Job: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let command: String
    /// `running`, `stopping`, `stopped` or `exited`; nil before it ever ran.
    public let state: String?
    public let code: Int?

    /// How the last run stands, in words.
    public var status: String? {
      switch state {
      case "running": String(localized: "Running")
      case "stopping": String(localized: "Stopping")
      case "stopped": String(localized: "Stopped")
      case "exited": code.map { $0 == 0 ? String(localized: "Succeeded") : String(localized: "Failed with status \($0)") } ?? String(localized: "Ended")
      default: nil
      }
    }
  }

  /// Whether the computer lets this phone type and open terminals.
  public let granted: Bool
  public let trusted: Bool
  public let terminals: [Shell]
  public let tasks: [Job]
  public let ssh: [String]
}

extension ShellList {
  /// The list of a computer that can only be looked at.
  public init(looking terminals: [TerminalList.Terminal]) {
    self.granted = false
    self.trusted = false
    self.terminals = terminals.map { Shell(id: $0.id, title: $0.title, program: $0.program, tab: nil, pane: nil) }
    self.tasks = []
    self.ssh = []
  }
}

/// The answer to opening a terminal.
public struct OpenedShell: Decodable, Sendable {
  public let terminal: String
}

/// One run of characters of one style.
public struct ConsoleSpan: Decodable, Hashable, Sendable {
  public let text: String
  /// `0xRRGGBB`; nil is the terminal's own color.
  public let foreground: Int?
  public let background: Int?
  private let style: Int

  public var bold: Bool { style & 1 != 0 }
  public var italic: Bool { style & 2 != 0 }
  public var underline: Bool { style & 4 != 0 }
  public var strikeout: Bool { style & 8 != 0 }

  public init(from decoder: Decoder) throws {
    var values = try decoder.unkeyedContainer()
    text = try values.decode(String.self)
    foreground = try values.decodeIfPresent(Int.self)
    background = try values.decodeIfPresent(Int.self)
    style = try values.decode(Int.self)
  }
}

/// A command the shell ran.
public struct ConsoleCommand: Decodable, Hashable, Sendable, Identifiable {
  public let number: Int
  public let command: String
  /// The status it exited with; nil while it runs.
  public let status: Int?
  public var id: Int { number }
}

/// What a terminal shows: the newest rows of its history and its screen.
public struct ConsoleScreen: Decodable, Equatable, Sendable {
  public var rows: [[ConsoleSpan]]
  /// Row in `rows` and column of the cursor; nil while the program hides it.
  public var caret: [Int]?
  public var columns: Int
  public var lines: Int
  /// How many older rows the computer holds that were not asked for.
  public var earlier: Int
  public var title: String
  public var ended: Bool
  public var status: Int?
  public var commands: [ConsoleCommand]
  /// Whether this phone may type.
  public var input: Bool
}

/// Rows that moved: drop from the start, keep the next ones, then add.
public struct RowEdit: Decodable, Equatable, Sendable {
  let drop: Int
  let keep: Int
  let add: [[ConsoleSpan]]
}

/// The difference between two states of a terminal. A field that is absent did not change.
public struct ConsoleChange: Decodable, Equatable, Sendable {
  public let from: String
  public let cursor: String
  let rows: RowEdit?
  /// Set to nil when it went away, and absent when it is the same.
  let caret: [Int]??
  let status: Int??
  let columns: Int?
  let lines: Int?
  let earlier: Int?
  let title: String?
  let ended: Bool?
  let commands: [ConsoleCommand]?
  let input: Bool?

  private enum CodingKeys: String, CodingKey {
    case from, cursor, rows, caret, status, columns, lines, earlier, title, ended, commands, input
  }

  public init(from decoder: Decoder) throws {
    let values = try decoder.container(keyedBy: CodingKeys.self)
    from = try values.decode(String.self, forKey: .from)
    cursor = try values.decode(String.self, forKey: .cursor)
    rows = try values.decodeIfPresent(RowEdit.self, forKey: .rows)
    // `decodeIfPresent` would read a null as a field that did not change.
    caret = values.contains(.caret) ? .some(try values.decode([Int]?.self, forKey: .caret)) : nil
    status = values.contains(.status) ? .some(try values.decode(Int?.self, forKey: .status)) : nil
    columns = try values.decodeIfPresent(Int.self, forKey: .columns)
    lines = try values.decodeIfPresent(Int.self, forKey: .lines)
    earlier = try values.decodeIfPresent(Int.self, forKey: .earlier)
    title = try values.decodeIfPresent(String.self, forKey: .title)
    ended = try values.decodeIfPresent(Bool.self, forKey: .ended)
    commands = try values.decodeIfPresent([ConsoleCommand].self, forKey: .commands)
    input = try values.decodeIfPresent(Bool.self, forKey: .input)
  }
}

/// One line of a followed terminal.
public enum ConsoleLine: Sendable, Equatable {
  case snapshot(ConsoleScreen, revision: String)
  case unchanged
  case change(ConsoleChange)
  case ping
}

private struct PushedConsole: Decodable {
  let change: ConsoleChange?
  let ping: Bool?
}

/// Reads one line of a followed terminal.
public func decodeConsoleLine(_ line: Data) throws -> ConsoleLine {
  if let pushed = try? JSONDecoder().decode(PushedConsole.self, from: line) {
    if let change = pushed.change { return .change(change) }
    if pushed.ping == true { return .ping }
  }
  switch try decodeAnswer(line, as: ConsoleScreen.self) {
  case .value(let screen, let revision): return .snapshot(screen, revision: revision)
  case .unchanged: return .unchanged
  }
}

/// A terminal the computer sends as it changes, over a connection of its own. The next line is only read once the last was
/// taken, so a slow phone gets fewer and larger changes instead of a queue.
public protocol ConsoleStream: Sendable {
  func nextConsole() async throws -> ConsoleLine
  func close() async
}

/// What the phone holds of one terminal on screen, with the cursor it resumes from after being away.
@MainActor @Observable
public final class ConsoleFeed {
  public private(set) var screen: ConsoleScreen?
  public private(set) var cursor: String?
  /// Why it is not current; nil while the computer answers.
  public private(set) var problem: String?

  public init() {}

  /// Takes a line. A change that does not continue from the cursor is a gap: the cursor is dropped, so that the next
  /// subscription brings everything.
  public func take(_ line: ConsoleLine) throws {
    switch line {
    case .snapshot(let screen, let revision):
      (self.screen, cursor) = (screen, revision)
    case .change(let change):
      guard change.from == cursor, var next = screen else { return try gap() }
      if let edit = change.rows {
        guard edit.drop >= 0, edit.keep >= 0, edit.drop + edit.keep <= next.rows.count else { return try gap() }
        next.rows = Array(next.rows[edit.drop..<edit.drop + edit.keep]) + edit.add
      }
      if let caret = change.caret { next.caret = caret }
      if let status = change.status { next.status = status }
      next.columns = change.columns ?? next.columns
      next.lines = change.lines ?? next.lines
      next.earlier = change.earlier ?? next.earlier
      next.title = change.title ?? next.title
      next.ended = change.ended ?? next.ended
      next.commands = change.commands ?? next.commands
      next.input = change.input ?? next.input
      (screen, cursor) = (next, change.cursor)
    case .unchanged, .ping:
      break
    }
  }

  private func gap() throws {
    cursor = nil
    throw RemoteError.garbled
  }

  /// Follows the terminal until the task is cancelled, which the screen does when it is left or the app goes to the back.
  /// Coming back subscribes again to the same terminal; nothing is started.
  public func follow(_ request: TerminalRequest, over connection: any RemoteCalling, retry: Duration = .seconds(2)) async {
    // Another size or history is another view, whose revision the old cursor says nothing about.
    cursor = nil
    while !Task.isCancelled {
      do {
        let stream = try await connection.console(request, known: cursor)
        defer { Task { await stream.close() } }
        while !Task.isCancelled {
          let line = try await stream.nextConsole()
          guard !Task.isCancelled else { return }
          try take(line)
          problem = nil
        }
      } catch RemoteError.unsupported {
        problem = RemoteError.unsupported.localizedDescription
        return
      } catch {
        if Task.isCancelled { return }
        problem = error.localizedDescription
      }
      try? await Task.sleep(for: retry)
    }
  }
}

/// Sends what is typed, one request after the other. After one fails the rest are dropped rather than sent late: running
/// half a command is worse than typing it again.
@MainActor @Observable
public final class ConsoleKeyboard {
  public private(set) var failure: String?
  private var pending: [TerminalRequest] = []
  private var sending: Task<Void, Never>?

  public init() {}

  /// Queues a request behind those already on the way.
  public func send(_ request: TerminalRequest, over connection: any RemoteCalling) {
    pending.append(request)
    guard sending == nil else { return }
    failure = nil
    sending = Task {
      while !pending.isEmpty {
        do {
          _ = try await connection.call(.terminal(pending.removeFirst()), as: Nothing.self, known: nil)
        } catch {
          failure = error.localizedDescription
          pending.removeAll()
        }
      }
      sending = nil
    }
  }

  /// Waits for what is queued.
  public func drain() async {
    await sending?.value
  }
}
