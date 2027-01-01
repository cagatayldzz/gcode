// The phone's workflows against a scripted computer in Rust (`remote-fixture`, which serves the real server, protocol,
// encoders, file and Git services). `scripts/ci/test-mobile.sh` builds it and names it in `REMOTE_FIXTURE`; without that these
// tests are skipped. No assistant, account or credential is involved.

#if os(macOS)
  import Foundation
  import Testing

  @testable import RemoteCore

  private let fixtureBinary = ProcessInfo.processInfo.environment["REMOTE_FIXTURE"]

  /// Runs Git in a folder with an identity of its own, so that a run depends on nothing of the user's configuration.
  private func git(_ folder: URL, _ arguments: String...) throws {
    let process = Process()
    process.executableURL = URL(filePath: "/usr/bin/git")
    process.arguments = ["-C", folder.path, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid"] + arguments
    process.environment = ["GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null", "HOME": folder.path]
    process.standardOutput = FileHandle.nullDevice
    process.standardError = FileHandle.nullDevice
    try process.run()
    process.waitUntilExit()
    try #require(process.terminationStatus == 0, "git \(arguments.joined(separator: " ")) failed")
  }

  /// Lines of forty, the first and last of which a test changes to make two hunks.
  private func lines(first: String, last: String) -> String {
    ([first] + (2...39).map { "line \($0)" } + [last]).joined(separator: "\n") + "\n"
  }

  /// One scripted computer with its own project folder, which ends when the test lets go of it.
  @MainActor private final class Computer {
    let folder: URL
    let project: URL
    let pairing: Pairing
    private let process = Process()
    private let input = Pipe()
    private let output = Pipe()
    private var unread = Data()

    init() throws {
      folder = FileManager.default.temporaryDirectory.appending(path: "fixture-\(UUID().uuidString)", directoryHint: .isDirectory)
      let project = folder.appending(path: "project", directoryHint: .isDirectory)
      try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
      try git(project, "init", "-b", "main")
      // The computer compares the place a phone names with the resolved path.
      self.project = project.resolvingSymlinksInPath()
      try lines(first: "line 1", last: "line 40").write(to: project.appending(path: "notes.txt"), atomically: true, encoding: .utf8)
      try git(project, "add", ".")
      try git(project, "commit", "-m", "Start")

      process.executableURL = URL(filePath: fixtureBinary ?? "")
      process.arguments = ["--project", self.project.path]
      process.standardInput = input
      process.standardOutput = output
      try process.run()
      var link = Data()
      while !link.contains(0x0A) {
        let more = output.fileHandleForReading.availableData
        try #require(!more.isEmpty, "The fixture ended before it printed its link.")
        link.append(more)
      }
      let line = String(decoding: link.prefix { $0 != 0x0A }, as: UTF8.self)
      pairing = try #require(Pairing(link: line))
    }

    deinit {
      process.terminate()
      try? FileManager.default.removeItem(at: folder)
    }

    /// Gives the fixture one command and returns the line it answers with.
    @discardableResult
    func command(_ command: String) throws -> String {
      try input.fileHandleForWriting.write(contentsOf: Data("\(command)\n".utf8))
      while !unread.contains(0x0A) {
        let more = output.fileHandleForReading.availableData
        try #require(!more.isEmpty, "The fixture ended.")
        unread.append(more)
      }
      let end = unread.firstIndex(of: 0x0A)!
      let line = String(decoding: unread[unread.startIndex..<end], as: UTF8.self)
      unread = Data(unread[unread.index(after: end)...])
      return line
    }

    /// How often each change was carried out; `inference` is how often a model would have been asked.
    func effects() throws -> [String: Int] {
      try JSONDecoder().decode([String: Int].self, from: Data(try command("effects").utf8))
    }

    /// The bytes that crossed the network, read once what was on the way has passed the relay.
    func bytes() async throws -> Int {
      try await Task.sleep(for: .milliseconds(150))
      return try #require(Int(try command("bytes")))
    }

    var place: Place { .project(project.path) }

    func session() -> Session {
      Session(pairing: pairing, client: Client(pairing: pairing))
    }
  }

  /// Waits until a condition holds, for what arrives on its own.
  @MainActor private func eventually(_ what: String, _ condition: () async throws -> Bool) async throws {
    let started = ContinuousClock.now
    while try await !condition() {
      try #require(started.duration(to: .now) < .seconds(15), "Timed out waiting for \(what).")
      try await Task.sleep(for: .milliseconds(20))
    }
  }

  /// The conversation as it is now.
  @MainActor private func look(_ session: Session, _ thread: String) async throws -> ThreadDetail {
    try #require(await session.look(at: thread, known: nil)).0
  }

  /// Serial, so that the byte counts and timings of one computer are not disturbed by the others starting.
  @Suite(.enabled(if: fixtureBinary != nil), .serialized)
  @MainActor struct EndToEndTests {
    @Test func aPairedPhoneListsAndReadsWithoutAskingAModel() async throws {
      let computer = try Computer()
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      let overview = try #require(session.overview)
      #expect(overview.projects.map(\.name) == ["Sample"])
      #expect(Set(overview.threads.map(\.id)) == ["chat", "approval"])
      _ = try await look(session, "chat")
      _ = try await session.read(.folder(computer.place, path: ""), as: Nothing.self)
      await session.changes(for: computer.place).refresh()
      #expect(session.problem == nil)
      #expect(try computer.effects() == [:])
    }

    @Test func aReplyStreamsAndSurvivesALostNetwork() async throws {
      let computer = try Computer()
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      let feed = ThreadFeed()
      let following = Task { await session.follow("chat", into: feed, retry: .milliseconds(100)) }
      defer { following.cancel() }
      try await eventually("the conversation") { feed.detail != nil }
      #expect(await session.perform(.send(thread: "chat", text: "Go on")))
      try await eventually("the first words") { feed.detail?.writing.isEmpty == false }
      try computer.command("cut")
      try await eventually("the whole reply") { feed.detail?.working == false }
      let items = try #require(feed.detail?.items)
      #expect(items.filter { $0.kind == .user }.map(\.text) == ["Hello", "Go on"])
      #expect(items.last?.text == "The made up assistant read the message and changed nothing.")
      #expect(try computer.effects() == ["send": 1, "inference": 1])
    }

    @Test func aMessageWhoseAnswerIsLostIsSentOnce() async throws {
      let computer = try Computer()
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      try computer.command("lose")
      #expect(await session.perform(.send(thread: "chat", text: "Only once")))
      #expect(session.failure == nil)
      try await eventually("the reply") { try await look(session, "chat").working == false }
      let said = try await look(session, "chat").items.filter { $0.text == "Only once" }
      #expect(said.count == 1)
      #expect(try computer.effects() == ["send": 1, "inference": 1])
    }

    @Test func approvingNeedsTheRevisionThatWasReviewed() async throws {
      let computer = try Computer()
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      let request = try #require(try await look(session, "approval").requests.first)
      let stale = Request.answer(thread: "approval", request: request.id, decision: .allow, revision: "another")
      #expect(await session.perform(stale) == false)
      #expect(try computer.effects() == [:])
      let revision = try #require(request.approvalRevision(loaded: nil))
      let allow = Request.answer(thread: "approval", request: request.id, decision: .allow, revision: revision)
      #expect(await session.perform(allow))
      #expect(try await look(session, "approval").requests.isEmpty)
      // A second tap, or a notification that is older than the answer, changes nothing.
      #expect(await session.perform(allow) == false)
      #expect(try computer.effects() == ["answer": 1])
    }

    @Test func aQueuedMessageThatStartedMeanwhileCannotBeChanged() async throws {
      let computer = try Computer()
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      #expect(await session.perform(.send(thread: "chat", text: "hold this turn")))
      #expect(await session.perform(.send(thread: "chat", text: "after it")))
      #expect(try await look(session, "chat").queued == ["after it"])
      let edit = Request.organizing(.editQueued(thread: "chat", id: "after it", text: "after it, changed"))
      #expect(await session.perform(edit))
      // Stopping does not start the queue here; the next message does, which takes the waiting one away.
      #expect(await session.perform(.stop(thread: "chat")))
      #expect(await session.perform(.send(thread: "chat", text: "another")))
      try await eventually("the queue to run") { try await look(session, "chat").queued.isEmpty }
      session.failure = nil
      #expect(await session.perform(.organizing(.cancelQueued(thread: "chat", id: "after it, changed"))) == false)
      #expect(session.failure != nil)
      #expect(try computer.effects()["cancel_queued"] == nil)
    }

    @Test func stagingOneHunkCommitsOnlyThat() async throws {
      let computer = try Computer()
      try lines(first: "changed first", last: "changed last")
        .write(to: computer.project.appending(path: "notes.txt"), atomically: true, encoding: .utf8)
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      let panel = session.changes(for: computer.place)
      await panel.refresh()
      #expect(panel.status?.unstaged.map(\.path) == ["notes.txt"])
      let diff = try await panel.diff("notes.txt", .unstaged)
      #expect(diff.hunks.count == 2)
      #expect(await panel.stage("notes.txt", .unstaged, of: diff, hunks: [0]))
      // What was reviewed before the staging is no longer what is there.
      #expect(await panel.stage("notes.txt", .unstaged, of: diff, hunks: [1]) == false)
      let commit = try #require(panel.status?.commit(summary: "First line", description: ""))
      await panel.run(commit)
      try await eventually("the commit") { !panel.busy }
      #expect(panel.failed == false)
      await panel.refresh()
      #expect(panel.status?.staged.isEmpty == true)
      #expect(panel.status?.unstaged.map(\.path) == ["notes.txt"])
      #expect(try computer.effects() == ["stage": 1, "git_run": 1])
    }

    @Test func aSaveNeverReplacesWhatThePhoneDidNotSee() async throws {
      let computer = try Computer()
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      let file = FileRef(place: computer.place, path: "notes.txt")
      let editor = FileEditor(file: file, session: session, drafts: DraftStore(root: computer.folder.appending(path: "drafts"), pin: computer.pairing.pin))
      await editor.load()
      editor.edit("written on the phone\n")
      let onDisk = computer.project.appending(path: "notes.txt")
      try "written on the computer\n".write(to: onDisk, atomically: true, encoding: .utf8)
      await editor.save()
      #expect(editor.conflict != nil)
      #expect(try String(contentsOf: onDisk, encoding: .utf8) == "written on the computer\n")
      editor.keepMine()
      await editor.save()
      #expect(try String(contentsOf: onDisk, encoding: .utf8) == "written on the phone\n")
      #expect(try computer.effects() == ["save": 1])
    }

    @Test func aRevokedPhoneIsToldToPairAgainAndChangesNothing() async throws {
      let computer = try Computer()
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      try computer.command("revoke")
      #expect(await session.perform(.send(thread: "chat", text: "No longer allowed")) == false)
      await session.refresh()
      #expect(session.unpaired)
      #expect(try computer.effects() == [:])
    }

    @Test func switchingComputersKeepsThemApart() async throws {
      let first = try Computer()
      let second = try Computer()
      let old = first.session()
      await old.refresh()
      old.close()
      let session = second.session()
      defer { session.close() }
      await session.refresh()
      #expect(session.overview?.projects.map(\.path) == [second.project.path])
      // A screen left over from the computer that was left can reach neither.
      #expect(await old.perform(.send(thread: "chat", text: "Wrong computer")) == false)
      #expect(try first.effects() == [:])
      #expect(try second.effects() == [:])
    }

    @Test func aRefusalForAFolderThatIsNotListedReachesTheUser() async throws {
      let computer = try Computer()
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      await #expect(throws: (any Error).self) {
        _ = try await session.read(.folder(.project("/not/listed"), path: ""), as: Nothing.self)
      }
      await #expect(throws: (any Error).self) {
        _ = try await session.read(.file(computer.place, path: "../outside"), as: Nothing.self)
      }
    }

    /// Budgets of `docs/mobile-performance.md`. They are byte counts and silence, which do not depend on how fast the machine is.
    @Test func idleLooksStayWithinTheirBytesAndNothingRunsAfterLeaving() async throws {
      let computer = try Computer()
      let session = computer.session()
      defer { session.close() }
      await session.refresh()
      var before = try await computer.bytes()
      for _ in 0..<10 { await session.refresh() }
      let look = (try await computer.bytes() - before) / 10
      #expect(look <= 250, "An unchanged list costs \(look) bytes.")

      let feed = ThreadFeed()
      let following = Task { await session.follow("chat", into: feed) }
      try await eventually("the conversation") { feed.detail != nil }
      following.cancel()
      await following.value
      try await Task.sleep(for: .seconds(1))
      before = try await computer.bytes()
      // Longer than the pause between two pings of a subscription.
      try await Task.sleep(for: .seconds(17))
      #expect(try await computer.bytes() == before, "Something is still sent after leaving the conversation.")
      #expect(try computer.effects() == [:])
    }
  }
#endif
