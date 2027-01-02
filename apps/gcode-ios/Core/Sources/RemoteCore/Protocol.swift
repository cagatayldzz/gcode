import Foundation

/// What the computer can be asked to do, named as in the request. A name this app does not know is ignored.
public enum Capability: String, CaseIterable, Sendable {
  case overview, thread, watch, send, start, input, answer, reply, stop, folder, file, git, terminals, screen, usage, settings
  case changeSetting = "change_setting"
  case backupStatus = "backup_status"
  case backUpNow = "back_up_now"
  case trustProject = "trust_project"
  case findFiles = "find_files"
  case projectTests = "project_tests"
  case runTest = "run_test"
  case packages
  case runningCommands = "running_commands"
  case stopCommand = "stop_command"
  case notices
  case dismissNotice = "dismiss_notice"
  case snippets
  case feedback
  case debug
  case trustList = "trust_list"
  case distrust
  case environment
  case secrets
  case profiles
  case skills
  case storage
  case backup
  case workspaceExport = "workspace_export"
  case workspaceImport = "workspace_import"
  case hostingAccounts = "hosting_accounts"
  case agentAccounts = "agent_accounts"
  case computerTerminal = "computer_terminal"
  case deviceSetup = "device_setup"
  case design
  case spotify
  case devices, device, frame, touch
  /// The browser tabs the computer's user shares, their pictures and touches on them.
  case browser
  case browserTabs = "browser_tabs"
  case browserFrame = "browser_frame"
  case browserInput = "browser_input"
  /// What a new conversation in a project can be started with.
  case startOptions = "start_options"
  /// Older lines of the list, older entries of a transcript and the whole output of a tool step.
  case threads, entries
  case toolOutput = "tool_output"
  case extensions, toggle, notes, note, createnote, editnote, pinnote, deletenote
  case pulls, pull, runs
  case pullDraft = "pull_draft"
  case openPull = "open_pull"
  case pullDiff = "pull_diff"
  case pullReview = "pull_review"
  case mergePull = "merge_pull"
  case runJobs = "run_jobs"
  case jobLog = "job_log"
  case rerunRun = "rerun_run"
  /// The scheduled tasks, which the computer keeps and runs.
  case automations
  case saveAutomation = "save_automation"
  case switchAutomation = "switch_automation"
  case runAutomation = "run_automation"
  case deleteAutomation = "delete_automation"

  /// The development servers the computer shares, the pipe to one, and a message with a picture.
  case previews, tunnel, attach, attachment

  /// The language server of the computer, and the edits it previews.
  case language
  case applyEdit = "apply_edit"

  /// Opening a file to edit it, saving it and the versions saves replaced.
  case buffer, save, history, version

  /// The project list with what can be added to it, and the actions of a project.
  case projects, favorite, actions
  case openProject = "open_project"
  case cloneProject = "clone_project"
  case createProject = "create_project"
  case importProject = "import_project"
  case cancelTask = "cancel_task"
  case runAction = "run_action"
  case stopAction = "stop_action"

  /// The terminals with their tabs and tasks, opening, closing and typing into them, and following one.
  case shells, console
  case openShell = "open_shell"
  case closeShell = "close_shell"
  case shellInput = "shell_input"

  /// Searching and replacing across a project, and changing the entries of its folders.
  case search, replace
  case replacePreview = "replace_preview"
  case planChange = "plan_change"
  case changeFile = "change_file"

  /// Attaching files to a message: sending them in pieces and the message that names them.
  case uploadBegin = "upload_begin"
  case uploadChunk = "upload_chunk"
  case uploadCancel = "upload_cancel"
  case submit

  /// Not requests: the computer answers requests of one connection as each is done and understands `cancel`.
  case multiplex
  /// Not a request: the computer does a request with an operation id once, however often it is sent.
  case operations
  /// Not a method: `repository` also takes maintenance and recovery.
  case maintenance
  /// Not a method: `repository` also changes history and deletes and renames branches.
  case historyEdit = "history_edit"

  /// Organizing conversations, their queue and their branches.
  case organize, lineage, regenerate, branch
  case findThreads = "find_threads"
  case editQueued = "edit_queued"
  case cancelQueued = "cancel_queued"

  /// The history and branches of a repository, and finishing what stopped on conflicts.
  case repository

  /// The repositories and issues of the listed projects.
  case repositories, issues, issue
  case createIssue = "create_issue"
  case editIssue = "edit_issue"
  case commentIssue = "comment_issue"
  case setIssueState = "set_issue_state"

  /// Parallel conversations, worktrees and merging what was reviewed.
  case tasks, worktrees
  case taskReview = "task_review"
  case taskMerge = "task_merge"
  /// Approving, restoring and discarding one conversation's work.
  case work
  /// Moving a conversation between the chat and a terminal.
  case continuation

  /// Telling this phone about events through the computer's push sender.
  case pushRegister = "push_register"
  case pushRevoke = "push_revoke"
  case pushEvent = "push_event"

  /// The tool servers of a project, and changing them where the computer allows it.
  case toolServers = "tool_servers"
  case changeToolServer = "change_tool_server"

  /// Staging, committing and publishing.
  case gitStatus = "git_status"
  case gitDiff = "git_diff"
  case gitStage = "git_stage"
  case gitRun = "git_run"
  case composer, choose
  case gitTask = "git_task"

  /// What a computer of protocol 1 does without listing it.
  public static let version1: Set<Capability> = [.overview, .thread, .send, .start, .answer, .reply, .stop]
}

/// What the computer says of itself in the answer to `hello`.
public struct HostInfo: Equatable, Sendable {
  /// The protocol version this app sends.
  public static let version = 1
  /// The versions of computers this app can talk to.
  public static let supported = 1...1

  public let name: String
  public let version: Int
  public let capabilities: Set<Capability>
  /// The name under which the computer remembers operations; it changes when the computer forgets them.
  var ledger: String? = nil
}

/// The version alone, read before the rest, which another version may shape differently.
private struct Versioned: Decodable, Sendable {
  let version: Int?
}

/// The other fields of the answer to `hello`.
private struct Hello: Decodable, Sendable {
  let name: String?
  let capabilities: [String]?
  let ledger: String?
}

/// Reads the answer to `hello` and refuses a computer this app cannot talk to.
public func decodeHello(_ line: Data) throws -> HostInfo {
  guard case .value(let versioned, _) = try decodeAnswer(line, as: Versioned.self) else { throw RemoteError.garbled }
  let version = versioned.version ?? 1
  guard HostInfo.supported.contains(version) else {
    let older = version < HostInfo.supported.lowerBound
    throw RemoteError.incompatible(
      older
        ? String(localized: "Update the app on your computer: the two versions do not work together.")
        : String(localized: "Update the app on your phone: the two versions do not work together."))
  }
  guard case .value(let hello, _) = try decodeAnswer(line, as: Hello.self) else { throw RemoteError.garbled }
  // A missing list is an earlier computer; an empty one is taken at its word.
  let capabilities = hello.capabilities.map { Set($0.compactMap(Capability.init)) } ?? Capability.version1
  return HostInfo(name: hello.name ?? "", version: version, capabilities: capabilities, ledger: hello.ledger)
}

/// One request. Every line sent is one of these as a JSON object.
public enum Request: Sendable {
  case hello(token: String)
  case overview
  case thread(String)
  /// A conversation followed by its changes, on a connection that carries nothing else afterwards.
  case watch(String)
  case send(thread: String, text: String)
  /// A new conversation; without a choice the computer's settings are used.
  case start(project: String, text: String, choice: StartChoice? = nil)
  /// What a new conversation in the project can be started with.
  case startOptions(project: String)
  /// What the message box of a conversation offers.
  case composer(thread: String)
  /// The model, reasoning level and permission mode the next message goes with; nil is the assistant's default.
  case choose(thread: String, model: String?, effort: String?, mode: String?)
  /// The whole input of a waiting request.
  case input(thread: String, request: String)
  /// Agreeing names the revision of the request that was reviewed.
  case answer(thread: String, request: String, decision: Decision, revision: String?)
  /// The answers to questions, each as the question and the answer.
  case reply(thread: String, request: String, answers: [(question: String, answer: String)])
  case stop(thread: String)
  /// The entries of a folder; `path` is relative to the place, empty for the place itself.
  case folder(Place, path: String)
  case file(Place, path: String)
  case git(Place)
  /// The terminals of a project; an empty one means those of the home folder.
  case terminals(project: String)
  case screen(project: String, terminal: String)
  case previews
  /// Turns the connection into a pipe to the shared server on this port.
  case tunnel(port: Int)
  /// A message with a JPEG or PNG picture.
  case attach(thread: String, text: String, image: Data)
  /// A picture attached to a message, by the path the message names it with.
  case attachment(thread: String, path: String)
  /// What a profile's accounts have used over the last `days`; nil is the profile the computer used last.
  case usage(profile: String?, days: Int)
  /// The settings of the computer in force for a profile.
  case settings(profile: String?)
  /// How the computer's backups stand, and making one there now.
  case backupStatus
  case backUpNow
  /// Trusts a project on the computer, which only a trusted phone may.
  case trustProject(project: String, fullAccess: Bool)
  /// The files of a place whose path matches the words.
  case findFiles(Place, query: String)
  /// The tests a project's files declare.
  case projectTests(project: String)
  case runTest(project: String, file: String, name: String, line: Int)
  /// Changes one setting, which the computer allows only once its user switched that on.
  case changeSetting(profile: String?, setting: String, value: SettingValue)
  /// The computer's extensions, with the ones the project recommends marked.
  case extensions(project: String?)
  case toggle(extension: String, enabled: Bool)
  case notes(project: String, query: String)
  case note(NoteRef)
  /// A new note under an id the phone chose, so that sending it again makes no second one.
  case createNote(NoteRef, title: String, text: String)
  /// New words for a note that still has this revision.
  case editNote(NoteRef, revision: String, title: String, text: String)
  case pinNote(NoteRef, pinned: Bool)
  case deleteNote(NoteRef, revision: String)

  /// A file to show or edit; `page` picks a part of a large or binary one.
  case buffer(Place, path: String, page: Int)
  /// New contents, refused as a conflict when the file is no longer what was seen.
  case save(Place, path: String, edit: SaveEdit)
  case history(Place, path: String)
  case version(Place, path: String, saved: Int)

  /// The simulators and emulators of the computer.
  case devices
  case device(String, DeviceAction)
  /// The screen of a connected device, its longer side at most `max` pixels.
  case frame(device: String, max: Int, quality: Int)
  /// A finger on a device's screen, placed on the picture of `width` by `height` pixels.
  case touch(device: String, stroke: TouchStroke, place: TouchPlace, width: Int, height: Int)

  case automations
  /// Changes the automation of this id, or makes a new one without it.
  case saveAutomation(id: String?, draft: AutomationDraft)
  case switchAutomation(id: String, enabled: Bool)
  /// Starts one run now, on the computer.
  case runAutomation(id: String)
  /// Removes an automation; the conversations of its runs stay.
  case deleteAutomation(id: String)

  /// Asks the language server about a file as it was read, named by its version.
  case language(Place, path: String, version: String, LanguageAction)
  /// Writes a previewed rename or fix.
  case applyEdit(plan: String)

  /// Searching, replacing and changing the entries of a place.
  case find(FindRequest)

  /// Something about the files attached to a message.
  case upload(UploadRequest)

  /// Organizing conversations and changing what waits in them.
  case organizing(ThreadRequest)

  /// What the first look leaves on the computer, a page at a time.
  case paged(PagingRequest)

  /// Something about the terminals of a project.
  case terminal(TerminalRequest)

  /// Something about the project list or a project's actions.
  case managed(ProjectRequest)

  /// Something about the hosting service of a project's repository.
  case hosted(HostingRequest)

  /// Registering for push notifications and following one.
  case push(PushRequest)

  /// Something about the history and branches of a project's repository.
  case repository(RepositoryRequest)
  /// One of the computer's small tools.
  case tool(ToolRequest)

  /// Something about the repositories and issues of the listed projects.
  case tracker(IssueRequest)

  /// Something about the conversations as parallel work.
  case tasks(TaskRequest)

  /// Reviewing one conversation's work and approving, restoring or discarding it.
  case work(WorkRequest)

  /// Looking at or changing whether a conversation goes on in the chat or in a terminal.
  case continuation(ContinuationRequest)

  /// Looking at or changing the tool servers of a project.
  case toolServers(ToolServerRequest)

  /// Staging, committing and publishing in a repository.
  case changes(ChangesRequest)

  /// Something about the browser tabs the computer's user shares.
  case browser(BrowserRequest)

  /// What the computer has to be able to do for this request; nil for the greeting, which every computer takes.
  public var capability: Capability? {
    switch self {
    case .hello: nil
    case .find(let request): request.capability
    case .upload(let request): request.capability
    case .paged(let request): request.capability
    case .organizing(let request): request.capability
    case .terminal(let request): request.capability
    case .managed(let request): request.capability
    case .hosted(let request): request.capability
    case .push(let request): request.capability
    case .tracker(let request): request.capability
    case .tasks(let request): request.capability
    case .work: .work
    case .continuation: .continuation
    case .toolServers(let request): request.capability
    case .repository(let request): request.capability
    case .tool(let request): request.capability
    case .changes(let request): request.capability
    case .browser(let request): request.capability
    case .overview: .overview
    case .thread: .thread
    case .watch: .watch
    case .send: .send
    case .start: .start
    case .startOptions: .startOptions
    case .composer: .composer
    case .choose: .choose
    case .input: .input
    case .answer: .answer
    case .reply: .reply
    case .stop: .stop
    case .folder: .folder
    case .file: .file
    case .git: .git
    case .terminals: .terminals
    case .screen: .screen
    case .previews: .previews
    case .tunnel: .tunnel
    case .attach: .attach
    case .attachment: .attachment
    case .usage: .usage
    case .settings: .settings
    case .changeSetting: .changeSetting
    case .backupStatus: .backupStatus
    case .backUpNow: .backUpNow
    case .trustProject: .trustProject
    case .findFiles: .findFiles
    case .projectTests: .projectTests
    case .runTest: .runTest
    case .devices: .devices
    case .device: .device
    case .frame: .frame
    case .touch: .touch
    case .extensions: .extensions
    case .toggle: .toggle
    case .notes: .notes
    case .note: .note
    case .createNote: .createnote
    case .editNote: .editnote
    case .pinNote: .pinnote
    case .deleteNote: .deletenote
    case .buffer: .buffer
    case .save: .save
    case .history: .history
    case .version: .version
    case .automations: .automations
    case .saveAutomation: .saveAutomation
    case .switchAutomation: .switchAutomation
    case .runAutomation: .runAutomation
    case .deleteAutomation: .deleteAutomation
    case .language: .language
    case .applyEdit: .applyEdit
    }
  }

  /// The line to send, with its newline. `known` is the revision the phone already has, `operation` the id under which the
  /// computer does a change once. Keys are sorted, so that the same request is always the same bytes.
  public func line(id: Int, known: String? = nil, operation: String? = nil) throws -> Data {
    var object: [String: Any] = ["id": id]
    switch self {
    case .find(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .upload(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .paged(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .organizing(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .terminal(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .tracker(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .tasks(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .work(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = "work"
    case .continuation(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = "continuation"
    case .toolServers(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .push(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .hosted(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .changes(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .tool(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .repository(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = "repository"
    case .managed(let request):
      object.merge(request.fields) { current, _ in current }
      object["method"] = request.capability.rawValue
    case .hello(let token):
      object["method"] = "hello"
      object["token"] = token
      object["version"] = HostInfo.version
    case .overview:
      object["method"] = "overview"
    case .thread(let thread):
      object["method"] = "thread"
      object["thread"] = thread
    case .watch(let thread):
      object["method"] = "watch"
      object["thread"] = thread
    case .send(let thread, let text):
      object["method"] = "send"
      object["thread"] = thread
      object["text"] = text
    case .startOptions(let project):
      object["method"] = "start_options"
      object["project"] = project
    case .start(let project, let text, let choice):
      object["method"] = "start"
      object["choice"] = choice?.fields
      object["project"] = project
      object["text"] = text
    case .composer(let thread):
      object["method"] = "composer"
      object["thread"] = thread
    case .choose(let thread, let model, let effort, let mode):
      object["method"] = "choose"
      object["thread"] = thread
      // A part left to the assistant is not named.
      object["model"] = model
      object["effort"] = effort
      object["mode"] = mode
    case .input(let thread, let request):
      object["method"] = "input"
      object["thread"] = thread
      object["request"] = request
    case .answer(let thread, let request, let decision, let revision):
      object["method"] = "answer"
      object["thread"] = thread
      object["request"] = request
      object["decision"] = decision.rawValue
      object["revision"] = revision
    case .reply(let thread, let request, let answers):
      object["method"] = "reply"
      object["thread"] = thread
      object["request"] = request
      object["answers"] = answers.map { [$0.question, $0.answer] }
    case .stop(let thread):
      object["method"] = "stop"
      object["thread"] = thread
    case .folder(let place, let path):
      object["method"] = "folder"
      object[place.key] = place.value
      object["path"] = path
    case .file(let place, let path):
      object["method"] = "file"
      object[place.key] = place.value
      object["path"] = path
    case .git(let place):
      object["method"] = "git"
      object[place.key] = place.value
    case .terminals(let project):
      object["method"] = "terminals"
      object["project"] = project
    case .screen(let project, let terminal):
      object["method"] = "screen"
      object["project"] = project
      object["terminal"] = terminal
    case .previews:
      object["method"] = "previews"
    case .tunnel(let port):
      object["method"] = "tunnel"
      object["port"] = port
    case .attach(let thread, let text, let image):
      object["method"] = "attach"
      object["thread"] = thread
      object["text"] = text
      object["image"] = image.base64EncodedString()
    case .attachment(let thread, let path):
      object["method"] = "attachment"
      object["thread"] = thread
      object["path"] = path
    case .usage(let profile, let days):
      object["method"] = "usage"
      object["profile"] = profile
      object["days"] = days
    case .backupStatus:
      object["method"] = "backup_status"
    case .backUpNow:
      object["method"] = "back_up_now"
    case .trustProject(let project, let fullAccess):
      (object["method"], object["project"], object["full_access"]) = ("trust_project", project, fullAccess)
    case .findFiles(let place, let query):
      (object["method"], object["query"]) = ("find_files", query)
      object[place.key] = place.value
    case .projectTests(let project):
      (object["method"], object["project"]) = ("project_tests", project)
    case .runTest(let project, let file, let name, let line):
      (object["method"], object["project"], object["file"], object["name"], object["line"]) = ("run_test", project, file, name, line)
    case .changeSetting(let profile, let setting, let value):
      object["method"] = "change_setting"
      object["profile"] = profile
      object["setting"] = setting
      object["value"] = value.object
    case .settings(let profile):
      object["method"] = "settings"
      object["profile"] = profile
    case .buffer(let place, let path, let page):
      object["method"] = "buffer"
      object[place.key] = place.value
      object["path"] = path
      object["page"] = page
    case .save(let place, let path, let edit):
      object["method"] = "save"
      object[place.key] = place.value
      object["path"] = path
      object["base"] = edit.base
      object["unsaved"] = edit.unsaved
      object["encoding"] = edit.encoding
      object["eol"] = edit.eol.rawValue
      object["text"] = edit.text
    case .history(let place, let path):
      object["method"] = "history"
      object[place.key] = place.value
      object["path"] = path
    case .version(let place, let path, let saved):
      object["method"] = "version"
      object[place.key] = place.value
      object["path"] = path
      object["saved"] = saved
    case .devices:
      object["method"] = "devices"
    case .device(let device, let action):
      object["method"] = "device"
      object["device"] = device
      object.merge(action.fields) { $1 }
    case .frame(let device, let max, let quality):
      object["method"] = "frame"
      object["device"] = device
      object["max"] = max
      object["quality"] = quality
    case .touch(let device, let stroke, let place, let width, let height):
      object["method"] = "touch"
      object["device"] = device
      object["stroke"] = stroke.rawValue
      object["x"] = place.x
      object["y"] = place.y
      object["width"] = width
      object["height"] = height
    case .extensions(let project):
      object["method"] = "extensions"
      object["project"] = project
    case .toggle(let id, let enabled):
      object["method"] = "toggle"
      object["extension"] = id
      object["enabled"] = enabled
    case .notes(let project, let query):
      object["method"] = "notes"
      object["project"] = project
      object["query"] = query
    case .note(let ref):
      object["method"] = "note"
      (object["project"], object["note"]) = (ref.project, ref.id)
    case .createNote(let ref, let title, let text):
      object["method"] = "createnote"
      (object["project"], object["note"]) = (ref.project, ref.id)
      (object["title"], object["text"]) = (title, text)
    case .editNote(let ref, let revision, let title, let text):
      object["method"] = "editnote"
      (object["project"], object["note"]) = (ref.project, ref.id)
      (object["revision"], object["title"], object["text"]) = (revision, title, text)
    case .pinNote(let ref, let pinned):
      object["method"] = "pinnote"
      (object["project"], object["note"]) = (ref.project, ref.id)
      object["pinned"] = pinned
    case .deleteNote(let ref, let revision):
      object["method"] = "deletenote"
      (object["project"], object["note"]) = (ref.project, ref.id)
      object["revision"] = revision
    case .automations:
      object["method"] = "automations"
    case .saveAutomation(let id, let draft):
      object["method"] = "save_automation"
      object["automation"] = id
      object["draft"] = draft.object
    case .switchAutomation(let id, let enabled):
      object["method"] = "switch_automation"
      object["automation"] = id
      object["enabled"] = enabled
    case .language(let place, let path, let version, let action):
      object["method"] = "language"
      object[place.key] = place.value
      object["path"] = path
      object["version"] = version
      object.merge(action.fields) { $1 }
    case .applyEdit(let plan):
      object["method"] = "apply_edit"
      object["plan"] = plan
    case .browser(let request):
      object.merge(request.fields) { $1 }
    case .runAutomation(let id):
      object["method"] = "run_automation"
      object["automation"] = id
    case .deleteAutomation(let id):
      object["method"] = "delete_automation"
      object["automation"] = id
    }
    object["known"] = known
    object["operation"] = operation
    var data = try JSONSerialization.data(withJSONObject: object, options: .sortedKeys)
    data.append(0x0A)
    return data
  }
}

/// What the computer can answer.
public enum Answer<Value: Decodable & Sendable>: Sendable {
  case value(Value, revision: String)
  /// The same as the revision the phone named.
  case unchanged
}

/// Why a request failed, in words for the user.
public enum RemoteError: LocalizedError, Equatable {
  /// The computer refused the request and says why.
  case refused(String)
  /// The secret is no longer accepted: the phone has to pair again.
  case unpaired
  /// The two apps speak versions that do not fit; the sentence says which one to update.
  case incompatible(String)
  /// The computer does not list what the request needs, so it was not sent.
  case unsupported
  case unreachable
  /// Every address that answered showed another certificate than the paired computer's, so nothing was sent to it.
  case untrusted
  case garbled
  /// A change was sent and its answer did not come. Sending the same again finds out, and does it once at most.
  case uncertain
  /// A change was sent, its answer did not come and the computer cannot tell what became of it.
  case unconfirmed

  public var errorDescription: String? {
    switch self {
    case .refused(let reason): reason
    case .unpaired: String(localized: "This phone is no longer paired. Scan the code on your computer again.")
    case .incompatible(let reason): reason
    case .unsupported: String(localized: "The app on your computer cannot do this. Update it there.")
    case .unreachable:
      String(localized: "The computer cannot be reached. It may be asleep or offline, or mobile access is off there. Your pairing is kept.")
    case .untrusted:
      String(localized: "Something else answered at your computer's address: its certificate is not the paired one. Nothing was sent to it.")
    case .garbled: String(localized: "The answer of the computer is not understood. Update both apps.")
    case .uncertain: String(localized: "The computer did not confirm this yet. Try again to find out: it is not done twice.")
    case .unconfirmed: String(localized: "The computer did not confirm this and cannot say whether it happened. Check there before trying again.")
    }
  }
}

/// Stands for an answer whose content does not matter.
public struct Nothing: Decodable, Sendable {}

/// The answer to starting a conversation.
public struct Started: Decodable, Sendable {
  public let thread: String
}

/// The fields of an answer that carries a value.
private struct Envelope<Value: Decodable>: Decodable {
  let ok: Value?
  let unchanged: Bool?
  let revision: String?
}

/// The fields of a refusal.
private struct Failure: Decodable {
  let error: String?
  let code: String?
}

/// Reads one answer line.
public func decodeAnswer<Value: Decodable & Sendable>(_ line: Data, as type: Value.Type) throws -> Answer<Value> {
  // The error is read first: an answer that fails to decode as a value still says why it was refused.
  if let failure = try? JSONDecoder().decode(Failure.self, from: line), let error = failure.error {
    switch failure.code {
    case "unpaired": throw RemoteError.unpaired
    case "incompatible": throw RemoteError.incompatible(error)
    case "uncertain": throw RemoteError.uncertain
    default: throw RemoteError.refused(error)
    }
  }
  guard let envelope = try? JSONDecoder().decode(Envelope<Value>.self, from: line) else { throw RemoteError.garbled }
  if envelope.unchanged == true { return .unchanged }
  guard let value = envelope.ok else { throw RemoteError.garbled }
  return .value(value, revision: envelope.revision ?? "")
}
