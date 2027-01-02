import RemoteCore
import SwiftUI

/// The work of one conversation: what approving would publish, approving it, putting files back and discarding it.
struct WorkSheet: View {
  let thread: String

  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      WorkView(thread: thread)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("Done") { dismiss() }
          }
        }
    }
    .failureAlert()
  }
}

/// What waits for approval. The approval commits, pushes and opens the pull request; merging is a screen and a confirmation of
/// its own.
struct WorkView: View {
  let thread: String

  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var review: WorkReview?
  @State private var revision: String?
  @State private var problem: String?
  /// The name of the branch to make, for a conversation that has none.
  @State private var name = ""
  /// The name the review on screen was read with.
  @State private var reviewedName: String?
  @State private var chosen: Set<String> = []
  /// The files listed before, so that asking again keeps what the user ticked.
  @State private var offered: Set<String> = []
  /// The revision that the open confirmation is about.
  @State private var confirming: String?
  @State private var sending = false

  private var branchName: String? {
    let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.isEmpty ? nil : trimmed
  }

  private struct Look: Equatable {
    let phase: ScenePhase
    let name: String?
  }

  var body: some View {
    List {
      if !session.supports(.work) {
        UnsupportedNote(String(localized: "review this work"))
      }
      if let problem {
        Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
      }
      if let review {
        content(review)
      } else if problem == nil && session.supports(.work) {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle("Review work")
    .navigationBarTitleDisplayMode(.inline)
    .refreshable { await load() }
    .task(id: Look(phase: phase, name: branchName)) {
      // A name is read once typing pauses.
      if branchName != nil { try? await Task.sleep(for: .milliseconds(500)) }
      while phase == .active && session.supports(.work) && !Task.isCancelled {
        await load()
        try? await Task.sleep(for: .seconds(review?.busy == true ? 3 : 10))
      }
    }
    .confirmationDialog(
      "Approve this work?", isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
      titleVisibility: .visible, presenting: confirming
    ) { _ in
      Button(review.map(actionTitle) ?? String(localized: "Approve")) { send() }
    } message: { _ in
      Text("\(review?.branch ?? "") into \(review?.base ?? ""). Nothing is merged.")
    }
  }

  @ViewBuilder
  private func content(_ review: WorkReview) -> some View {
    if review.done {
      Label("The work is merged.", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
    }
    if let failed = review.problem {
      Section("Last attempt failed") {
        Text(failed).font(.footnote)
        Text("What is shown below is what is left to do.").font(.footnote).foregroundStyle(.secondary)
      }
    }
    if let blocked = review.blocked {
      Label(blocked, systemImage: "lock").font(.footnote).foregroundStyle(.orange)
    }
    Section {
      if review.needsBranch {
        TextField("New branch name", text: $name)
          .textInputAutocapitalization(.never)
          .autocorrectionDisabled()
          .font(.body.monospaced())
      } else if let branch = review.branch {
        LabeledContent("Branch", value: branch)
      }
      if let base = review.base { LabeledContent("Into", value: base) }
      if review.commits > 0 { LabeledContent("Commits to push", value: "\(review.commits)") }
      if review.pushed { LabeledContent("Pushed", value: String(localized: "Yes")) }
      if let number = review.pullRequest { LabeledContent("Pull request", value: "#\(number)") }
    }
    if !review.files.isEmpty {
      Section("Changes to commit") {
        ForEach(review.files) { file in
          row(file, review)
        }
      }
    }
    if !review.committed.isEmpty {
      Section("Already committed") {
        ForEach(review.committed) { file in
          VStack(alignment: .leading) {
            Text(file.path).font(.footnote.monospaced())
            Text("+\(file.added) −\(file.removed)").font(.caption).foregroundStyle(.secondary)
          }
        }
        if session.supports(.taskReview) && review.next != .merge {
          NavigationLink("Read the committed changes") { TaskReviewView(thread: thread) }
        }
      }
    }
    action(review)
    if !review.points.isEmpty {
      Section("Restore files to before a message") {
        ForEach(review.points) { point in
          NavigationLink {
            RestoreView(thread: thread, at: point.at)
          } label: {
            VStack(alignment: .leading) {
              Text(point.text).lineLimit(2)
              Text("\(point.files) files changed since").font(.caption).foregroundStyle(.secondary)
            }
          }
        }
      }
    }
    if review.branch != nil || !review.files.isEmpty || !review.points.isEmpty {
      Section {
        NavigationLink {
          DiscardView(thread: thread)
        } label: {
          Label("Discard work", systemImage: "trash").foregroundStyle(.red)
        }
      }
    }
  }

  private func row(_ file: WorkFile, _ review: WorkReview) -> some View {
    HStack(spacing: 12) {
      Button {
        if chosen.remove(file.path) == nil { chosen.insert(file.path) }
      } label: {
        Image(systemName: chosen.contains(file.path) ? "checkmark.circle.fill" : "circle")
      }
      .buttonStyle(.borderless)
      .accessibilityLabel("Include \(file.path)")
      .accessibilityAddTraits(chosen.contains(file.path) ? .isSelected : [])
      NavigationLink {
        WorkPatchView(thread: thread, branch: reviewedName, file: file.path, revision: review.revision)
      } label: {
        VStack(alignment: .leading) {
          Text(file.path).font(.footnote.monospaced())
          Text("+\(file.added) −\(file.removed)").font(.caption).foregroundStyle(.secondary)
          ForEach(file.notes, id: \.self) { note in
            Text(note).font(.caption).foregroundStyle(.orange)
          }
        }
      }
    }
  }

  @ViewBuilder
  private func action(_ review: WorkReview) -> some View {
    if review.busy {
      Label("The computer is working on the branch…", systemImage: "hourglass")
    } else {
      switch review.next {
      case .publish, .openPullRequest:
        Button(actionTitle(review), systemImage: "checkmark.seal") { confirming = review.revision }
          // A review read under another name is not the one that would be approved.
          .disabled(sending || reviewedName != branchName || review.approval(thread: thread, branch: reviewedName, chosen: chosen) == nil)
      case .merge:
        if session.supports(.taskReview) {
          NavigationLink("Review and merge the pull request") { TaskReviewView(thread: thread) }
        } else {
          UnsupportedNote("merge")
        }
      case .none:
        if !review.done {
          Text("Nothing waits for approval.").font(.footnote).foregroundStyle(.secondary)
        }
      }
    }
  }

  private func actionTitle(_ review: WorkReview) -> String {
    if review.next == .openPullRequest { return String(localized: "Open pull request") }
    return review.files.isEmpty ? String(localized: "Push and open pull request") : String(localized: "Commit, push and open pull request")
  }

  private func load() async {
    let asked = branchName
    do {
      let request = Request.work(.review(thread: thread, branch: asked, file: nil))
      // The revision of an answer read under another name says nothing about this one.
      if let answer = try await session.read(request, as: WorkReview.self, known: asked == reviewedName ? revision : nil) {
        let value = answer.value
        // A confirmation shown for an earlier state must not stand over a newer one.
        if value.revision != review?.revision { confirming = nil }
        let paths = Set(value.files.map(\.path))
        chosen.formUnion(value.proposed.subtracting(offered))
        chosen.formIntersection(paths)
        offered = paths
        (review, revision, reviewedName) = (value, answer.revision, asked)
      }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  private func send() {
    guard let request = review?.approval(thread: thread, branch: reviewedName, chosen: chosen) else { return }
    sending = true
    Task {
      // The computer answers once the work is under way; how far it got is read with the review.
      await session.perform(.work(request))
      await load()
      sending = false
    }
  }
}

/// The lines of one patch, as far as the computer sent them.
private struct PatchText: View {
  let patch: TaskPatch

  var body: some View {
    let lines = patch.text.split(separator: "\n", omittingEmptySubsequences: false)
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 0) {
        ForEach(lines.indices, id: \.self) { index in
          Text(String(lines[index]))
            .font(.caption.monospaced())
            .foregroundStyle(color(lines[index]))
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        if patch.truncated {
          Text("The rest is too long for the phone. Read it on the computer.").font(.footnote).foregroundStyle(.secondary)
        }
      }
      .padding(.horizontal)
    }
  }

  private func color(_ line: Substring) -> Color {
    line.hasPrefix("+") ? .green : line.hasPrefix("-") ? .red : line.hasPrefix("@@") ? .secondary : .primary
  }
}

/// The changes of one file as approving would commit them.
private struct WorkPatchView: View {
  let thread: String
  let branch: String?
  let file: String
  /// The revision of the list the file was picked from.
  let revision: String?

  var body: some View {
    RemoteContent(request: .work(.review(thread: thread, branch: branch, file: file))) { (review: WorkReview) in
      VStack(alignment: .leading) {
        if review.revision != revision {
          Label("The files changed since the list was read. Go back and review them again.", systemImage: "exclamationmark.triangle")
            .font(.footnote).foregroundStyle(.orange).padding(.horizontal)
        }
        if let patch = review.patch {
          PatchText(patch: patch)
        } else {
          ContentUnavailableView("Nothing to show", systemImage: "doc")
        }
      }
    }
    .themedScreen()
    .navigationTitle(file)
    .navigationBarTitleDisplayMode(.inline)
  }
}

/// What putting the files back would change, the confirmation of exactly that, and how it ended.
private struct RestoreView: View {
  let thread: String
  let at: Int

  @Environment(Session.self) private var session
  @State private var preview: RestorePreview?
  @State private var outcome: RestoreOutcome?
  @State private var problem: String?
  /// The revision that the open confirmation is about.
  @State private var confirming: String?
  @State private var sending = false

  var body: some View {
    List {
      if let problem {
        Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
      }
      if let outcome {
        ended(outcome)
      } else if let preview {
        listed(preview)
      } else if problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle("Restore files")
    .navigationBarTitleDisplayMode(.inline)
    .refreshable { await load() }
    .task { await load() }
    .confirmationDialog(
      "Restore these files?", isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
      titleVisibility: .visible, presenting: confirming
    ) { named in
      Button("Restore", role: .destructive) { send(.restore(thread: thread, at: at, revision: named)) }
    } message: { _ in
      Text("\(preview?.total ?? 0) files on the computer go back to how they were. Other files stay as they are.")
    }
  }

  @ViewBuilder
  private func listed(_ preview: RestorePreview) -> some View {
    if preview.files.isEmpty {
      Text("The files are already as they were.").foregroundStyle(.secondary)
    }
    Section {
      ForEach(preview.files) { file in
        NavigationLink {
          PatchText(patch: file.patch).navigationTitle(file.path).navigationBarTitleDisplayMode(.inline)
        } label: {
          VStack(alignment: .leading) {
            Text(file.path).font(.footnote.monospaced())
            if file.shared {
              Text("Another conversation changed it too and would lose that.").font(.caption).foregroundStyle(.orange)
            }
          }
        }
      }
    }
    kept(preview.skipped)
    if preview.total > preview.files.count {
      Text("Too many files to review here. Restore them on the computer.").font(.footnote).foregroundStyle(.secondary)
    }
    if let named = preview.revision {
      Button("Restore \(preview.total) files", systemImage: "arrow.uturn.backward", role: .destructive) { confirming = named }
        .disabled(sending)
    }
  }

  @ViewBuilder
  private func ended(_ outcome: RestoreOutcome) -> some View {
    if outcome.ok {
      Label("\(outcome.changed) files restored.", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
      kept(outcome.skipped)
    } else {
      Section("The restore failed") {
        Text(outcome.message ?? "")
        if outcome.left.isEmpty {
          Text("The files are as they were before.").foregroundStyle(.secondary)
        }
      }
      if !outcome.left.isEmpty {
        Section("Left changed") {
          ForEach(outcome.left) { file in
            VStack(alignment: .leading) {
              Text(file.path).font(.footnote.monospaced())
              Text(file.why).font(.caption).foregroundStyle(.secondary)
            }
          }
        }
      }
    }
    if let recovery = outcome.recovery, outcome.ok || !outcome.left.isEmpty {
      Button("Put the earlier files back", systemImage: "arrow.uturn.forward") {
        send(.recover(thread: thread, recovery: recovery))
      }
      .disabled(sending)
    }
  }

  /// The files a restore does not touch, because the checkpoint does not cover them.
  @ViewBuilder
  private func kept(_ files: [String]?) -> some View {
    if let files, !files.isEmpty {
      Section("Left as they are: not covered by the checkpoint") {
        ForEach(files, id: \.self) { path in
          Text(path).font(.footnote.monospaced())
        }
      }
    }
  }

  private func load() async {
    // How a restore ended stays on screen; a new preview would offer it again.
    guard outcome == nil else { return }
    do {
      if let answer = try await session.read(.work(.restorePreview(thread: thread, at: at)), as: RestorePreview.self) {
        if answer.value.revision != preview?.revision { confirming = nil }
        preview = answer.value
      }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  private func send(_ request: WorkRequest) {
    sending = true
    Task {
      do {
        outcome = try await session.read(.work(request), as: RestoreOutcome.self)?.value
        problem = nil
      } catch {
        // Trying again asks about the same operation, which is not done twice.
        problem = error.localizedDescription
      }
      sending = false
    }
  }
}

/// What discarding would remove, the confirmation of exactly that, and how it ended.
private struct DiscardView: View {
  let thread: String

  @Environment(Session.self) private var session
  @State private var preview: DiscardPreview?
  @State private var deleteBranch = false
  @State private var closeRequest = false
  /// How the discard stands, once it was asked for.
  @State private var after: WorkReview?
  @State private var started = false
  @State private var problem: String?
  /// The revision that the open confirmation is about.
  @State private var confirming: String?
  @State private var sending = false

  var body: some View {
    List {
      if let problem {
        Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
      }
      if started {
        progress
      } else if let preview {
        listed(preview)
      } else if problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle("Discard work")
    .navigationBarTitleDisplayMode(.inline)
    .task { if started { await follow() } else { await load() } }
    .confirmationDialog(
      "Discard this work?", isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
      titleVisibility: .visible, presenting: confirming
    ) { _ in
      Button("Discard", role: .destructive) { send() }
    } message: { _ in
      Text("The listed changes are removed from the computer.")
    }
  }

  @ViewBuilder
  private var progress: some View {
    if after?.busy != false {
      Label("The computer is discarding the work…", systemImage: "hourglass")
    } else if let failed = after?.problem {
      Section("Not everything was discarded") { Text(failed).font(.footnote) }
      Button("Look at what is left") {
        (started, after, preview) = (false, nil, nil)
        Task { await load() }
      }
    } else {
      Label("The work was discarded.", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
    }
  }

  @ViewBuilder
  private func listed(_ preview: DiscardPreview) -> some View {
    paths(String(localized: "Changes removed"), preview.files)
    paths(String(localized: "Files left as they are"), preview.kept)
    paths(String(localized: "Commits deleted"), preview.commits)
    Section {
      if let branch = preview.deletedBranch { LabeledContent("Branch deleted", value: branch) }
      if let branch = preview.rewoundBranch { LabeledContent("Branch taken back", value: branch) }
      if let staying = preview.staying { Text(staying).font(.footnote).foregroundStyle(.secondary) }
    }
    Section {
      if let branch = preview.pushed { Toggle("Also delete \(branch) on the remote", isOn: $deleteBranch) }
      if let number = preview.pullRequest { Toggle("Close pull request #\(String(number))", isOn: $closeRequest) }
    }
    if let named = preview.revision {
      Button("Discard", systemImage: "trash", role: .destructive) { confirming = named }.disabled(sending)
    } else {
      Text("There is nothing to discard.").foregroundStyle(.secondary)
    }
  }

  @ViewBuilder
  private func paths(_ title: String, _ values: [String]) -> some View {
    if !values.isEmpty {
      Section(title) {
        ForEach(Array(values.enumerated()), id: \.offset) { _, value in
          Text(value).font(.footnote.monospaced())
        }
      }
    }
  }

  private func load() async {
    do {
      if let answer = try await session.read(.work(.discardPreview(thread: thread)), as: DiscardPreview.self) {
        // What is ticked for the remote was agreed for what was shown before.
        if answer.value.revision != preview?.revision {
          (confirming, deleteBranch, closeRequest) = (nil, false, false)
        }
        preview = answer.value
      }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  private func send() {
    guard let request = preview?.discard(thread: thread, deleteBranch: deleteBranch, closeRequest: closeRequest) else { return }
    sending = true
    Task {
      started = await session.perform(.work(request))
      sending = false
      if started { await follow() }
    }
  }

  /// Asks until the computer is done, since it answers once the discard is under way.
  private func follow() async {
    while !Task.isCancelled {
      do {
        if let answer = try await session.read(
          .work(.review(thread: thread, branch: nil, file: nil)), as: WorkReview.self)
        {
          after = answer.value
        }
        problem = nil
        if after?.busy == false { return }
      } catch {
        if Task.isCancelled { return }
        problem = error.localizedDescription
      }
      try? await Task.sleep(for: .seconds(2))
    }
  }
}
