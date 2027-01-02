// How a transcript is laid out, as the computer lays it out (`ws_ui`, `chat_rows.rs` and `tool_steps.rs`): each turn is the
// message, a line over the work, the work itself and the answer. Tools used one after the other share one line.

import Foundation

/// One line of the transcript as it is shown.
public enum TranscriptRow: Identifiable, Equatable, Sendable {
  /// The message of the user that began a turn.
  case asked(Item)
  /// The line over the work of a turn, which unfolds it when `folds`.
  case work(Work)
  /// Tools, and the thoughts between them, on one line.
  case steps(Steps)
  /// Something the assistant wrote on the way.
  case said(Item)
  /// The text that is arriving.
  case writing(String)
  /// The assistant is at work with nothing to show for it yet.
  case thinking
  /// The answer of a finished turn, what went wrong and what can be done with it.
  case answer(Answer)

  /// What a row is, which keeps its view while the turn grows.
  public enum ID: Hashable, Sendable {
    case asked(Int), work(Int), steps(Int), said(Int), writing, thinking, answer(Int)
  }

  /// The line over the work of one turn.
  public struct Work: Equatable, Sendable {
    /// The position of the turn's first entry, which names it.
    public let turn: Int
    /// When the message was sent.
    public let askedAt: UInt64?
    /// How long the assistant worked; nil while it works and for a turn that was stopped.
    public let milliseconds: UInt64?
    public let working: Bool
    public let folds: Bool
    public let open: Bool
  }

  /// A group of tool calls with the thoughts between them.
  public struct Steps: Equatable, Sendable {
    public let items: [Item]
    /// The group the running turn is at, which lists its calls as they come.
    public let live: Bool
    /// The position of the call that runs now.
    public let running: Int?
  }

  /// What a finished turn ended with.
  public struct Answer: Equatable, Sendable {
    public let turn: Int
    /// The last reply, which stays when the work is folded.
    public let reply: Item?
    public let notices: [Item]
    /// Every reply of the turn, which is what copying takes.
    public let text: String
  }

  public var id: ID {
    switch self {
    case .asked(let item): .asked(item.position)
    case .work(let work): .work(work.turn)
    case .steps(let steps): .steps(steps.items.first?.position ?? 0)
    case .said(let item): .said(item.position)
    case .writing: .writing
    case .thinking: .thinking
    case .answer(let answer): .answer(answer.turn)
    }
  }
}

/// Lays out `items`, which are in order. `working` says that a turn runs, which is the last one, and `writing` is the reply that is
/// arriving. `toggled` holds the turns the user unfolded.
public func transcriptRows(_ items: [Item], working: Bool, writing: String, toggled: Set<Int>) -> [TranscriptRow] {
  var rows: [TranscriptRow] = []
  var start = 0
  while start < items.count {
    // A turn runs up to the next message of the user.
    var end = start + 1
    while end < items.count && items[end].kind != .user { end += 1 }
    turnRows(Array(items[start..<end]), working: working && end == items.count, writing: writing, toggled: toggled, into: &rows)
    start = end
  }
  // A turn that has only just begun has nothing of its own yet.
  if items.isEmpty && working {
    rows.append(writing.isEmpty ? .thinking : .writing(writing))
  }
  return rows
}

/// Adds the rows of one turn.
private func turnRows(_ items: [Item], working: Bool, writing: String, toggled: Set<Int>, into rows: inout [TranscriptRow]) {
  guard let first = items.first else { return }
  let turn = first.position
  let asked = first.kind == .user ? first : nil
  if let asked { rows.append(.asked(asked)) }
  // Once the turn is over, its last reply is the answer and stays; everything before it folds under the work line.
  let answer = working ? nil : items.last { $0.kind == .reply }
  let running = working ? items.last { $0.kind == .tool && $0.output == nil }?.position : nil
  var work: [TranscriptRow] = []
  var group: [Item] = []
  var notices: [Item] = []
  var took: UInt64?

  // Thoughts with no tool among them say nothing.
  func closeGroup(atEnd: Bool) {
    if group.contains(where: { $0.kind == .tool }) {
      let live = atEnd && working && writing.isEmpty && group.filter { $0.kind == .tool }.count > 1
      work.append(.steps(.init(items: group, live: live, running: running.flatMap { at in group.contains { $0.position == at } ? at : nil })))
    }
    group = []
  }

  for item in items {
    switch item.kind {
    case .tool, .thought:
      group.append(item)
    case .worked:
      took = item.milliseconds
    case .reply, .notice, .user:
      // Anything that is said ends a group.
      closeGroup(atEnd: false)
      if item.kind == .reply && item.position != answer?.position { work.append(.said(item)) }
      if item.kind == .notice { notices.append(item) }
    }
  }
  closeGroup(atEnd: true)
  if working && !writing.isEmpty { work.append(.writing(writing)) }
  if working && writing.isEmpty && running == nil { work.append(.thinking) }

  let open = working || toggled.contains(turn)
  if working || took != nil || !work.isEmpty {
    rows.append(.work(.init(turn: turn, askedAt: asked?.at, milliseconds: took, working: working, folds: !working && !work.isEmpty, open: open)))
  }
  if open { rows.append(contentsOf: work) }
  if answer != nil || !notices.isEmpty {
    let text = items.filter { $0.kind == .reply }.compactMap(\.text).joined(separator: "\n\n").trimmingCharacters(in: .whitespacesAndNewlines)
    rows.append(.answer(.init(turn: turn, reply: answer, notices: notices, text: text)))
  }
}

/// The kind of work a tool does. Each has its own mark and wording.
public enum ToolKind: Equatable, Sendable {
  case command, read, search, edit, web, agent, other

  public init(_ name: String) {
    switch name {
    case "Bash": self = .command
    case "Read", "NotebookRead", "LS": self = .read
    case "Grep", "Glob", "ToolSearch": self = .search
    case "Write", "Edit", "MultiEdit", "NotebookEdit": self = .edit
    case "WebFetch", "WebSearch": self = .web
    case "Task", "Agent": self = .agent
    default: self = .other
    }
  }

  /// The system symbol that stands for this kind.
  public var symbol: String {
    switch self {
    case .command: "terminal"
    case .read: "doc.text"
    case .search: "magnifyingglass"
    case .edit: "pencil"
    case .web: "globe"
    case .agent: "person.2"
    case .other: "wrench.and.screwdriver"
    }
  }

  /// How `count` calls of this kind are summed up. For files, `count` is the number of different ones.
  fileprivate func counted(_ count: Int) -> String {
    switch self {
    case .command: count == 1 ? String(localized: "ran \(count) command") : String(localized: "ran \(count) commands")
    case .read: count == 1 ? String(localized: "read \(count) file") : String(localized: "read \(count) files")
    case .search: count == 1 ? String(localized: "ran \(count) search") : String(localized: "ran \(count) searches")
    case .edit: count == 1 ? String(localized: "edited \(count) file") : String(localized: "edited \(count) files")
    case .web: count == 1 ? String(localized: "made \(count) web request") : String(localized: "made \(count) web requests")
    case .agent: count == 1 ? String(localized: "ran \(count) agent") : String(localized: "ran \(count) agents")
    case .other: count == 1 ? String(localized: "used \(count) tool") : String(localized: "used \(count) tools")
    }
  }
}

/// The words for tool calls.
public enum ToolWords {
  /// What one call does or did, without naming what it works on.
  public static func phrase(_ name: String, running: Bool) -> String {
    switch ToolKind(name) {
    case .command: running ? String(localized: "Running a command") : String(localized: "Ran a command")
    case .read: running ? String(localized: "Reading a file") : String(localized: "Read a file")
    case .search: running ? String(localized: "Running a search") : String(localized: "Ran a search")
    case .edit where name == "Write": running ? String(localized: "Writing a file") : String(localized: "Wrote a file")
    case .edit: running ? String(localized: "Editing a file") : String(localized: "Edited a file")
    case .web where name == "WebSearch": running ? String(localized: "Searching the web") : String(localized: "Searched the web")
    case .web: running ? String(localized: "Fetching a page") : String(localized: "Fetched a page")
    case .agent: running ? String(localized: "Running an agent") : String(localized: "Ran an agent")
    // A tool of a connected server is named `mcp__server__tool`, of which only the last two parts mean something.
    case .other:
      running ? String(localized: "Using \(shortName(name))") : String(localized: "Used \(shortName(name))")
    }
  }

  /// What one call works on, on one line.
  public static func target(_ name: String, _ summary: String) -> String {
    // A tool nothing is known about may come with its whole input as JSON, which says nothing in a line.
    if ToolKind(name) == .other && summary.hasPrefix("{") { return "" }
    return summary.split(whereSeparator: \.isWhitespace).joined(separator: " ")
  }

  /// The mark and the words for calls used one after the other. The kinds keep the order in which they first appeared.
  public static func group(_ calls: [Item]) -> (symbol: String, words: String) {
    var kinds: [ToolKind] = []
    for call in calls {
      let kind = ToolKind(call.name ?? "")
      if !kinds.contains(kind) { kinds.append(kind) }
    }
    let parts = kinds.map { kind in
      let same = calls.filter { ToolKind($0.name ?? "") == kind }
      // Reading or editing one file twice is still one file.
      let count = kind == .read || kind == .edit ? Set(same.map { $0.summary ?? "" }).count : same.count
      return kind.counted(count)
    }
    let words = parts.joined(separator: ", ")
    return (kinds.count == 1 ? kinds[0].symbol : "square.stack.3d.up", words.prefix(1).uppercased() + words.dropFirst())
  }

  private static func shortName(_ name: String) -> String {
    name.hasPrefix("mcp__") ? name.dropFirst(5).replacingOccurrences(of: "__", with: ": ") : name
  }
}

/// A model's reported name as a person reads it, such as "Opus 5.1" for "claude-opus-5-1-20260101".
public func modelName(_ reported: String) -> String {
  guard reported.hasPrefix("claude-") else { return reported }
  // A part of eight or more digits is a date.
  let parts: [Substring] = reported.dropFirst(7).split(separator: "-").filter { $0.count < 8 }
  let words = parts.filter { !$0.allSatisfy(\.isNumber) }.map { $0.prefix(1).uppercased() + $0.dropFirst() }
  let numbers = parts.filter { $0.allSatisfy(\.isNumber) }
  return "\(words.joined(separator: " ")) \(numbers.joined(separator: "."))".trimmingCharacters(in: .whitespaces)
}
