import Foundation

/// A main area of the app, as the desktop's rail has them.
public enum Destination: String, Codable, CaseIterable, Sendable {
  case activity, code, git, terminal, preview, browser, notes, devices, automations

  /// What the computer has to be able to do for the area to be offered.
  public var needs: [Capability] {
    switch self {
    case .activity: []
    case .code: [.folder, .file]
    case .git: [.git, .file]
    case .terminal: [.terminals, .screen]
    case .preview: [.previews, .tunnel]
    case .browser: [.browserTabs, .browser, .browserFrame, .browserInput]
    case .notes: [.notes, .note]
    case .devices: [.devices, .device, .frame, .touch]
    case .automations: [.automations, .saveAutomation, .switchAutomation, .runAutomation]
    }
  }

  /// The extension that has to run on the computer for the area to be there.
  public var extensionID: String? {
    switch self {
    case .notes: "notes"
    case .devices: "simulator"
    case .automations: "automations"
    default: nil
    }
  }
}

/// What is selected in one project.
public struct Selections: Codable, Equatable, Sendable {
  /// The folder the Code area lists, relative to the project; empty for the project itself.
  public var folder = ""
  /// The file open in the Code area. It may be one of a conversation's folder.
  public var file: FileRef?
  /// The changed file open in the Git area.
  public var change: FileRef?
  public var terminal: TerminalRef?
  /// The note open in the Notes area.
  public var note: NoteRef?
  /// The files open as tabs, in the order they were opened. Optional so that what an earlier version kept is still read.
  public var tabs: [FileRef]?

  /// Adds a file to the tabs.
  public mutating func opened(_ file: FileRef) {
    if tabs?.contains(file) != true { tabs = (tabs ?? []) + [file] }
  }

  /// Closes a tab and returns the one to show instead.
  public mutating func close(_ file: FileRef) -> FileRef? {
    guard let at = tabs?.firstIndex(of: file) else { return nil }
    tabs?.remove(at: at)
    let rest = tabs ?? []
    return rest.isEmpty ? nil : rest[min(at, rest.count - 1)]
  }
}

/// Where the user is, so that moving between the areas and projects, and starting the app again, leads back there. It belongs to
/// one pairing.
public struct Navigation: Codable, Equatable, Sendable {
  public var destination = Destination.activity
  /// The id of the profile picked on this phone; nil until one is.
  public var profile: String?
  /// The path of the project the Code, Git and Terminal areas show; nil until one is picked.
  public var project: String?
  /// The conversation that is open.
  public var thread: String?
  /// The port of the shared server that is shown.
  public var preview: Int?
  /// The shared browser tab of the computer that is shown.
  public var browserTab: String?
  /// The simulator or emulator that is shown.
  public var device: String?
  /// The automation that is shown.
  public var automation: String?
  private var projects: [String: Selections] = [:]
  /// Messages written and not sent, by conversation.
  private var drafts: [String: String] = [:]
  /// The line at the top of each file that was scrolled.
  private var lines: [String: Int] = [:]
  /// Notes written and not saved on the computer. Optional so that what an earlier version kept is still read.
  private var noteDrafts: [String: NoteDraft]?

  /// Optional so that what an earlier version kept is still read.
  private var newDrafts: [String: String]?

  public init() {}

  /// The selections of the current project.
  public var selections: Selections {
    get { projects[project ?? ""] ?? Selections() }
    set { projects[project ?? ""] = newValue }
  }

  /// The first message being written for a new conversation in a project, so that switching projects keeps each one's own.
  public func newDraft(in project: String) -> String {
    newDrafts?[project] ?? ""
  }

  public mutating func setNewDraft(_ text: String, in project: String) {
    var drafts = newDrafts ?? [:]
    drafts[project] = text.isEmpty ? nil : text
    newDrafts = drafts
  }

  public func draft(of thread: String) -> String {
    drafts[thread] ?? ""
  }

  public mutating func setDraft(_ text: String, of thread: String) {
    drafts[thread] = text.isEmpty ? nil : text
  }

  public func noteDraft(of note: NoteRef) -> NoteDraft? {
    noteDrafts?[key(of: note)]
  }

  public mutating func setNoteDraft(_ draft: NoteDraft?, of note: NoteRef) {
    var drafts = noteDrafts ?? [:]
    drafts[key(of: note)] = draft
    noteDrafts = drafts
  }

  private func key(of note: NoteRef) -> String {
    "\(note.project)\u{0}\(note.id)"
  }

  public func line(of file: FileRef) -> Int? {
    lines[key(of: file)]
  }

  public mutating func setLine(_ line: Int?, of file: FileRef) {
    lines[key(of: file)] = line
  }

  private func key(of file: FileRef) -> String {
    "\(file.place.key)\u{0}\(file.place.value)\u{0}\(file.path)"
  }

  /// Keeps a project selected that the computer lists: the selected one while it is there, else the first.
  public mutating func settle(on listed: [Project]) {
    if !listed.contains(where: { $0.path == project }) {
      project = listed.first?.path ?? project
    }
  }

  /// Moves to another profile. What was open belongs to the one left, so it is given up.
  public mutating func pick(profile id: String) {
    profile = id
    (project, thread) = (nil, nil)
  }

  /// Leaves an area the computer cannot serve.
  public mutating func hide(unless supports: (Capability) -> Bool) {
    if !destination.needs.allSatisfy(supports) { destination = .activity }
  }

  /// Shows a changed file of a conversation in the Code area, under the conversation's project when the computer lists it.
  public mutating func show(_ path: String, of thread: ThreadSummary, among listed: [Project]) {
    // The list names a conversation's project only; two of the same name keep the current one if it is one of them.
    let named = listed.filter { $0.name == thread.project }
    if !named.contains(where: { $0.path == project }), let found = named.first {
      project = found.path
    }
    selections.file = FileRef(place: .thread(thread.id), path: path)
    destination = .code
  }

  /// Goes where a link leads. A link only chooses what is shown: nothing in it can send or answer.
  public mutating func open(_ link: DeepLink) {
    switch link {
    case .activity:
      destination = .activity
    case .thread(let id):
      (destination, thread) = (.activity, id)
    case .code(let path, let file):
      (destination, project) = (.code, path)
      if let file { selections.file = FileRef(place: .project(path), path: file) }
    case .git(let path):
      (destination, project) = (.git, path)
    case .terminal(let path, let id):
      (destination, project) = (.terminal, path)
      if let id { selections.terminal = TerminalRef(project: path, id: id) }
    }
  }
}

/// A `<scheme>://open/…` link to a place in the app.
public enum DeepLink: Equatable, Sendable {
  case activity
  case thread(String)
  case code(project: String, file: String?)
  case git(project: String)
  case terminal(project: String, id: String?)

  public init?(_ url: URL) {
    guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false), parts.host == "open" else { return nil }
    let value = { (name: String) in parts.queryItems?.first { $0.name == name }?.value.flatMap { $0.isEmpty ? nil : $0 } }
    switch (parts.path, value("id"), value("project")) {
    case ("/activity", _, _): self = .activity
    case ("/thread", let id?, _): self = .thread(id)
    case ("/code", _, let project?): self = .code(project: project, file: value("file"))
    case ("/git", _, let project?): self = .git(project: project)
    case ("/terminal", let id, let project?): self = .terminal(project: project, id: id)
    default: return nil
    }
  }

  /// The project the link names, which has to be one the computer lists.
  public var project: String? {
    switch self {
    case .activity, .thread: nil
    case .code(let project, _), .git(let project), .terminal(let project, _): project
    }
  }
}
