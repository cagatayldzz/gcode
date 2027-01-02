import Foundation
import Testing

@testable import RemoteCore

/// The answers and requests shared with the computer's tests, which hold its encoder and its reader against the same file.
private func fixtures() throws -> [String: Any] {
  var folder = URL(filePath: #filePath)
  // Up from this file to the repository.
  for _ in 0..<6 { folder.deleteLastPathComponent() }
  let data = try Data(contentsOf: folder.appending(path: "crates/remote/tests/fixtures/wire.json"))
  return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
}

/// An answer line that carries this value.
private func answer(_ value: Any) throws -> Data {
  try JSONSerialization.data(withJSONObject: ["id": 1, "revision": "a", "ok": value])
}

/// Reads an answer that has to carry a value.
private func read<Value: Decodable & Sendable>(_ value: Any, as type: Value.Type) throws -> Value {
  guard case .value(let read, _) = try decodeAnswer(try answer(value), as: type) else { throw RemoteError.garbled }
  return read
}

/// The same content with a field nobody knows in every object, as a newer computer may send it.
private func extended(_ value: Any) -> Any {
  if let list = value as? [Any] { return list.map(extended) }
  guard let fields = value as? [String: Any] else { return value }
  var object = fields.mapValues(extended)
  object["added_later"] = ["nested": [1, 2]]
  return object
}

@Test func readsWhatTheComputerEncodes() throws {
  let fixtures = try fixtures()
  let overview = try read(try #require(fixtures["overview"]), as: Overview.self)
  #expect(overview.projects.map(\.name) == ["Sample"])
  #expect(overview.threads.first?.status == .approval)
  #expect(overview.threads.first?.pending == ["permission-1", "question-1", "plan-1"])
  let detail = try read(try #require(fixtures["thread"]), as: ThreadDetail.self)
  #expect(detail.items.map(\.kind) == [.user, .thought, .reply, .tool, .tool, .worked, .notice])
  #expect(detail.requests.map(\.kind) == [.permission, .question, .plan])
  // What an approval needs has arrived.
  #expect(detail.requests.first?.approvalRevision(loaded: nil) != nil)
  #expect(detail.changes.map(\.path) == ["README.md"])
}

@Test func readsTheUsageAndSettingsTheComputerEncodes() throws {
  let fixtures = try fixtures()
  let usage = try read(try #require(fixtures["usage"]), as: UsageSummary.self)
  #expect(usage == (try read(extended(try #require(fixtures["usage"])), as: UsageSummary.self)))
  #expect(usage.profile.id == "default")
  #expect(usage.accounts.map(\.limits) == [.known, .silent])
  #expect(usage.accounts.first?.windows.map(\.percent) == [42, 7])
  // Data the computer does not have is told apart from nothing used.
  #expect(usage.accounts.last?.totals == nil)
  #expect(usage.total?.cost == 1234.5)
  let settings = try read(try #require(fixtures["settings"]), as: HostSettings.self)
  #expect(settings.general.keepAwake == "agent")
  #expect(settings.languages.map(\.status) == ["Running", "Off · Not installed"])
}

@Test func writesFiguresAsTheComputerDoes() {
  #expect(money(1234.5) == "$1,234.50")
  #expect(money(0.05) == "$0.05")
  #expect([999, 1_500, 2_000_000, 3_210_000_000].map(short) == ["999", "1.5K", "2.0M", "3.21B"])
}

@Test func fieldsOfANewerComputerChangeNothing() throws {
  let fixtures = try fixtures()
  let overview = try #require(fixtures["overview"])
  let thread = try #require(fixtures["thread"])
  #expect(try read(extended(overview), as: Overview.self) == read(overview, as: Overview.self))
  #expect(try read(extended(thread), as: ThreadDetail.self) == read(thread, as: ThreadDetail.self))
}

@MainActor @Test(arguments: [false, true])
func appliesTheChangeTheComputerSends(newer: Bool) throws {
  let fixtures = try fixtures()
  var change = try #require(fixtures["change"] as? [String: Any])
  (change["from"], change["cursor"]) = ("a", "b")
  var line: Any = ["id": 1, "change": change]
  if newer { line = extended(line) }
  let feed = ThreadFeed()
  feed.show(try read(try #require(fixtures["thread"]), as: ThreadDetail.self), revision: "a")

  try feed.take(try decodeWatchLine(try JSONSerialization.data(withJSONObject: line)))

  #expect(feed.detail == (try read(try #require(fixtures["later"]), as: ThreadDetail.self)))
}

@Test func writesTheRequestsTheComputerReads() throws {
  var draft = AutomationDraft()
  (draft.name, draft.prompt, draft.project, draft.agent) = ("Nightly", "Check the build", "/sample", "assistant")
  draft.zone = "Europe/London"
  let mark = "0123456789abcdef01234567"
  let compared = RepositoryRequest.Compared(branch: "topic", remote: nil, current: "main", head: "abc", target: "def")
  let requests: [Request] = [
    .push(.register(device: "d1", token: "ab12", environment: .sandbox, tag: "t1", activity: "cd34")),
    .push(.revoke(device: "d1")), .push(.event("0123456789abcdef")),
    .paged(.threads(before: "1700000000:thread-1")),
    .paged(.entries(thread: "thread-1", at: 150, mark: mark, before: 150, limit: 150)),
    .paged(.output(thread: "thread-1", position: 3, mark: mark, offset: 0)),
    .overview, .thread("thread-1"), .watch("thread-1"), .send(thread: "thread-1", text: "Go on"),
    .start(project: "/sample", text: "Look around"), .startOptions(project: "/sample"),
    .composer(thread: "thread-1"), .choose(thread: "thread-1", model: "Small", effort: nil, mode: "Ask"),
    .start(
      project: "/sample", text: "Look around",
      choice: StartChoice(assistant: "assistant", account: "second", model: "Small", mode: "Ask")),
    .input(thread: "thread-1", request: "permission-1"),
    .answer(thread: "thread-1", request: "permission-1", decision: .allow, revision: "abc"),
    .reply(thread: "thread-1", request: "question-1", answers: [(question: "Which?", answer: "A")]), .stop(thread: "thread-1"),
    .folder(.project("/sample"), path: ""), .file(.thread("thread-1"), path: "README.md"), .git(.project("/sample")),
    .changes(.status(.project("/sample"), remote: nil)), .changes(.status(.thread("thread-1"), remote: "backup")),
    .changes(.diff(.project("/sample"), path: "README.md", side: .unstaged)),
    .changes(.stage(.project("/sample"), path: "README.md", side: .staged, revision: "r1", hunks: [0])),
    .changes(
      .run(
        .project("/sample"), task: "task-2",
        .commit(summary: "Change it", description: "", branch: "main", head: "1234", index: "abcd"))),
    .changes(.run(.project("/sample"), task: "task-3", .fetch(remote: "origin"))),
    .changes(.run(.project("/sample"), task: "task-4", .pull(branch: "main", head: "1234", remote: "origin", remoteBranch: "main"))),
    .changes(.run(.project("/sample"), task: "task-5", .push(branch: "main", head: "1234", remote: "origin", remoteBranch: "main"))),
    .changes(.run(.project("/sample"), task: "task-6", .message(index: "abcd", reviewed: true))),
    .changes(.task("task-5")),
    .terminals(project: "/sample"), .screen(project: "/sample", terminal: "1"), .previews, .tunnel(port: 5173),
    .attach(thread: "thread-1", text: "Look", image: Data([0xFF, 0xD8, 0xFF])), .usage(profile: "default", days: 7),
    .settings(profile: nil),
    .changeSetting(profile: nil, setting: "auto_save", value: .flag(true)),
    .changeSetting(profile: "work", setting: "cap_turn", value: .number(50_000)),
    .backupStatus, .backUpNow,
    .trustProject(project: "/sample", fullAccess: false), .findFiles(.project("/sample"), query: "main"),
    .projectTests(project: "/sample"), .runTest(project: "/sample", file: "src/a.rs", name: "adds", line: 3),
    .tool(.packages(project: "/sample")), .tool(.runningCommands), .tool(.stopCommand(id: 7, force: true)), .tool(.notices),
    .tool(.dismissNotice(time: 5, message: "Failed")), .tool(.snippets(language: "rust")), .tool(.feedback),
    .tool(.debug(project: "/sample", .look)), .tool(.debug(project: "/sample", .start(file: "a.py", name: "test_a"))),
    .tool(.debug(project: "/sample", .resume)), .tool(.debug(project: "/sample", .pause)), .tool(.debug(project: "/sample", .stepOver)),
    .tool(.debug(project: "/sample", .stepInto)), .tool(.debug(project: "/sample", .stepOut)), .tool(.debug(project: "/sample", .stop)),
    .tool(.debug(project: "/sample", .select(frame: 2))), .tool(.debug(project: "/sample", .toggle(key: "Locals/a"))),
    .tool(.debug(project: "/sample", .breakpoint(file: "a.py", line: 4))),
    .tool(.trustList), .tool(.distrust(project: "/sample")), .tool(.environment(project: "/sample", .list)),
    .tool(.environment(project: "/sample", .set(profile: "dev", name: "PORT", value: "80"))),
    .tool(.environment(project: "/sample", .remove(profile: "dev", name: "PORT"))),
    .tool(.environment(project: "/sample", .activate(profile: "dev"))), .tool(.secrets(.list)),
    .tool(.secrets(.set(name: "KEY", category: "", value: "v"))), .tool(.secrets(.remove(name: "KEY"))), .tool(.profiles(.list)),
    .tool(.profiles(.add(name: "Work"))), .tool(.profiles(.rename(id: "work", name: "Job"))), .tool(.profiles(.delete(id: "work"))),
    .tool(.skills), .tool(.storage(clean: nil)), .tool(.storage(clean: "previews")), .tool(.backup(.check)), .tool(.backup(.preview)),
    .tool(.backup(.restore(merge: true))), .tool(.backup(.undo)), .tool(.workspaceExport), .tool(.workspaceImport(text: "{}")),
    .tool(.hostingAccounts(.list)), .tool(.hostingAccounts(.connect(provider: "github", host: "", organization: "", token: "t"))),
    .tool(.hostingAccounts(.disconnect(key: "k"))), .tool(.agentAccounts(.list)), .tool(.agentAccounts(.add(agent: "a"))),
    .tool(.agentAccounts(.signIn(agent: "a", account: "1"))), .tool(.agentAccounts(.signOut(agent: "a", account: nil))),
    .tool(.agentAccounts(.remove(account: "1"))), .tool(.computerTerminal(.look)), .tool(.computerTerminal(.line("y"))),
    .tool(.computerTerminal(.interrupt)), .tool(.deviceSetup(.options)),
    .tool(.deviceSetup(.create(platform: "ios", name: "P", kind: "k", system: "s"))),
    .tool(.deviceSetup(.download(platform: "ios", system: "18.4"))), .tool(.design(project: "/sample", .list)),
    .tool(.design(project: "/sample", .board(file: "a.design", board: "b"))), .tool(.spotify(.look)), .tool(.spotify(.toggle)),
    .tool(.spotify(.next)), .tool(.spotify(.previous)),
    .language(.project("/sample"), path: "a.ts", version: "v", .outline),
    .language(.project("/sample"), path: "a.ts", version: "v", .format),
    .extensions(project: "/sample"), .toggle(extension: "notes", enabled: true),
    .notes(project: "/sample", query: "plan"), .note(NoteRef(project: "/sample", id: "n1")),
    .createNote(NoteRef(project: "/sample", id: "n2"), title: "Plan", text: "First"),
    .editNote(NoteRef(project: "/sample", id: "n1"), revision: "abc", title: "Plan", text: "Second"),
    .pinNote(NoteRef(project: "/sample", id: "n1"), pinned: true),
    .deleteNote(NoteRef(project: "/sample", id: "n1"), revision: "abc"),
    .automations, .saveAutomation(id: "1", draft: draft), .switchAutomation(id: "1", enabled: false), .runAutomation(id: "1"),
    .deleteAutomation(id: "1"),
    .devices, .device("android:Pixel_9", .start), .frame(device: "android:Pixel_9", max: 1280, quality: 70),
    .touch(device: "android:Pixel_9", stroke: .down, place: TouchPlace(x: 5_000, y: 2_500), width: 720, height: 1600),
    .browser(.tabs), .browser(.act(tab: "4294967298", .open("https://example.com/"))),
    .browser(.frame(tab: "4294967298", max: 1280, quality: 70)),
    .browser(.input(tab: "4294967298", view: "0f1e2d3c4b5a6978", .tap(TouchPlace(x: 5_000, y: 2_500)))),
    .hosted(.pulls(project: "/sample")), .hosted(.pullDraft(project: "/sample")),
    .hosted(.openPull(project: "/sample", title: "Fix", body: "Why", source: "topic", target: "main", draft: false)),
    .hosted(.pull(project: "/sample", number: 7)), .hosted(.pullDiff(project: "/sample", number: 7)),
    .hosted(
      .review(
        project: "/sample", number: 7, head: "abc", verdict: .changes, body: "Again",
        comments: [LineNote(path: "a.rs", line: 2, old: true, body: "Why?")])),
    .hosted(.merge(project: "/sample", number: 7, head: "abc")),
    .hosted(.runs(project: "/sample", pages: 1)), .hosted(.jobs(project: "/sample", run: 9)),
    .hosted(.log(project: "/sample", job: 41, before: 100)), .hosted(.rerun(project: "/sample", run: 9, attempt: 1, job: 41)),
    .tracker(.repositories), .tracker(.list(project: "/sample", state: "open", search: "label:bug", pages: 1)),
    .tracker(.show(project: "/sample", number: 7)), .tracker(.create(project: "/sample", title: "Bug", body: "Steps", labels: ["bug"])),
    .tracker(.edit(project: "/sample", number: 7, seen: "abc", title: "Bug again", body: nil, labels: nil)),
    .tracker(.comment(project: "/sample", number: 7, text: "Seen it")),
    .tracker(.setState(project: "/sample", number: 7, open: false, reason: "completed")),
    .buffer(.project("/sample"), path: "a.txt", page: 0),
    .save(.project("/sample"), path: "a.txt", edit: SaveEdit(base: "abc", unsaved: "def", encoding: "utf-8", eol: .crlf, text: "a\n")),
    .history(.thread("thread-1"), path: "a.txt"), .version(.project("/sample"), path: "a.txt", saved: 1_700_000_000_000),
    .language(.project("/sample"), path: "a.ts", version: "v", .diagnostics), .applyEdit(plan: "abc"),
    .terminal(.shells(project: "/sample")), .terminal(.open(project: "/sample", request: "r1", start: .task("make:test"))),
    .terminal(.close(TerminalRef(project: "/sample", id: "1"))),
    .terminal(.type(TerminalRef(project: "/sample", id: "1"), Typed(text: "ls", key: "enter"))),
    .terminal(.console(TerminalRef(project: "/sample", id: "1"), history: 200, size: ConsoleSize(columns: 48, lines: 30))),
    .organizing(.organize(thread: "thread-1", pinned: true, archived: false)),
    .organizing(.find(query: "build", archived: true)), .organizing(.lineage(thread: "thread-1")),
    .organizing(.editQueued(thread: "thread-1", id: "q1", text: "Then test")),
    .organizing(.cancelQueued(thread: "thread-1", id: "q1")),
    .organizing(.regenerate(thread: "thread-1", position: 0, at: 1_700_000_000)),
    .organizing(.branch(thread: "thread-1", text: "Try another way")),
    .upload(.begin(upload: "u1", name: "shot.png", size: 3)), .upload(.chunk(upload: "u1", offset: 0, data: Data([0x89, 0x50, 0x4E]))),
    .upload(.cancel(upload: "u1")),
    .upload(.submit(.thread("thread-1"), text: "Look", uploads: ["u1"], references: ["src/a.rs"], choice: nil)),
    .repository(.graph(project: "/sample", offset: 200, bookmarked: false)),
    .repository(.search(project: "/sample", query: "fix", content: true)), .repository(.commit(project: "/sample", id: "abc")),
    .repository(.bookmark(project: "/sample", commit: "abc", bookmarked: true)), .repository(.branches(project: "/sample")),
    .repository(.create(project: "/sample", name: "topic", carry: .bring)),
    .repository(.switchBranch(project: "/sample", name: "topic", current: "main", carry: .leave)),
    .repository(.compare(project: "/sample", branch: "topic", remote: "origin")),
    .repository(.merge(project: "/sample", compared: compared)), .repository(.rebase(project: "/sample", compared: compared)),
    .repository(.operation(project: "/sample")), .repository(.conflict(project: "/sample", path: "a.txt")),
    .repository(.resolve(project: "/sample", path: "a.txt", token: "t", revision: "r", choice: .text("a\n"))),
    .repository(.step(project: "/sample", token: "t", step: .abort)),
    .repository(.revert(project: "/sample", commit: "abc", current: "main", head: "def")),
    .repository(.cherryPick(project: "/sample", commit: "abc", branch: "topic", current: "main", head: "def")),
    .repository(.reset(project: "/sample", commit: "abc", mode: .hard, current: "main", head: "def")),
    .repository(.undoCommit(project: "/sample", commit: "abc")), .repository(.deleteBranch(project: "/sample", name: "topic")),
    .repository(.renameBranch(project: "/sample", name: "topic", to: "other")),
    .repository(.amend(project: "/sample", commit: "abc", summary: "Fix", description: "")),
    .tasks(.list(before: nil)), .tasks(.list(before: "1700000000:thread-1")), .tasks(.worktrees(project: "/sample")),
    .tasks(.review(thread: "thread-1", file: nil)), .tasks(.review(thread: "thread-1", file: "README.md")),
    .tasks(.merge(thread: "thread-1", revision: "0123456789abcdef0123456789abcdef01234567")),
    .toolServers(.list(project: "/work/app")),
    .toolServers(
      .change(project: "/work/app", revision: "abc", .add(source: .profile, name: "docs", draft: .http(url: "https://example.com/mcp")))),
    .toolServers(
      .change(
        project: "/work/app", revision: "abc",
        .edit(server: "s1", draft: .command(program: "npx", arguments: ["-y", "@scope/server"])))),
    .toolServers(.change(project: "/work/app", revision: "abc", .remove(server: "s1"))),
    .toolServers(.change(project: "/work/app", revision: "abc", .enable(server: "s1"))),
    .toolServers(.change(project: "/work/app", revision: "abc", .disable(server: "s1"))),
    .work(.review(thread: "thread-1", branch: nil, file: nil)), .work(.review(thread: "thread-1", branch: "topic", file: "README.md")),
    .work(.approve(thread: "thread-1", revision: "abc", branch: nil, files: ["README.md"])),
    .work(.approve(thread: "thread-1", revision: "abc", branch: "topic", files: [])),
    .work(.restorePreview(thread: "thread-1", at: 0)), .work(.restore(thread: "thread-1", at: 0, revision: "abc")),
    .work(.recover(thread: "thread-1", recovery: "refs/x")), .work(.discardPreview(thread: "thread-1")),
    .work(.discard(thread: "thread-1", revision: "abc", deleteBranch: nil, closeRequest: nil)),
    .work(.discard(thread: "thread-1", revision: "abc", deleteBranch: "topic", closeRequest: 4)),
    .continuation(.look(thread: "thread-1")), .continuation(.find(TerminalRef(project: "/sample", id: "1"))),
    .continuation(.toTerminal(thread: "thread-1", revision: "abc")), .continuation(.toChat(thread: "thread-1", revision: "abc")),
    .attachment(thread: "thread-1", path: "shot.png"),
  ]
  let expected = try #require(try fixtures()["requests"] as? [[String: Any]])
  #expect(requests.count == expected.count)
  for (request, expected) in zip(requests, expected) {
    let sent = try #require(try JSONSerialization.jsonObject(with: try request.line(id: 1)) as? [String: Any])
    #expect(NSDictionary(dictionary: sent) == NSDictionary(dictionary: expected))
  }
  // Every capability has its line above, or one among the project requests, which have a fixture of their own.
  let covered = requests + projectRequests.map(Request.managed) + findRequests.map(Request.find)
  // Those of the connection itself are no requests.
  #expect(Set(covered.compactMap(\.capability)) == Set(Capability.allCases).subtracting([.multiplex, .operations, .maintenance]))
}

@Test func refusesMalformedAnswers() throws {
  for malformed in try #require(try fixtures()["malformed"] as? [[String: String]]) {
    let name = try #require(malformed["case"])
    let line = Data(try #require(malformed["line"]).utf8)
    #expect(throws: RemoteError.garbled, "\(name)") {
      switch malformed["reader"] {
      case "overview": _ = try decodeAnswer(line, as: Overview.self)
      case "watch": _ = try decodeWatchLine(line)
      default: _ = try decodeAnswer(line, as: ThreadDetail.self)
      }
    }
  }
}

/// A snippet is indented like its line and leaves the cursor on its first stop, as on the computer.
@Test func expandsSnippets() {
  let snippet = SnippetText("for ${1:item} in $2 {\n\t$0\n}", indent: "  ", unit: "  ")
  #expect(snippet.text == "for item in  {\n    \n  }")
  #expect(snippet.cursor == 4)
}
