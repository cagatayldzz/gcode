import RemoteCore
import SwiftUI

/// Opens the history and branches of a project from its Git tab. Left out when the computer cannot serve them.
struct RepositoryButton: ViewModifier {
  let project: String?

  @Environment(Session.self) private var session
  /// The project that is shown; kept apart so that switching projects underneath changes nothing on the sheet.
  @State private var shown: Shown?

  private struct Shown: Identifiable { let id: String }

  func body(content: Content) -> some View {
    content
      .toolbar {
        if let project, session.supports(.repository) {
          ToolbarItem(placement: .secondaryAction) {
            Button("History and branches", systemImage: "clock.arrow.circlepath") { shown = Shown(id: project) }
          }
        }
      }
      .sheet(item: $shown) { RepositoryView(project: $0.id) }
  }
}

private extension Session {
  /// Asks about a repository; a change goes the same way and is done once on the computer.
  func repository<Value: Decodable & Sendable>(_ request: RepositoryRequest, as type: Value.Type) async throws -> Value {
    guard let answer = try await read(.repository(request), as: type) else { throw RemoteError.garbled }
    return answer.value
  }
}

/// The history and the branches of a project, with whatever stopped on conflicts above them.
struct RepositoryView: View {
  let project: String

  private enum Area: Hashable { case history, branches }

  @Environment(\.dismiss) private var dismiss
  @Environment(Session.self) private var session
  @State private var area = Area.history
  @State private var operation: RepositoryOperation?
  /// Raised after a change, so that the lists are read again.
  @State private var generation = 0

  var body: some View {
    NavigationStack {
      VStack(spacing: 0) {
        if let operation, !operation.idle {
          NavigationLink {
            OperationView(project: project) { changed() }
          } label: {
            Label("\(operation.label) in progress · \(operation.files.count) conflicts", systemImage: "exclamationmark.triangle")
              .frame(maxWidth: .infinity)
          }
          .buttonStyle(.bordered).tint(.orange).padding(.horizontal)
        }
        Picker("Show", selection: $area) {
          Text("History").tag(Area.history)
          Text("Branches").tag(Area.branches)
        }
        .pickerStyle(.segmented).padding()
        switch area {
        case .history: HistoryList(project: project).id(generation)
        case .branches: BranchesView(project: project) { changed() }.id(generation)
        }
      }
      .themedScreen()
      .navigationTitle("Repository")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
        if session.supports(.maintenance) {
          ToolbarItem(placement: .topBarTrailing) {
            NavigationLink {
              MaintenanceView(project: project) { changed() }
            } label: {
              Label("Maintenance and recovery", systemImage: "wrench.and.screwdriver")
            }
          }
        }
      }
      .task(id: generation) { await read() }
    }
  }

  private func changed() {
    generation += 1
  }

  private func read() async {
    operation = try? await session.repository(.operation(project: project), as: RepositoryOperation.self)
  }
}

/// The commit graph in pages, searched or narrowed to the bookmarked commits.
private struct HistoryList: View {
  let project: String

  @Environment(Session.self) private var session
  @State private var rows: [CommitLine] = []
  @State private var stamp = ""
  @State private var more = false
  @State private var bookmarked = false
  @State private var query = ""
  @State private var content = false
  @State private var found: [CommitLine]?
  @State private var loading = false
  @State private var problem: String?

  var body: some View {
    List {
      if let problem { Text(problem).foregroundStyle(.orange) }
      if let found {
        Section(found.isEmpty ? "No commits found" : "Found") {
          ForEach(found) { commit in link(commit, lanes: 0) }
        }
      } else {
        Toggle("Bookmarked only", isOn: $bookmarked)
        let lanes = min(rows.map(\.lanes).max() ?? 1, 8)
        ForEach(rows) { commit in link(commit, lanes: bookmarked ? 0 : lanes) }
        if more { Button("Load more") { Task { await load(from: rows.count) } }.disabled(loading) }
        if rows.isEmpty && !loading { Text("No commits").foregroundStyle(.secondary) }
      }
    }
    .listStyle(.plain)
    .environment(\.defaultMinListRowHeight, 44)
    .searchable(text: $query, prompt: content ? "Changed text" : "Commit message")
    .searchScopes($content) {
      Text("Messages").tag(false)
      Text("Changes").tag(true)
    }
    .onSubmit(of: .search) { Task { await search() } }
    .onChange(of: query) { if query.isEmpty { found = nil } }
    .refreshable { await load(from: 0) }
    .task(id: bookmarked) { await load(from: 0) }
  }

  private func link(_ commit: CommitLine, lanes: Int) -> some View {
    NavigationLink {
      CommitView(project: project, id: commit.id) { marked in mark(commit.id, marked) }
    } label: {
      HStack(spacing: 8) {
        if lanes > 0 { LaneDrawing(commit: commit, lanes: lanes) }
        VStack(alignment: .leading, spacing: 2) {
          HStack(spacing: 4) {
            if commit.bookmarked == true { Image(systemName: "star.fill").foregroundStyle(.yellow).accessibilityLabel("Bookmarked") }
            Text(commit.summary).lineLimit(1)
          }
          if let refs = commit.refs, !refs.isEmpty {
            Text(refs.joined(separator: " · ")).font(.caption.bold()).foregroundStyle(.tint).lineLimit(1)
          }
          Text("\(commit.short) · \(commit.author) · \(commitDate(commit.time))").font(.caption).foregroundStyle(.secondary).lineLimit(1)
        }
      }
    }
    .listRowInsets(EdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 12))
  }

  private func mark(_ id: String, _ marked: Bool) {
    if let index = rows.firstIndex(where: { $0.id == id }) { rows[index].bookmarked = marked }
    if let index = found?.firstIndex(where: { $0.id == id }) { found?[index].bookmarked = marked }
  }

  private func load(from offset: Int) async {
    loading = true
    defer { loading = false }
    do {
      let only = bookmarked
      var page = try await session.repository(.graph(project: project, offset: offset, bookmarked: only), as: GraphPage.self)
      // The references moved between two pages, so their lanes do not join: start over.
      var start = offset
      if offset > 0 && page.stamp != stamp {
        page = try await session.repository(.graph(project: project, offset: 0, bookmarked: only), as: GraphPage.self)
        start = 0
      }
      // The switch was flipped while the computer answered.
      guard only == bookmarked else { return }
      rows = start == 0 ? page.rows : rows + page.rows
      (stamp, more, problem) = (page.stamp, page.more, nil)
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  private func search() async {
    do {
      found = try await session.repository(.search(project: project, query: query, content: content), as: FoundCommits.self).commits
      problem = nil
    } catch {
      problem = error.localizedDescription
    }
  }
}

func commitDate(_ time: Int) -> String {
  Date(timeIntervalSince1970: TimeInterval(time)).formatted(date: .abbreviated, time: .omitted)
}

/// The lanes of one row of the graph.
private struct LaneDrawing: View {
  let commit: CommitLine
  let lanes: Int

  private static let step: CGFloat = 12
  private static let colors: [Color] = [.blue, .orange, .green, .purple, .pink, .teal]

  var body: some View {
    Canvas { context, size in
      let middle = size.height / 2
      let x = { (lane: Int) in Self.step * (CGFloat(min(lane, lanes - 1)) + 0.5) }
      for edge in commit.edges ?? [] where edge.count == 3 {
        let upper = edge[2] == 1
        var path = Path()
        path.move(to: CGPoint(x: x(edge[0]), y: upper ? 0 : middle))
        path.addLine(to: CGPoint(x: x(edge[1]), y: upper ? middle : size.height))
        context.stroke(path, with: .color(Self.colors[(upper ? edge[0] : edge[1]) % Self.colors.count]), lineWidth: 2)
      }
      let lane = commit.lane ?? 0
      context.fill(
        Path(ellipseIn: CGRect(x: x(lane) - 4, y: middle - 4, width: 8, height: 8)),
        with: .color(Self.colors[lane % Self.colors.count]))
    }
    .frame(width: Self.step * CGFloat(lanes))
    .accessibilityHidden(true)
  }
}

/// A change of history that waits to be agreed to.
private struct HistoryChange {
  let title: String
  let button: String
  let request: RepositoryRequest
  var destructive = false
}

extension RepositoryRequest.ResetMode {
  fileprivate var title: String {
    switch self {
    case .soft: String(localized: "Soft: keep changes staged")
    case .mixed: String(localized: "Mixed: keep changes in files")
    case .hard: String(localized: "Hard: discard everything")
    }
  }

  fileprivate func warning(_ branch: String) -> String {
    switch self {
    case .soft: String(localized: "Move \(branch) here and keep the later changes staged?")
    case .mixed: String(localized: "Move \(branch) here and keep the later changes in the files?")
    case .hard: String(localized: "Move \(branch) here and discard later commits and every uncommitted change? This cannot be undone for uncommitted work.")
    }
  }
}

/// One commit: its message and the files it changed.
private struct CommitView: View {
  let project: String
  let id: String
  let marked: (Bool) -> Void

  @Environment(Session.self) private var session
  @State private var commit: CommitDescription?
  @State private var bookmarked = false
  @State private var problem: String?
  /// The branches, which say what a change of history starts from.
  @State private var list: BranchList?
  @State private var proposed: HistoryChange?
  @State private var amending = false
  @State private var summary = ""
  @State private var message = ""
  @State private var notice: String?

  var body: some View {
    List {
      if let problem { Text(problem).foregroundStyle(.orange) }
      if let notice { Text(notice).foregroundStyle(.secondary) }
      if let commit {
        Section {
          Text(commit.summary).font(.headline)
          if !commit.body.isEmpty { Text(commit.body).font(.callout) }
          Text("\(commit.author) · \(commitDate(commit.time))").font(.caption).foregroundStyle(.secondary)
          Text(commit.id).font(.caption.monospaced()).textSelection(.enabled)
        }
        Section("\(commit.files.count) files · +\(commit.additions) −\(commit.deletions)") {
          ForEach(commit.files) { file in
            HStack {
              Text(file.kind).font(.body.monospaced().bold())
              Text(file.path).lineLimit(2).truncationMode(.head)
            }
          }
          if commit.truncated { Text("More files are on your computer.").foregroundStyle(.secondary) }
        }
      } else if problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle(String(id.prefix(7)))
    .toolbar {
      Button(bookmarked ? "Remove bookmark" : "Bookmark", systemImage: bookmarked ? "star.fill" : "star") {
        Task { await bookmark() }
      }
      .disabled(commit == nil)
      if session.supports(.historyEdit), let commit, let current = list?.current, let head = list?.head {
        historyMenu(commit, current: current, head: head)
      }
    }
    .confirmationDialog(
      proposed?.title ?? "", isPresented: Binding(get: { proposed != nil }, set: { if !$0 { proposed = nil } }),
      titleVisibility: .visible, presenting: proposed
    ) { change in
      Button(change.button, role: change.destructive ? .destructive : nil) { Task { await run(change) } }
    }
    .alert("Edit the last commit's message", isPresented: $amending) {
      TextField("Summary", text: $summary)
      TextField("Description", text: $message)
      Button("Save") {
        let request = RepositoryRequest.amend(project: project, commit: id, summary: summary, description: message)
        Task { await run(HistoryChange(title: "", button: "", request: request)) }
      }
      Button("Cancel", role: .cancel) {}
    }
    .task {
      await read()
      list = try? await session.repository(.branches(project: project), as: BranchList.self)
    }
  }

  private func historyMenu(_ commit: CommitDescription, current: String, head: String) -> some View {
    Menu("Change history", systemImage: "ellipsis.circle") {
      Button("Revert this commit", systemImage: "arrow.uturn.backward") {
        proposed = HistoryChange(
          title: String(localized: "Add a commit to \(current) that undoes this one?"), button: String(localized: "Revert"),
          request: .revert(project: project, commit: id, current: current, head: head))
      }
      Menu("Cherry-pick to", systemImage: "arrow.right.doc.on.clipboard") {
        ForEach(list?.branches.filter { $0.remote == nil && $0.name != current } ?? []) { branch in
          Button(branch.name) {
            proposed = HistoryChange(
              title: String(localized: "Switch to \(branch.name) and copy this commit there?"), button: String(localized: "Cherry-pick"),
              request: .cherryPick(project: project, commit: id, branch: branch.name, current: current, head: head))
          }
        }
      }
      Menu("Reset \(current) here", systemImage: "arrow.counterclockwise") {
        ForEach(RepositoryRequest.ResetMode.allCases, id: \.self) { mode in
          Button(mode.title, role: mode == .hard ? .destructive : nil) {
            proposed = HistoryChange(
              title: mode.warning(current), button: String(localized: "Reset"),
              request: .reset(project: project, commit: id, mode: mode, current: current, head: head), destructive: mode == .hard)
          }
        }
      }
      if commit.id == head {
        Button("Edit message…", systemImage: "pencil") {
          (summary, message) = (commit.summary, commit.body)
          amending = true
        }
        Button("Undo this commit", systemImage: "arrow.uturn.left") {
          proposed = HistoryChange(
            title: String(localized: "Take back the last commit and keep its changes?"), button: String(localized: "Undo commit"),
            request: .undoCommit(project: project, commit: id))
        }
      }
    }
  }

  private func run(_ change: HistoryChange) async {
    do {
      list = try await session.repository(change.request, as: BranchList.self)
      (notice, problem) = (String(localized: "Done."), nil)
    } catch {
      problem = error.localizedDescription
    }
  }

  private func read() async {
    do {
      let read = try await session.repository(.commit(project: project, id: id), as: CommitDescription.self)
      (commit, bookmarked, problem) = (read, read.bookmarked, nil)
    } catch {
      problem = error.localizedDescription
    }
  }

  private func bookmark() async {
    let wanted = !bookmarked
    do {
      _ = try await session.repository(.bookmark(project: project, commit: id, bookmarked: wanted), as: Nothing.self)
      bookmarked = wanted
      marked(wanted)
    } catch {
      problem = error.localizedDescription
    }
  }
}

/// The branches, with switching, a new branch and comparing.
private struct BranchesView: View {
  let project: String
  let changed: () -> Void

  @Environment(Session.self) private var session
  @State private var list: BranchList?
  @State private var problem: String?
  @State private var picked: BranchList.Branch?
  @State private var switching: BranchList.Branch?
  @State private var comparing: BranchList.Branch?
  @State private var naming = false
  @State private var name = ""
  @State private var renaming: BranchList.Branch?
  @State private var deleting: BranchList.Branch?
  @State private var busy = false

  var body: some View {
    dialogs
      .alert("New branch", isPresented: $naming) {
        TextField("Name", text: $name).autocorrectionDisabled().textInputAutocapitalization(.never)
        Button("Create") { Task { await create(.bring) } }
        if list?.dirty == true { Button("Create, leaving changes here") { Task { await create(.leave) } } }
        Button("Cancel", role: .cancel) {}
      } message: {
        Text("It starts at the current commit and is switched to.")
      }
      .navigationDestination(item: $comparing) { branch in
        CompareView(project: project, branch: branch, changed: changed)
      }
  }

  private var dialogs: some View {
    branchList
      .confirmationDialog(picked?.name ?? "", isPresented: present($picked), titleVisibility: .visible, presenting: picked) { branch in
        Button("Switch to it") {
          if list?.dirty == true { switching = branch } else { Task { await move(to: branch, carry: nil) } }
        }
        Button("Compare with current") { comparing = branch }
        if branch.remote == nil && session.supports(.historyEdit) {
          Button("Rename…") {
            name = branch.name
            renaming = branch
          }
          Button("Delete…", role: .destructive) { deleting = branch }
        }
      }
      .alert("Rename branch", isPresented: present($renaming), presenting: renaming) { branch in
        TextField("Name", text: $name).autocorrectionDisabled().textInputAutocapitalization(.never)
        Button("Rename") { Task { await change(.renameBranch(project: project, name: branch.name, to: name)) } }
        Button("Cancel", role: .cancel) {}
      }
      .confirmationDialog(
        "Delete this branch? Commits only it has are no longer on any branch.", isPresented: present($deleting),
        titleVisibility: .visible, presenting: deleting
      ) { branch in
        Button("Delete \(branch.name)", role: .destructive) {
          Task { await change(.deleteBranch(project: project, name: branch.name)) }
        }
      }
      .confirmationDialog(
        "Uncommitted changes", isPresented: present($switching), titleVisibility: .visible, presenting: switching
      ) { branch in
        Button("Leave them on \(list?.current ?? String(localized: "this branch"))") { Task { await move(to: branch, carry: .leave) } }
        Button("Bring them to \(branch.name)") { Task { await move(to: branch, carry: .bring) } }
      }
  }

  private var branchList: some View {
    List {
      if let problem { Text(problem).foregroundStyle(.orange) }
      if let list {
        Section {
          Button("New branch…", systemImage: "plus") {
            name = ""
            naming = true
          }
          if list.dirty { Text("There are uncommitted changes.").font(.footnote).foregroundStyle(.secondary) }
        }
        Section("Branches") {
          ForEach(list.branches) { branch in row(branch, current: list.current) }
        }
      } else if problem == nil {
        ProgressView()
      }
    }
    .disabled(busy)
    .refreshable { await read() }
    .task { await read() }
  }

  /// The current branch has nothing to switch to or compare with.
  private func row(_ branch: BranchList.Branch, current: String?) -> some View {
    Button {
      if branch.name != current || branch.remote != nil { picked = branch }
    } label: {
      HStack {
        VStack(alignment: .leading) {
          Text(branch.name)
          if let note = note(branch) { Text(note).font(.caption).foregroundStyle(.secondary) }
        }
        Spacer()
        if branch.name == current { Image(systemName: "checkmark").accessibilityLabel("Current branch") }
      }
    }
    .tint(.primary)
  }

  private func note(_ branch: BranchList.Branch) -> String? {
    let notes = [
      branch.remote.map { String(localized: "Only on \($0)") }, branch.default ? String(localized: "Default") : nil, branch.gone ? String(localized: "Removed on the remote") : nil,
      branch.time.map(commitDate),
    ].compactMap { $0 }
    return notes.isEmpty ? nil : notes.joined(separator: " · ")
  }

  private func present<Item>(_ item: Binding<Item?>) -> Binding<Bool> {
    Binding(get: { item.wrappedValue != nil }, set: { if !$0 { item.wrappedValue = nil } })
  }

  private func read() async {
    do {
      list = try await session.repository(.branches(project: project), as: BranchList.self)
      problem = nil
    } catch {
      problem = error.localizedDescription
    }
  }

  private func move(to branch: BranchList.Branch, carry: RepositoryRequest.Carry?) async {
    await change(.switchBranch(project: project, name: branch.name, current: list?.current ?? "", carry: carry))
  }

  private func create(_ carry: RepositoryRequest.Carry) async {
    await change(.create(project: project, name: name, carry: carry))
  }

  private func change(_ request: RepositoryRequest) async {
    busy = true
    defer { busy = false }
    do {
      list = try await session.repository(request, as: BranchList.self)
      problem = nil
      changed()
    } catch {
      let reason = error.localizedDescription
      // A change can fail partway, for one when the changes brought along conflict: show what is there now.
      await read()
      problem = reason
    }
  }
}

/// The current branch against another, with the files a merge would conflict in, and merging or rebasing.
private struct CompareView: View {
  let project: String
  let branch: BranchList.Branch
  let changed: () -> Void

  private enum Action { case merge, rebase }

  @Environment(Session.self) private var session
  @State private var comparison: BranchComparison?
  @State private var problem: String?
  @State private var confirming: Action?
  @State private var busy = false
  @State private var stopped = false
  @State private var done: String?

  var body: some View {
    List {
      if let problem { Text(problem).foregroundStyle(.orange) }
      if let done { Label(done, systemImage: "checkmark.circle") }
      if stopped {
        NavigationLink("Resolve the conflicts") { OperationView(project: project, changed: changed) }
      }
      if let comparison {
        Section("\(comparison.current ?? String(localized: "Current")) and \(branch.name)") {
          Text("\(comparison.ahead) commits only here, \(comparison.behind) only there")
          if comparison.conflicts.isEmpty {
            Label("A merge would not conflict", systemImage: "checkmark")
          } else {
            Label("A merge would conflict in \(comparison.conflicts.count) files", systemImage: "exclamationmark.triangle")
              .foregroundStyle(.orange)
            ForEach(comparison.conflicts, id: \.self) { Text($0).font(.caption.monospaced()) }
          }
        }
        Section {
          Button("Merge into \(comparison.current ?? String(localized: "current"))") { confirming = .merge }.disabled(comparison.behind == 0)
          Button("Rebase \(comparison.current ?? String(localized: "current")) onto \(branch.name)") { confirming = .rebase }.disabled(comparison.behind == 0)
        }
        commits(String(localized: "Only on \(branch.name)"), comparison.behindCommits)
        commits(String(localized: "Only on \(comparison.current ?? String(localized: "current"))"), comparison.aheadCommits)
      } else if problem == nil {
        ProgressView()
      }
    }
    .disabled(busy)
    .themedScreen()
    .navigationTitle("Compare")
    .task { await read() }
    .confirmationDialog(
      "This changes the repository on your computer.",
      isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }), titleVisibility: .visible,
      presenting: confirming
    ) { action in
      Button(action == .merge ? "Merge" : "Rebase") { Task { await run(action) } }
    }
  }

  @ViewBuilder private func commits(_ title: String, _ commits: [CommitLine]) -> some View {
    if !commits.isEmpty {
      Section(title) {
        ForEach(commits) { commit in
          VStack(alignment: .leading) {
            Text(commit.summary).lineLimit(1)
            Text("\(commit.short) · \(commit.author)").font(.caption).foregroundStyle(.secondary)
          }
        }
      }
    }
  }

  private func read() async {
    do {
      comparison = try await session.repository(
        .compare(project: project, branch: branch.name, remote: branch.remote), as: BranchComparison.self)
      problem = nil
    } catch {
      problem = error.localizedDescription
    }
  }

  private func run(_ action: Action) async {
    guard let comparison else { return }
    busy = true
    defer { busy = false }
    let side = RepositoryRequest.Compared(
      branch: branch.name, remote: branch.remote, current: comparison.current ?? "", head: comparison.head, target: comparison.target)
    do {
      let state = try await session.repository(
        action == .merge ? .merge(project: project, compared: side) : .rebase(project: project, compared: side),
        as: RepositoryOperation.self)
      stopped = !state.idle
      done = state.idle ? (action == .merge ? String(localized: "Merged") : String(localized: "Rebased")) : nil
      problem = nil
      await read()
      changed()
    } catch {
      let reason = error.localizedDescription
      await read()
      problem = reason
    }
  }
}

/// What stopped, its conflicted files, and continuing, skipping or aborting it.
private struct OperationView: View {
  let project: String
  let changed: () -> Void

  @Environment(Session.self) private var session
  @State private var state: RepositoryOperation?
  @State private var problem: String?
  @State private var confirming: RepositoryRequest.OperationStep?
  @State private var busy = false

  var body: some View {
    List {
      if let problem { Text(problem).foregroundStyle(.orange) }
      if let state {
        if state.idle {
          Label("No operation is in progress.", systemImage: "checkmark.circle")
        } else {
          Section("\(state.label) on \(state.branch)") {
            if state.files.isEmpty { Text("No conflicts are left.").foregroundStyle(.secondary) }
            ForEach(state.files) { file in
              NavigationLink(file.path) { ConflictView(project: project, path: file.path) }
            }
          }
          Section {
            if state.resumable {
              Button("Continue") { confirming = .continue }.disabled(!state.files.isEmpty)
              if state.skippable { Button("Skip this commit", role: .destructive) { confirming = .skip } }
              Button("Abort \(state.label.lowercased())", role: .destructive) { confirming = .abort }
            } else {
              Text("Finish this on your computer.")
            }
          }
        }
      } else if problem == nil {
        ProgressView()
      }
    }
    .disabled(busy)
    .themedScreen()
    .navigationTitle("Conflicts")
    .refreshable { await read() }
    // Read again on coming back from a file.
    .onAppear { Task { await read() } }
    .confirmationDialog(
      "This changes the repository on your computer.",
      isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }), titleVisibility: .visible,
      presenting: confirming
    ) { step in
      Button(stepTitle(step), role: step == .continue ? nil : .destructive) { Task { await run(step) } }
    }
  }

  private func read() async {
    do {
      state = try await session.repository(.operation(project: project), as: RepositoryOperation.self)
      problem = nil
    } catch {
      problem = error.localizedDescription
    }
  }

  private func run(_ step: RepositoryRequest.OperationStep) async {
    guard let token = state?.token else { return }
    busy = true
    defer { busy = false }
    do {
      state = try await session.repository(.step(project: project, token: token, step: step), as: RepositoryOperation.self)
      problem = nil
      changed()
    } catch {
      let reason = error.localizedDescription
      await read()
      problem = reason
    }
  }
}

/// Base, ours and theirs of one file beside the result that is edited.
private struct ConflictView: View {
  let project: String
  let path: String

  private enum Side: Hashable { case base, ours, theirs, result }

  @Environment(\.dismiss) private var dismiss
  @Environment(Session.self) private var session
  @State private var file: ConflictedFile?
  @State private var names = (String(localized: "Ours"), String(localized: "Theirs"))
  @State private var side = Side.result
  @State private var result = ""
  @State private var editor: CodeEditorView?
  @State private var problem: String?
  @State private var busy = false

  var body: some View {
    VStack(spacing: 0) {
      if let problem { Text(problem).font(.footnote).foregroundStyle(.orange).padding(.horizontal) }
      if let file {
        Picker("Version", selection: $side) {
          Text("Base").tag(Side.base)
          Text(names.0).tag(Side.ours)
          Text(names.1).tag(Side.theirs)
          Text("Result").tag(Side.result)
        }
        .pickerStyle(.segmented).padding()
        switch side {
        case .base: version(file.base, exists: file.base != nil)
        case .ours: version(file.ours, exists: file.oursExists)
        case .theirs: version(file.theirs, exists: file.theirsExists)
        case .result:
          if file.editable, let editor {
            CodeText(view: editor, text: result, replaced: 0, editable: !busy, undoable: false)
          } else {
            ContentUnavailableView("Not editable here", systemImage: "doc", description: Text("Take one of the sides."))
          }
        }
        VStack {
          HStack {
            Button(file.oursExists ? "Take \(names.0.lowercased())" : "Delete, as \(names.0.lowercased())") {
              Task { await resolve(.ours) }
            }
            Button(file.theirsExists ? "Take \(names.1.lowercased())" : "Delete, as \(names.1.lowercased())") {
              Task { await resolve(.theirs) }
            }
          }
          .buttonStyle(.bordered)
          if file.editable {
            Button("Mark result resolved") { Task { await resolve(.text(result)) } }
              .buttonStyle(.borderedProminent)
              .disabled(ConflictedFile.hasMarkers(result))
          }
        }
        .disabled(busy).padding()
      } else if problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle(path)
    .navigationBarTitleDisplayMode(.inline)
    .task { await read() }
  }

  @ViewBuilder private func version(_ text: String?, exists: Bool) -> some View {
    if let text {
      ScrollView([.horizontal, .vertical]) {
        Text(text).font(.footnote.monospaced()).textSelection(.enabled).padding()
          .frame(maxWidth: .infinity, alignment: .leading)
      }
      .frame(maxHeight: .infinity)
    } else {
      ContentUnavailableView(exists ? "Not shown here" : "No file on this side", systemImage: "doc")
    }
  }

  /// Reads the file once; reading again would replace what was typed.
  private func read() async {
    guard file == nil else { return }
    do {
      let operation = try await session.repository(.operation(project: project), as: RepositoryOperation.self)
      let read = try await session.repository(.conflict(project: project, path: path), as: ConflictedFile.self)
      names = (operation.oursName, operation.theirsName)
      result = read.result ?? ""
      let view = CodeEditorView(file: path)
      view.changed = { result = $0 }
      editor = view
      file = read
    } catch {
      problem = error.localizedDescription
    }
  }

  private func resolve(_ choice: RepositoryRequest.Resolution) async {
    guard let file else { return }
    busy = true
    defer { busy = false }
    do {
      _ = try await session.repository(
        .resolve(project: project, path: path, token: file.token, revision: file.revision, choice: choice),
        as: RepositoryOperation.self)
      dismiss()
    } catch {
      problem = error.localizedDescription
    }
  }
}

/// The button that moves an operation in progress on.
private func stepTitle(_ step: RepositoryRequest.OperationStep) -> String {
  switch step {
  case .continue: String(localized: "Continue")
  case .skip: String(localized: "Skip")
  case .abort: String(localized: "Abort")
  }
}
