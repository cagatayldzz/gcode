import RemoteCore
import SwiftUI
import UniformTypeIdentifiers

/// The maintenance and recovery tools of a project's repository. Git runs on the computer, with its own credentials.
struct MaintenanceView: View {
  let project: String
  /// Told after something moved, so that history and branches are read again.
  let changed: () -> Void

  var body: some View {
    List {
      Section("Work set aside") {
        NavigationLink("Stashes") { StashesView(project: project, changed: changed) }
        NavigationLink("Patches") { PatchesView(project: project, changed: changed) }
      }
      Section("History") {
        NavigationLink("Tags") { TagsView(project: project, changed: changed) }
        NavigationLink("Recover lost commits") { ReflogView(project: project, changed: changed) }
        NavigationLink("Bisect") { BisectView(project: project, changed: changed) }
      }
      Section("Repository") {
        NavigationLink("Submodules, LFS, signing and hooks") { StatusView(project: project, changed: changed) }
        NavigationLink("Health") { HealthView(project: project) }
      }
    }
    .navigationTitle("Maintenance")
  }
}

/// A change that waits to be agreed to.
private struct Pending {
  let title: String
  let label: String
  var destructive = false
  let run: @MainActor () async -> Void
}

/// What one screen shows, reads and changes. A change is followed by reading again, whether it was done or refused.
@MainActor @Observable
private final class Screen<Value: Decodable & Sendable> {
  var value: Value?
  var problem: String?
  var notice: String?
  var busy = false
  var pending: Pending?

  func read(_ request: MaintenanceRequest, of project: String, through session: Session) async {
    do {
      value = try await session.maintenance(request, of: project, as: Value.self)
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  /// Carries out `work`, which returns what to say about it, then reads again.
  func change(then reload: () async -> Void, _ work: () async throws -> String?) async {
    busy = true
    defer { busy = false }
    (problem, notice) = (nil, nil)
    var failure: String?
    do {
      notice = try await work()
    } catch {
      failure = error.localizedDescription
    }
    await reload()
    if let failure { problem = failure }
  }
}

/// The list of one screen with its messages and its confirmation.
private struct ScreenList<Value: Decodable & Sendable, Rows: View>: View {
  @Bindable var screen: Screen<Value>
  let title: String
  let reload: () async -> Void
  @ViewBuilder let rows: (Value) -> Rows

  var body: some View {
    List {
      if let problem = screen.problem { Text(problem).foregroundStyle(.orange) }
      if let notice = screen.notice { Label(notice, systemImage: "checkmark.circle") }
      if let value = screen.value {
        rows(value)
      } else if screen.problem == nil {
        ProgressView()
      }
    }
    .disabled(screen.busy)
    .navigationTitle(title)
    .navigationBarTitleDisplayMode(.inline)
    .refreshable { await reload() }
    .task { await reload() }
    .confirmationDialog(
      screen.pending?.title ?? "",
      isPresented: Binding(get: { screen.pending != nil }, set: { if !$0 { screen.pending = nil } }), titleVisibility: .visible,
      presenting: screen.pending
    ) { pending in
      Button(pending.label, role: pending.destructive ? .destructive : nil) { Task { await pending.run() } }
    }
  }
}

private func day(_ time: Int) -> String {
  Date(timeIntervalSince1970: TimeInterval(time)).formatted(date: .abbreviated, time: .shortened)
}

private func short(_ id: String) -> String { String(id.prefix(7)) }

/// The stashes: looked at, put back while being kept, or removed.
private struct StashesView: View {
  let project: String
  let changed: () -> Void

  @Environment(Session.self) private var session
  @State private var screen = Screen<StashList>()

  var body: some View {
    ScreenList(screen: screen, title: "Stashes", reload: reload) { list in
      if list.entries.isEmpty { Text("Nothing is stashed").foregroundStyle(.secondary) }
      ForEach(list.entries) { entry in
        Section("\(entry.selector) · \(day(entry.time))") {
          Text(entry.subject)
          NavigationLink("Show changes") { StashPatchView(project: project, id: entry.id) }
          Button("Restore, keeping the stash") {
            screen.pending = Pending(title: "Put the changes of \(entry.selector) into the working tree on your computer?", label: "Restore") {
              await change(.applyStash(id: entry.id, state: list.state), done: "Restored. The stash is kept.")
            }
          }
          Button("Drop…", role: .destructive) {
            screen.pending = Pending(
              title: "Remove “\(entry.subject)” for good? Its changes cannot be brought back.", label: "Drop stash", destructive: true
            ) {
              await change(.dropStash(id: entry.id), done: "The stash was removed.")
            }
          }
        }
      }
    }
  }

  private func reload() async {
    await screen.read(.stashes, of: project, through: session)
  }

  private func change(_ request: MaintenanceRequest, done: String) async {
    await screen.change(then: reload) {
      _ = try await session.maintenance(request, of: project, as: MaintenanceMessage.self)
      changed()
      return done
    }
  }
}

private struct StashPatchView: View {
  let project: String
  let id: String

  @Environment(Session.self) private var session
  @State private var screen = Screen<StashPatch>()

  var body: some View {
    ScreenList(screen: screen, title: "Stash", reload: { await screen.read(.stash(id: id), of: project, through: session) }) { stash in
      Text(stash.patch).font(.caption.monospaced()).textSelection(.enabled)
    }
  }
}

/// The local tags, with a new one on the current commit and removal.
private struct TagsView: View {
  let project: String
  let changed: () -> Void

  @Environment(Session.self) private var session
  @State private var screen = Screen<TagList>()
  @State private var name = ""
  @State private var message = ""

  var body: some View {
    ScreenList(screen: screen, title: "Tags", reload: reload) { list in
      if !list.head.isEmpty {
        Section("New tag at \(short(list.head))") {
          TextField("Name", text: $name).autocorrectionDisabled().textInputAutocapitalization(.never)
          TextField("Message (optional)", text: $message, axis: .vertical)
          Button("Create tag") {
            let (name, message) = (name, message)
            screen.pending = Pending(title: "Create the tag \(name) at \(short(list.head))? It is not pushed.", label: "Create tag") {
              await change(.createTag(name: name, commit: list.head, message: message), done: "Tag \(name) was created.")
            }
          }
          .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
        }
      }
      Section("Local tags") {
        if list.tags.isEmpty { Text("No tags").foregroundStyle(.secondary) }
        ForEach(list.tags) { tag in
          VStack(alignment: .leading) {
            Text(tag.name)
            Text([short(tag.target), tag.message].compactMap { $0 }.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
          }
          .swipeActions {
            Button("Delete", role: .destructive) {
              screen.pending = Pending(
                title: "Delete the local tag \(tag.name) at \(short(tag.target))? A pushed tag stays on the remote.", label: "Delete tag",
                destructive: true
              ) {
                await change(.deleteTag(name: tag.name, object: tag.id), done: "Tag \(tag.name) was deleted.")
              }
            }
            // The swipe only asks; the row stays until the computer has removed the tag.
            .tint(.red)
          }
        }
        if list.truncated { Text("More tags are on your computer.").foregroundStyle(.secondary) }
      }
    }
  }

  private func reload() async {
    await screen.read(.tags, of: project, through: session)
  }

  private func change(_ request: MaintenanceRequest, done: String) async {
    await screen.change(then: reload) {
      _ = try await session.maintenance(request, of: project, as: MaintenanceMessage.self)
      changed()
      return done
    }
  }
}

/// Taking changes out as a patch file, and applying one from this phone after looking at what it does.
private struct PatchesView: View {
  let project: String
  let changed: () -> Void

  @Environment(Session.self) private var session
  @State private var commit = ""
  @State private var exported: (file: URL, files: [PatchedFile])?
  @State private var picking = false
  @State private var incoming: (upload: String, check: PatchCheck)?
  @State private var problem: String?
  @State private var notice: String?
  @State private var busy = false
  @State private var confirming = false

  var body: some View {
    List {
      if let problem { Text(problem).foregroundStyle(.orange) }
      if let notice { Label(notice, systemImage: "checkmark.circle") }
      Section("Export") {
        Button("Uncommitted changes of tracked files") { Task { await export(nil) } }
        TextField("Or a commit id", text: $commit).autocorrectionDisabled().textInputAutocapitalization(.never)
        Button("Export that commit") { Task { await export(commit.trimmingCharacters(in: .whitespaces)) } }
          .disabled(commit.trimmingCharacters(in: .whitespaces).isEmpty)
        if let exported {
          ShareLink("Save or share \(exported.file.lastPathComponent) (\(exported.files.count) files)", item: exported.file)
        }
      }
      if session.supports(.uploadBegin) {
        Section("Import") {
          Button("Choose a patch file…") { picking = true }
          if let incoming {
            ForEach(incoming.check.files) { file in
              Text("\(file.path)  +\(file.added) −\(file.removed)\(file.binary ? " (binary)" : "")").font(.caption.monospaced())
            }
            if let why = incoming.check.problem {
              Text("It does not apply: \(why)").foregroundStyle(.orange)
            }
            DisclosureGroup("Patch text") {
              Text(incoming.check.text).font(.caption.monospaced()).textSelection(.enabled)
              if incoming.check.truncated { Text("The rest is not shown.").foregroundStyle(.secondary) }
            }
            Button("Apply to the working tree…") { confirming = true }.disabled(incoming.check.problem != nil)
          }
        }
      }
    }
    .disabled(busy)
    .navigationTitle("Patches")
    .navigationBarTitleDisplayMode(.inline)
    .fileImporter(isPresented: $picking, allowedContentTypes: [.text, .data]) { result in
      Task { await preview(result) }
    }
    .confirmationDialog(
      "Change the files on your computer as this patch says? Nothing is committed.", isPresented: $confirming, titleVisibility: .visible
    ) {
      Button("Apply patch") { Task { await apply() } }
    }
  }

  private func attempt(_ work: () async throws -> Void) async {
    busy = true
    defer { busy = false }
    (problem, notice) = (nil, nil)
    do {
      try await work()
    } catch {
      problem = error.localizedDescription
    }
  }

  private func export(_ commit: String?) async {
    exported = nil
    await attempt {
      let patch = try await session.maintenance(.exportPatch(commit: commit), of: project, as: PatchExport.self)
      // Only the last part of the name is used, so that it stays in the temporary folder.
      let file = FileManager.default.temporaryDirectory.appending(path: (patch.name as NSString).lastPathComponent)
      try patch.data.write(to: file, options: .atomic)
      exported = (file, patch.files)
    }
  }

  private func preview(_ result: Result<URL, any Error>) async {
    incoming = nil
    await attempt {
      let file = try result.get()
      let scoped = file.startAccessingSecurityScopedResource()
      defer { if scoped { file.stopAccessingSecurityScopedResource() } }
      let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
      guard size <= PatchCheck.limit else { throw RemoteError.refused("This patch is larger than 8 MB.") }
      let upload = try await session.uploadPatch(named: file.lastPathComponent, try Data(contentsOf: file))
      let check = try await session.maintenance(.previewPatch(upload: upload), of: project, as: PatchCheck.self)
      incoming = (upload, check)
    }
  }

  private func apply() async {
    guard let shown = incoming else { return }
    await attempt {
      let request = MaintenanceRequest.applyPatch(upload: shown.upload, revision: shown.check.revision, state: shown.check.state)
      do {
        notice = try await session.maintenance(request, of: project, as: MaintenanceMessage.self).message
        incoming = nil
        changed()
      } catch {
        // Something moved: show what the patch does now before it can be applied again.
        let check = try? await session.maintenance(.previewPatch(upload: shown.upload), of: project, as: PatchCheck.self)
        incoming = check.map { (shown.upload, $0) }
        throw error
      }
    }
  }
}

/// Where HEAD has been, each place with a preview of what a branch there would bring back.
private struct ReflogView: View {
  let project: String
  let changed: () -> Void

  @Environment(Session.self) private var session
  @State private var screen = Screen<Reflog>()

  var body: some View {
    ScreenList(screen: screen, title: "Recover", reload: { await screen.read(.reflog, of: project, through: session) }) { log in
      if log.entries.isEmpty { Text("No history of HEAD").foregroundStyle(.secondary) }
      // The same commit can appear more than once, so the place in the log tells the rows apart.
      ForEach(Array(log.entries.enumerated()), id: \.offset) { _, entry in
        NavigationLink {
          RecoveryView(project: project, commit: entry.id, changed: changed)
        } label: {
          VStack(alignment: .leading) {
            Text(entry.message).lineLimit(2)
            Text("\(short(entry.id)) · \(day(entry.time))\(entry.lost > 0 ? " · \(entry.lost) lost" : "")")
              .font(.caption).foregroundStyle(entry.lost > 0 ? Color.orange : .secondary)
          }
        }
      }
    }
  }
}

/// What a recovery would bring back. Leaving without confirming changes nothing.
private struct RecoveryView: View {
  let project: String
  let commit: String
  let changed: () -> Void

  @Environment(Session.self) private var session
  @State private var screen = Screen<RecoveryPreview>()
  @State private var name = ""

  var body: some View {
    ScreenList(screen: screen, title: short(commit), reload: reload) { preview in
      Section("Commits the current branch does not reach") {
        if preview.commits.isEmpty { Text("None: nothing is lost here.").foregroundStyle(.secondary) }
        ForEach(preview.commits) { line in
          VStack(alignment: .leading) {
            Text(line.summary).lineLimit(2)
            Text("\(line.short) · \(line.author)").font(.caption).foregroundStyle(.secondary)
          }
        }
      }
      Section("Bring them back") {
        TextField("Branch name", text: $name).autocorrectionDisabled().textInputAutocapitalization(.never)
        Button("Create branch") {
          let name = name
          screen.pending = Pending(title: "Create \(name) at \(short(commit))? Your files and current branch stay.", label: "Create branch") {
            await screen.change(then: reload) {
              let request = MaintenanceRequest.recover(commit: commit, name: name, head: preview.head)
              let message = try await session.maintenance(request, of: project, as: MaintenanceMessage.self).message
              changed()
              return message
            }
          }
        }
        .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
      }
    }
  }

  private func reload() async {
    await screen.read(.recovery(commit: commit), of: project, through: session)
  }
}

/// A bisect that is started, continued or ended. It lives in the repository, so the computer can go on with it.
private struct BisectView: View {
  let project: String
  let changed: () -> Void

  @Environment(Session.self) private var session
  @State private var screen = Screen<BisectStatus>()
  @State private var bad = "HEAD"
  @State private var good = ""

  var body: some View {
    ScreenList(screen: screen, title: "Bisect", reload: reload) { bisect in
      if bisect.running {
        Section(bisect.found ? "Found" : "Testing") {
          if let current = bisect.current { Text(current).font(.body.monospaced()) }
          if let message = bisect.message { Text(message).font(.callout) }
        }
        Section {
          if !bisect.found {
            verdict("Good: it works here", .good, bisect)
            verdict("Bad: it has the problem", .bad, bisect)
            verdict("Skip: cannot be tested", .skip, bisect)
          }
          Button("End bisect", role: .destructive) {
            screen.pending = Pending(title: "End the bisect? Its verdicts are discarded.", label: "End bisect", destructive: true) {
              await change(.bisectReset(state: bisect.state))
            }
          }
        }
      } else {
        Section("Find the commit that brought a problem") {
          TextField("Commit with the problem", text: $bad).autocorrectionDisabled().textInputAutocapitalization(.never)
          TextField("Older commit without it", text: $good).autocorrectionDisabled().textInputAutocapitalization(.never)
          Button("Start") {
            let (bad, good) = (bad, good)
            screen.pending = Pending(title: "Start a bisect? Your computer's folder switches to other commits.", label: "Start bisect") {
              await change(.bisectStart(bad: bad, good: good, state: bisect.state))
            }
          }
          .disabled(bad.isEmpty || good.isEmpty)
        }
      }
    }
  }

  private func verdict(_ label: String, _ verdict: MaintenanceRequest.Verdict, _ bisect: BisectStatus) -> some View {
    Button(label) {
      screen.pending = Pending(
        title: "Record \(verdict.rawValue) for \(bisect.current ?? "this commit")? Another commit is checked out next.", label: "Record"
      ) {
        await change(.bisectMark(verdict, state: bisect.state))
      }
    }
  }

  private func reload() async {
    await screen.read(.bisect, of: project, through: session)
  }

  private func change(_ request: MaintenanceRequest) async {
    await screen.change(then: reload) {
      let after = try await session.maintenance(request, of: project, as: MaintenanceMessage.self)
      changed()
      return after.message
    }
  }
}

/// Submodules, LFS, signing and hooks, with what cannot be done from here and why.
private struct StatusView: View {
  let project: String
  let changed: () -> Void

  @Environment(Session.self) private var session
  @State private var screen = Screen<MaintenanceStatus>()

  var body: some View {
    ScreenList(screen: screen, title: "Status", reload: reload) { status in
      Section("Submodules") {
        ForEach(status.submodules) { module in
          VStack(alignment: .leading) {
            Text(module.path)
            Text("\(module.state.capitalized) · \(module.url)").font(.caption).foregroundStyle(.secondary).lineLimit(2)
          }
        }
        action("Update submodules", unavailable: status.submodulesUnavailable) {
          screen.pending = Pending(title: "Check out each submodule at its recorded commit on your computer?", label: "Update") {
            await run { .updateSubmodules(task: $0, state: status.state) }
          }
        }
      }
      Section("Git LFS") {
        if !status.lfs.patterns.isEmpty { Text(status.lfs.patterns.joined(separator: ", ")).font(.caption.monospaced()) }
        if !status.lfs.files.isEmpty { Text("\(status.lfs.files.count) files, \(status.lfs.missing) not downloaded") }
        ForEach(status.lfs.files.filter { !$0.downloaded }) { Text($0.path).font(.caption.monospaced()) }
        action("Download LFS files", unavailable: status.lfsUnavailable) {
          screen.pending = Pending(title: "Download the LFS files into the folder on your computer?", label: "Download") {
            await run { .lfsPull(task: $0, state: status.state) }
          }
        }
      }
      Section("Commit signing") {
        Text(status.signing.enabled ? "Commits are signed (\(status.signing.format))" : "Commits are not signed")
        Text(status.signing.key ? "A signing key is set on your computer." : "No signing key is set.").foregroundStyle(.secondary)
      }
      Section("Hooks") {
        if !status.trusted { Text("This project is not trusted, so its hooks do not run.").foregroundStyle(.secondary) }
        if status.hooks.isEmpty { Text("No hooks").foregroundStyle(.secondary) }
        ForEach(status.hooks) { hook in
          LabeledContent(hook.name, value: hook.runs ? "Runs" : hook.executable ? "Does not run" : "Off")
        }
      }
      Section("Only on your computer") {
        ForEach(status.onComputer, id: \.self) { Text($0).foregroundStyle(.secondary) }
      }
    }
  }

  /// A button, or why there is none.
  @ViewBuilder private func action(_ label: String, unavailable: String?, ask: @escaping () -> Void) -> some View {
    if let unavailable {
      Text(unavailable).font(.footnote).foregroundStyle(.secondary)
    }
    Button(label, action: ask).disabled(unavailable != nil || !session.supports(.gitTask))
  }

  private func reload() async {
    await screen.read(.status, of: project, through: session)
  }

  private func run(_ request: @escaping (String) -> MaintenanceRequest) async {
    await screen.change(then: reload) {
      let outcome = try await session.maintenanceTask(of: project, request)
      guard outcome.ok == true else {
        throw RemoteError.refused(outcome.message ?? "The computer no longer knows this task. Look at the repository before trying again.")
      }
      changed()
      return outcome.message
    }
  }
}

private struct HealthView: View {
  let project: String

  @Environment(Session.self) private var session
  @State private var screen = Screen<RepositoryHealth>()

  var body: some View {
    ScreenList(screen: screen, title: "Health", reload: { await screen.read(.health, of: project, through: session) }) { health in
      ForEach(health.findings, id: \.self) { finding in
        Label(finding.text, systemImage: finding.healthy ? "checkmark.circle" : "exclamationmark.triangle")
          .foregroundStyle(finding.healthy ? Color.primary : .orange)
      }
    }
  }
}
