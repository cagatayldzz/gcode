import RemoteCore
import SwiftUI

/// The parallel work of the computer: each conversation with the ones it opened, where they work and what waits for review.
/// It is read only while it is on screen and the app is in front.
struct TasksView: View {
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @Environment(\.dismiss) private var dismiss
  @State private var page: TaskPage?
  /// The revision of the newest page, which an unchanged answer is told by.
  @State private var revision: String?
  /// Older pages, loaded on demand and not asked for again by themselves.
  @State private var older: [TaskLine] = []
  @State private var cursor: String?
  @State private var problem: String?

  private var groups: [TaskGroup] { taskGroups((page?.threads ?? []) + older) }

  var body: some View {
    NavigationStack {
      List {
        if let problem {
          Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
        }
        if session.supports(.worktrees) {
          NavigationLink {
            WorktreesView()
          } label: {
            Label("Worktrees", systemImage: "square.on.square")
          }
        }
        ForEach(groups) { group in
          Section {
            row(group.root)
            ForEach(group.children) { child in
              row(child).padding(.leading)
            }
            if session.supports(.stop) && !group.children.isEmpty && !group.working.isEmpty {
              StopAllButton(lines: group.working, changed: load)
            }
          } footer: {
            if let cost = group.cost, !group.children.isEmpty {
              Text("Reported cost of the group: \(cost, format: .currency(code: "USD"))")
            }
          }
        }
        if cursor != nil {
          LoadButton(String(localized: "Load older")) { await loadOlder() }
        }
        if let limit = page?.limit {
          Text("At most \(limit) conversations opened by one assistant work at once. There is no token or cost budget.")
            .font(.footnote).foregroundStyle(.secondary)
        }
      }
      .overlay {
        if page == nil && problem == nil {
          ProgressView()
        } else if page != nil && groups.isEmpty {
          ContentUnavailableView("Nothing at work", systemImage: "person.2", description: Text("Nothing runs or waits for review."))
        }
      }
      .themedScreen()
      .navigationTitle("Parallel work")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
      }
      .failureAlert()
      .refreshable {
        (older, revision) = ([], nil)
        await load()
      }
    }
    // On the stack, not the list, so that a worker's screen over the list stays current too.
    .task(id: phase) {
      while phase == .active && !Task.isCancelled {
        await load()
        try? await Task.sleep(for: .seconds(3))
      }
    }
    .environment(\.closeTasks, { dismiss() })
  }

  private func row(_ line: TaskLine) -> some View {
    NavigationLink {
      TaskDetailView(line: line)
    } label: {
      VStack(alignment: .leading, spacing: 2) {
        ThreadRow(thread: line.summary)
        Text(facts(line)).font(.caption).foregroundStyle(.secondary).lineLimit(2)
      }
    }
  }

  private func facts(_ line: TaskLine) -> String {
    var facts = [line.summary.assistant]
    if let model = line.model { facts.append(model) }
    if line.workspace?.place == .worktree { facts.append(String(localized: "worktree \(line.workspace?.name ?? "")")) }
    if line.workspace?.place == .missing { facts.append(String(localized: "folder is gone")) }
    if let review = line.review { facts.append(review.branch) }
    if line.held { facts.append(String(localized: "held for the account's limit")) }
    return facts.joined(separator: " · ")
  }

  private func load() async {
    do {
      if let answer = try await session.read(.tasks(.list(before: nil)), as: TaskPage.self, known: revision) {
        (page, revision) = (answer.value, answer.revision)
        if older.isEmpty { cursor = answer.value.older }
      }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  private func loadOlder() async {
    guard let before = cursor else { return }
    do {
      guard let next = try await session.read(.tasks(.list(before: before)), as: TaskPage.self)?.value else { return }
      // Bounded, however long the list on the computer is.
      older = Array((older + next.threads).suffix(1_000))
      cursor = next.older
    } catch {
      problem = error.localizedDescription
    }
  }
}

/// Closes the sheet of parallel work from a screen deep inside it.
private struct CloseTasksKey: EnvironmentKey {
  static let defaultValue: @MainActor @Sendable () -> Void = {}
}

extension EnvironmentValues {
  fileprivate var closeTasks: @MainActor @Sendable () -> Void {
    get { self[CloseTasksKey.self] }
    set { self[CloseTasksKey.self] = newValue }
  }
}

/// Stops every listed conversation, each with a request of its own, so that one that fails does not keep the others running.
private struct StopAllButton: View {
  let lines: [TaskLine]
  let changed: () async -> Void

  @Environment(Session.self) private var session
  @State private var confirming = false
  @State private var stopping = false

  var body: some View {
    Button(lines.count == 1 ? "Stop" : "Stop all (\(lines.count))", systemImage: "stop.circle", role: .destructive) { confirming = true }
      .disabled(stopping)
      .confirmationDialog(lines.count == 1 ? "Stop this turn?" : "Stop \(lines.count) conversations?", isPresented: $confirming, titleVisibility: .visible) {
        Button("Stop", role: .destructive) { stop() }
      }
  }

  private func stop() {
    stopping = true
    Task {
      var failed = 0
      for line in lines where !(await session.perform(.stop(thread: line.id))) { failed += 1 }
      if failed > 0 { session.failure = String(localized: "\(failed) of \(lines.count) could not be stopped.") }
      await changed()
      stopping = false
    }
  }
}

/// One worker: what it is, where it works, and what can be done with it.
private struct TaskDetailView: View {
  let line: TaskLine

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.closeTasks) private var close

  var body: some View {
    List {
      Section {
        LabeledContent("Project", value: line.summary.project)
        LabeledContent("Assistant", value: line.summary.assistant)
        if let name = line.model { LabeledContent("Model", value: name) }
        if let workspace = line.workspace {
          LabeledContent("Works in", value: place(workspace))
        }
        if let cost = line.cost {
          LabeledContent("Reported cost") { Text(cost, format: .currency(code: "USD")) }
        }
        if let writers = line.writers, writers > 0 {
          Label("\(writers) more at work in the same folder: their changes are not isolated.", systemImage: "exclamationmark.triangle")
            .font(.footnote).foregroundStyle(.orange)
        }
      }
      Section {
        Button("Open conversation", systemImage: "bubble.left") {
          model.navigation.open(.thread(line.id))
          close()
        }
        if session.supports(.stop) && (line.summary.status == .working || line.summary.status == .approval) {
          StopAllButton(lines: [line], changed: {})
        }
      } footer: {
        Text("Answer requests and try a message again in the conversation. Pausing is not supported; stop ends the turn.")
      }
      if line.review != nil {
        if session.supports(.taskReview) {
          Section {
            NavigationLink("Review branch") { TaskReviewView(thread: line.id) }
          }
        } else {
          UnsupportedNote(String(localized: "show this review"))
        }
      }
      if session.supports(.work) {
        Section {
          NavigationLink("Review work") { WorkView(thread: line.id) }
        }
      } else if line.changed {
        UnsupportedNote(String(localized: "approve this work"))
      }
    }
    .themedScreen()
    .navigationTitle(line.summary.title.isEmpty ? String(localized: "New conversation") : line.summary.title)
    .navigationBarTitleDisplayMode(.inline)
  }

  private func place(_ workspace: TaskWorkspace) -> String {
    switch workspace.place {
    case .project: String(localized: "Project folder")
    case .worktree: String(localized: "Worktree \(workspace.name ?? "")")
    case .folder: workspace.name ?? String(localized: "Another folder")
    case .missing: String(localized: "A folder that is gone")
    }
  }
}

/// What the branch holds at one commit, and the merge of exactly that commit.
struct TaskReviewView: View {
  let thread: String

  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var review: TaskReview?
  @State private var revision: String?
  @State private var problem: String?
  @State private var confirming: String?
  @State private var sending = false

  var body: some View {
    List {
      if let problem {
        Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
      }
      if let review {
        content(review)
      } else if problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle("Review")
    .navigationBarTitleDisplayMode(.inline)
    .failureAlert()
    .refreshable { await load() }
    .task(id: phase) {
      // Asked again while on screen, so that a merge under way shows how it ended and a new commit is seen.
      while phase == .active && !Task.isCancelled {
        await load()
        try? await Task.sleep(for: .seconds(review?.merging == true ? 3 : 10))
      }
    }
    .confirmationDialog("Merge this pull request?", isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
      titleVisibility: .visible, presenting: confirming
    ) { commit in
      Button("Merge \(commit.prefix(10))", role: .destructive) { send(commit) }
    } message: { commit in
      Text("\(review?.branch ?? "") at \(commit.prefix(10)) goes into \(review?.base ?? "") on the hosting service.")
    }
  }

  @ViewBuilder
  private func content(_ review: TaskReview) -> some View {
    if review.done {
      Label("The work is merged.", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
    }
    if let failed = review.problem {
      Section("Last attempt failed") { Text(failed).font(.footnote) }
    }
    if let branch = review.branch {
      Section {
        LabeledContent("Branch", value: branch)
        LabeledContent("Into", value: review.base ?? "")
        if let number = review.pullRequest { LabeledContent("Pull request", value: "#\(number)") }
        if let commit = review.revision { LabeledContent("Commit") { Text(commit.prefix(10)).font(.body.monospaced()) } }
        LabeledContent("Commits", value: "\(review.commits)")
        if review.uncommitted > 0 { LabeledContent("Uncommitted files", value: "\(review.uncommitted)") }
      }
    }
    if !review.conflicts.isEmpty {
      Section("Conflicts with the base") {
        ForEach(review.conflicts, id: \.self) { Text($0).font(.footnote.monospaced()) }
      }
    }
    if !review.files.isEmpty {
      Section("Changed files") {
        ForEach(review.files) { file in
          NavigationLink {
            TaskPatchView(thread: thread, file: file.path, revision: review.revision)
          } label: {
            VStack(alignment: .leading) {
              Text(file.path).font(.footnote.monospaced())
              Text("+\(file.added) −\(file.removed)").font(.caption).foregroundStyle(.secondary)
            }
          }
        }
        if review.more {
          Text("More files changed. See them all on the computer.").font(.footnote).foregroundStyle(.secondary)
        }
      }
    }
    if review.merging {
      Label("The computer is working on the branch…", systemImage: "hourglass")
    } else if !session.supports(.taskMerge) {
      UnsupportedNote("merge")
    } else if let commit = review.mergeable {
      Button("Merge reviewed commit", systemImage: "arrow.triangle.merge") { confirming = commit }.disabled(sending)
    } else if !review.done, let reason = review.blocked {
      Text(reason).font(.footnote).foregroundStyle(.secondary)
    }
  }

  private func load() async {
    do {
      if let answer = try await session.read(.tasks(.review(thread: thread, file: nil)), as: TaskReview.self, known: revision) {
        // A confirmation shown for an earlier commit must not stand over a newer one.
        if answer.value.revision != review?.revision { confirming = nil }
        (review, revision) = (answer.value, answer.revision)
      }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  private func send(_ commit: String) {
    sending = true
    Task {
      // The computer answers once the merge is under way; how it ends is read with the review.
      await session.perform(.tasks(.merge(thread: thread, revision: commit)))
      await load()
      sending = false
    }
  }
}

/// The changes of one file as the branch makes them.
private struct TaskPatchView: View {
  let thread: String
  let file: String
  /// The commit of the list the file was picked from.
  let revision: String?

  @Environment(Session.self) private var session
  @State private var patch: TaskPatch?
  @State private var moved = false
  @State private var problem: String?

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 0) {
        if let problem {
          Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
        }
        if moved {
          Label("The branch changed since the list was read. Go back and review it again.", systemImage: "exclamationmark.triangle")
            .foregroundStyle(.orange)
        }
        if let patch {
          let lines = patch.text.split(separator: "\n", omittingEmptySubsequences: false)
          LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(lines.indices, id: \.self) { index in
              Text(String(lines[index]))
                .font(.caption.monospaced())
                .foregroundStyle(color(lines[index]))
                .frame(maxWidth: .infinity, alignment: .leading)
            }
          }
          if patch.truncated {
            Text("The rest is too long for the phone. Read it on the computer.").font(.footnote).foregroundStyle(.secondary)
          }
        } else if problem == nil {
          ProgressView()
        }
      }
      .padding(.horizontal)
    }
    .themedScreen()
    .navigationTitle(file)
    .navigationBarTitleDisplayMode(.inline)
    .task {
      do {
        let review = try await session.read(.tasks(.review(thread: thread, file: file)), as: TaskReview.self)?.value
        patch = review?.patch
        moved = review?.revision != revision
      } catch {
        if !Task.isCancelled { problem = error.localizedDescription }
      }
    }
  }

  private func color(_ line: Substring) -> Color {
    line.hasPrefix("+") ? .green : line.hasPrefix("-") ? .red : line.hasPrefix("@@") ? .secondary : .primary
  }
}

/// The linked worktrees of the project that is open. The app makes and removes none.
private struct WorktreesView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.closeTasks) private var close
  @State private var project = ""
  @State private var found: Worktrees?
  @State private var problem: String?
  @State private var starting: Start?

  private struct Start: Identifiable {
    let id: String
  }

  var body: some View {
    List {
      Picker("Project", selection: $project) {
        ForEach(session.overview?.projects ?? []) { Text($0.name).tag($0.path) }
      }
      if let problem {
        Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
      }
      ForEach(Array((found?.worktrees ?? []).enumerated()), id: \.offset) { _, worktree in
        VStack(alignment: .leading, spacing: 4) {
          Text(worktree.name ?? String(localized: "Worktree"))
          Text(facts(worktree)).font(.caption).foregroundStyle(.secondary)
          if let path = worktree.project, !worktree.missing, session.supports(.start) {
            Button("Start a conversation here", systemImage: "square.and.pencil") { starting = Start(id: path) }
              .buttonStyle(.borderless)
          }
        }
      }
      if found?.worktrees.isEmpty == true {
        Text("This project has no linked worktrees.").foregroundStyle(.secondary)
      }
      if found?.more == true {
        Text("More worktrees are on the computer.").font(.footnote).foregroundStyle(.secondary)
      }
      Text("Worktrees are made and removed outside the app. To start work in one, open it as a project on the computer.")
        .font(.footnote).foregroundStyle(.secondary)
    }
    .themedScreen()
    .navigationTitle("Worktrees")
    .navigationBarTitleDisplayMode(.inline)
    .onAppear {
      if project.isEmpty { project = model.navigation.project ?? session.overview?.projects.first?.path ?? "" }
    }
    .task(id: project) {
      (found, problem) = (nil, nil)
      guard !project.isEmpty else { return }
      do {
        found = try await session.read(.tasks(.worktrees(project: project)), as: Worktrees.self)?.value
      } catch {
        if !Task.isCancelled { problem = error.localizedDescription }
      }
    }
    .sheet(item: $starting) { start in
      NewThreadView(preselected: start.id) { thread in
        model.navigation.open(.thread(thread))
        close()
      }
    }
  }

  private func facts(_ worktree: Worktree) -> String {
    if worktree.missing { return String(localized: "Its folder is gone") }
    var facts = [worktree.branch ?? String(localized: "no branch")]
    facts.append(worktree.changed.map { $0 == 0 ? String(localized: "clean") : String(localized: "\($0) changed files") } ?? String(localized: "changes unknown"))
    if worktree.locked { facts.append("locked") }
    return facts.joined(separator: " · ")
  }
}
