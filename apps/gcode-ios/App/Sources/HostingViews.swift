import RemoteCore
import SwiftUI

/// The pull requests and workflow runs of a project's repository, asked of its hosting service by the computer.
struct HostingView: View {
  let project: String

  private enum Area: Hashable { case pulls, runs }

  @Environment(\.dismiss) private var dismiss
  @Environment(Session.self) private var session
  @State private var area = Area.pulls
  @State private var composing = false
  /// Raised after something was opened, so that the list is read again.
  @State private var generation = 0

  var body: some View {
    NavigationStack {
      VStack(spacing: 0) {
        if session.supports(.runs) {
          Picker("Show", selection: $area) {
            Text("Pull requests").tag(Area.pulls)
            Text("Workflow runs").tag(Area.runs)
          }
          .pickerStyle(.segmented)
          .padding(.horizontal)
        }
        switch area {
        case .pulls: PullListView(project: project).id(generation)
        case .runs: RunListView(project: project)
        }
      }
      .themedScreen()
      .navigationTitle(area == .pulls ? "Pull requests" : "Workflow runs")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
        if area == .pulls && session.supports(.openPull) {
          ToolbarItem(placement: .primaryAction) { Button("New pull request", systemImage: "plus") { composing = true } }
        }
      }
      .sheet(isPresented: $composing, onDismiss: { generation += 1 }) { NewPullView(project: project) }
    }
  }
}

private struct PullListView: View {
  let project: String

  var body: some View {
    RemoteContent(request: .hosted(.pulls(project: project))) { (list: PullList) in
      List {
        Section(list.repository) {
          if list.pulls.isEmpty { Text("No open pull requests").foregroundStyle(.secondary) }
          ForEach(list.pulls) { pull in
            NavigationLink {
              PullView(project: project, pull: pull, reviews: list.reviews)
            } label: {
              VStack(alignment: .leading) {
                Text("#\(pull.number) \(pull.title)")
                Text("\(pull.author) · \(pull.source) → \(pull.target)\(pull.draft ? String(localized: " · draft") : "")")
                  .font(.caption).foregroundStyle(.secondary)
              }
            }
          }
          if list.truncated { Text("More pull requests are on the service.").font(.footnote).foregroundStyle(.secondary) }
        }
      }
    }
  }
}

/// One pull request: its checks and reviews at the commit it ends at, and the user's own review of that commit.
private struct PullView: View {
  let project: String
  let pull: PullList.Pull
  /// Whether the service's pull requests can be reviewed here.
  let reviews: Bool

  @Environment(Session.self) private var session
  @State private var draft = ReviewDraft()
  @State private var notice: String?
  @State private var confirming: Verdict?
  @State private var sending = false
  @State private var generation = 0
  @State private var confirmingMerge = false

  var body: some View {
    Group {
      if reviews && session.supports(.pull) {
        RemoteContent(request: .hosted(.pull(project: project, number: pull.number))) { (status: PullStatus) in
          list(status)
            .onChange(of: status.head, initial: true) {
              if draft.adopt(head: status.head) {
                notice = String(localized: "The pull request has new commits. Your line comments were removed; add them again on the new changes.")
              }
            }
        }
        .id(generation)
      } else {
        List {
          header
          Text("Reviews and checks of this service are read in the browser.").foregroundStyle(.secondary)
        }
      }
    }
    .themedScreen()
    .navigationTitle("#\(pull.number)")
    .navigationBarTitleDisplayMode(.inline)
  }

  private var header: some View {
    Section {
      Text(pull.title).font(.headline)
      Text("\(pull.author) · \(pull.source) → \(pull.target)").font(.caption).foregroundStyle(.secondary)
      if let url = URL(string: pull.url), url.scheme == "https" { Link("Open in browser", destination: url) }
    }
  }

  private func list(_ status: PullStatus) -> some View {
    List {
      header
      if let notice { Text(notice).foregroundStyle(.orange) }
      Section("At commit \(status.head.prefix(7))") {
        Label(status.merge.words, systemImage: status.merge == .ready ? "checkmark.circle" : "exclamationmark.circle")
        Text(status.summary).accessibilityLabel("Checks: \(status.summary)")
      }
      if !status.checks.isEmpty {
        Section("Checks") {
          ForEach(status.checks, id: \.self) { StateRow(state: $0.state, title: $0.name, detail: $0.detail) }
        }
      }
      Section("Reviews") {
        if status.reviews.isEmpty { Text("No reviews yet").foregroundStyle(.secondary) }
        ForEach(status.reviews, id: \.self) { review in
          Text("\(review.author): \(review.state.lowercased().replacingOccurrences(of: "_", with: " "))")
        }
      }
      if session.supports(.pullDiff) {
        NavigationLink("Changes and comments") {
          DiffView(project: project, number: pull.number, draft: $draft)
        }
      }
      if session.supports(.pullReview) { review(status) }
      if session.supports(.mergePull) && status.merge.mergeable { merge(status) }
    }
  }

  private func merge(_ status: PullStatus) -> some View {
    Section {
      Button("Merge pull request", systemImage: "arrow.triangle.merge") { confirmingMerge = true }
        .disabled(sending)
    }
    .confirmationDialog(
      "Merge commit \(status.head.prefix(7)) into \(pull.target)? \(status.merge.words).", isPresented: $confirmingMerge,
      titleVisibility: .visible
    ) {
      Button("Merge", role: .destructive) { Task { await merge(head: status.head) } }
    }
  }

  private func merge(head: String) async {
    sending = true
    defer { sending = false }
    do {
      _ = try await session.read(.hosted(.merge(project: project, number: pull.number, head: head)), as: Nothing.self)
      notice = String(localized: "The pull request was merged.")
    } catch {
      notice = error.localizedDescription
    }
    generation += 1
  }

  private func review(_ status: PullStatus) -> some View {
    Section("Your review") {
      TextField("Message", text: $draft.body, axis: .vertical).lineLimit(2...8)
      ForEach(draft.comments, id: \.self) { note in
        VStack(alignment: .leading) {
          Text("\(note.path), line \(note.line)\(note.old ? String(localized: " (removed)") : "")").font(.caption).foregroundStyle(.secondary)
          Text(note.body)
        }
        .swipeActions { Button("Delete", role: .destructive) { draft.remove(note) } }
      }
      button(String(localized: "Approve"), .approve)
      button(String(localized: "Request changes"), .changes)
      button(String(localized: "Comment"), .comment)
    }
    .confirmationDialog(
      "Send this review of commit \(status.head.prefix(7))? Everyone on the pull request can see it.",
      isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }), titleVisibility: .visible,
      presenting: confirming
    ) { verdict in
      Button("Send review") { Task { await send(verdict) } }
    }
  }

  private func button(_ title: String, _ verdict: Verdict) -> some View {
    Button(title) { confirming = verdict }
      .disabled(sending || !verdict.isReady(body: draft.body, comments: draft.comments.count))
  }

  private func send(_ verdict: Verdict) async {
    guard let head = draft.head else { return }
    sending = true
    defer { sending = false }
    do {
      _ = try await session.read(
        .hosted(.review(project: project, number: pull.number, head: head, verdict: verdict, body: draft.body, comments: draft.comments)),
        as: Nothing.self)
      draft.clear()
      notice = String(localized: "The review was sent.")
    } catch {
      notice = error.localizedDescription
    }
    // Read again either way: a refusal is often a pull request that moved.
    generation += 1
  }
}

private struct DiffView: View {
  let project: String
  let number: Int
  @Binding var draft: ReviewDraft

  var body: some View {
    RemoteContent(request: .hosted(.pullDiff(project: project, number: number))) { (diff: PullDiff) in
      List {
        if diff.head != draft.head {
          Text("These changes are of another commit than the checks. Go back and refresh before commenting on lines.")
            .foregroundStyle(.orange)
        }
        if !diff.comments.isEmpty {
          Section("Comments") {
            ForEach(diff.comments, id: \.self) { CommentRow(comment: $0) }
          }
        }
        Section("Files") {
          ForEach(diff.files, id: \.self) { file in
            if let patch = file.patch {
              NavigationLink(file.path) {
                FileDiffView(path: file.path, patch: patch, commentable: diff.head == draft.head, draft: $draft)
              }
            } else {
              Text("\(file.path) (changes not shown)").foregroundStyle(.secondary)
            }
          }
          if diff.truncated { Text("The rest of the changes is on the service.").font(.footnote).foregroundStyle(.secondary) }
        }
      }
    }
    .themedScreen()
    .navigationTitle("Changes")
  }
}

private struct CommentRow: View {
  let comment: PullDiff.Comment

  var body: some View {
    VStack(alignment: .leading) {
      Text("\(comment.author) · \(comment.place)").font(.caption).foregroundStyle(comment.outdated ? .orange : .secondary)
      Text(comment.body)
    }
  }
}

/// The hunks of one file. A tap on a line writes a comment on it.
private struct FileDiffView: View {
  let path: String
  let patch: String
  let commentable: Bool
  @Binding var draft: ReviewDraft

  @State private var lines: [DiffLine] = []
  @State private var picked: Int?
  @State private var text = ""

  var body: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 0) {
        ForEach(Array(lines.enumerated()), id: \.offset) { index, line in
          Text(line.text.isEmpty ? " " : line.text)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(color(of: line.kind))
            .contentShape(Rectangle())
            .onTapGesture { if commentable && line.kind != .header { picked = index } }
        }
      }
      .font(.caption.monospaced())
      .padding(.horizontal)
    }
    .themedScreen()
    .navigationTitle(path.split(separator: "/").last.map(String.init) ?? path)
    .navigationBarTitleDisplayMode(.inline)
    .onAppear { lines = diffLines(patch) }
    .alert("Comment on this line", isPresented: Binding(get: { picked != nil }, set: { if !$0 { picked = nil } })) {
      TextField("Comment", text: $text)
      Button("Add to review") {
        let body = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if let picked, !body.isEmpty, let note = lines[picked].note(path: path, body: body) { draft.add(note) }
        text = ""
      }
      Button("Cancel", role: .cancel) { text = "" }
    } message: {
      Text(picked.map { lines[$0].text } ?? "")
    }
  }

  private func color(of kind: DiffLine.Kind) -> Color {
    switch kind {
    case .added: .green.opacity(0.15)
    case .removed: .red.opacity(0.15)
    case .header: .secondary.opacity(0.15)
    case .context: .clear
    }
  }
}

/// A check, run or job with how it stands, told by shape and word and not by colour alone.
private struct StateRow: View {
  let state: CheckState
  let title: String
  let detail: String

  var body: some View {
    Label {
      VStack(alignment: .leading) {
        Text(title)
        Text(detail).font(.caption).foregroundStyle(.secondary)
      }
    } icon: {
      switch state {
      case .pending: Image(systemName: "clock").foregroundStyle(.orange)
      case .passed: Image(systemName: "checkmark.circle").foregroundStyle(.green)
      case .failed: Image(systemName: "xmark.octagon").foregroundStyle(.red)
      case .incomplete: Image(systemName: "minus.circle").foregroundStyle(.secondary)
      }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("\(title), \(state.rawValue), \(detail)")
  }
}

private struct RunListView: View {
  let project: String
  @State private var pages = 1

  var body: some View {
    RemoteContent(request: .hosted(.runs(project: project, pages: pages)), every: .seconds(15)) { (list: RunList) in
      List {
        if list.runs.isEmpty { Text("No workflow runs").foregroundStyle(.secondary) }
        ForEach(list.runs) { run in
          NavigationLink {
            RunView(project: project, run: run.id)
          } label: {
            StateRow(
              state: run.state, title: run.title.isEmpty ? run.name : run.title,
              detail: "\(run.name) · \(run.branch) · \(run.event) · \(run.detail)")
          }
        }
        if list.more && pages < 10 { Button("Load more") { pages += 1 } }
      }
    }
    .id(pages)
  }
}

/// The jobs of one run, and starting it or one of them again after the user confirms.
private struct RunView: View {
  let project: String
  let run: Int

  /// What the user is asked to confirm: the attempt that was on screen, and one job of it or all.
  private struct Rerun {
    let attempt: Int
    let job: RunJobs.Job?
  }

  @Environment(Session.self) private var session
  @State private var confirming: Rerun?
  @State private var notice: String?
  @State private var sending = false

  var body: some View {
    RemoteContent(request: .hosted(.jobs(project: project, run: run)), every: .seconds(10)) { (state: RunJobs) in
      let rerunnable = state.run.finished && session.supports(.rerunRun)
      List {
        Section {
          StateRow(
            state: state.run.state, title: state.run.title.isEmpty ? state.run.name : state.run.title,
            detail: String(localized: "Attempt \(state.run.attempt) · \(state.run.detail)"))
          if let notice { Text(notice).foregroundStyle(.orange) }
          if rerunnable {
            Button("Rerun all jobs") { confirming = Rerun(attempt: state.run.attempt, job: nil) }.disabled(sending)
          }
        }
        ForEach(state.jobs) { job in
          Section {
            StateRow(state: job.state, title: job.name, detail: job.detail)
            if !job.failed.isEmpty { Text("Failed: \(job.failed.joined(separator: ", "))").font(.footnote) }
            // The service has a job's log only once the job has ended.
            if job.state != .pending && session.supports(.jobLog) {
              NavigationLink("Log") { LogView(project: project, job: job.id, name: job.name) }
                .accessibilityLabel("Log of \(job.name)")
            }
            if rerunnable && (job.state == .failed || job.state == .incomplete) {
              Button("Rerun this job") { confirming = Rerun(attempt: state.run.attempt, job: job) }
                .disabled(sending)
                .accessibilityLabel("Rerun \(job.name)")
            }
          }
        }
      }
    }
    .themedScreen()
    .navigationTitle("Run")
    .navigationBarTitleDisplayMode(.inline)
    .confirmationDialog(
      confirming?.job.map { "Rerun \($0.name) and the jobs that depend on it?" } ?? "Rerun every job of this run?",
      isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }), titleVisibility: .visible,
      presenting: confirming
    ) { rerun in
      Button("Rerun") { Task { await start(rerun) } }
    } message: { _ in
      Text("The account connected on your computer needs permission to write to Actions.")
    }
  }

  private func start(_ rerun: Rerun) async {
    sending = true
    defer { sending = false }
    do {
      _ = try await session.read(
        .hosted(.rerun(project: project, run: run, attempt: rerun.attempt, job: rerun.job?.id)), as: Nothing.self)
      notice = String(localized: "The rerun was requested.")
    } catch {
      notice = error.localizedDescription
    }
  }
}

/// A job's log from its end, with earlier parts loaded on request.
private struct LogView: View {
  let project: String
  let job: Int
  let name: String

  @Environment(Session.self) private var session
  @State private var parts: [LogPage] = []
  @State private var problem: String?
  @State private var loading = false

  var body: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 0) {
        if let problem { Text(problem).foregroundStyle(.orange) }
        if let first = parts.first, first.start > 0 {
          Button("Load earlier") { Task { await load(before: first.start) } }.disabled(loading)
        }
        ForEach(parts, id: \.start) { part in
          ForEach(Array(rows(of: part.text).enumerated()), id: \.offset) { _, row in
            Text(row.text.isEmpty ? " " : row.text).frame(maxWidth: .infinity, alignment: .leading)
          }
        }
        if loading { ProgressView() }
      }
      .font(.caption2.monospaced())
      .padding(.horizontal)
    }
    .defaultScrollAnchor(.bottom)
    .themedScreen()
    .navigationTitle(name)
    .navigationBarTitleDisplayMode(.inline)
    .task { if parts.isEmpty { await load(before: nil) } }
  }

  private func load(before: Int?) async {
    loading = true
    defer { loading = false }
    do {
      if let page = try await session.read(.hosted(.log(project: project, job: job, before: before)), as: LogPage.self) {
        parts.insert(page.value, at: 0)
      }
      problem = nil
    } catch {
      problem = error.localizedDescription
    }
  }
}

/// A new pull request for a branch that is already on the service.
private struct NewPullView: View {
  let project: String

  @Environment(\.dismiss) private var dismiss
  @Environment(Session.self) private var session
  @State private var title = ""
  @State private var text = ""
  @State private var source = ""
  @State private var target = ""
  @State private var draft = false
  @State private var confirming = false
  @State private var sending = false
  @State private var problem: String?

  private var ready: Bool {
    let filled = [title, source, target].allSatisfy { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
    return filled && source != target && !sending
  }

  var body: some View {
    NavigationStack {
      Form {
        if let problem { Text(problem).foregroundStyle(.orange) }
        TextField("Title", text: $title)
        TextField("Description", text: $text, axis: .vertical).lineLimit(3...10)
        LabeledContent("Branch") { TextField("Branch", text: $source).multilineTextAlignment(.trailing) }
        LabeledContent("Into") { TextField("Target branch", text: $target).multilineTextAlignment(.trailing) }
        Toggle("Draft", isOn: $draft)
        Text("The branch has to be pushed from your computer first.").font(.footnote).foregroundStyle(.secondary)
      }
      .autocorrectionDisabled()
      .textInputAutocapitalization(.never)
      .themedScreen()
      .navigationTitle("New pull request")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) { Button("Create") { confirming = true }.disabled(!ready) }
      }
      .confirmationDialog("Open this pull request from \(source) into \(target)?", isPresented: $confirming, titleVisibility: .visible) {
        Button("Open pull request") { Task { await create() } }
      }
      .task {
        do {
          guard session.supports(.pullDraft) else { return }
          if let branches = try await session.read(.hosted(.pullDraft(project: project)), as: PullDraft.self)?.value {
            if source.isEmpty { source = branches.source }
            if target.isEmpty { target = branches.target }
          }
        } catch {
          problem = error.localizedDescription
        }
      }
    }
  }

  private func create() async {
    sending = true
    defer { sending = false }
    do {
      _ = try await session.read(
        .hosted(.openPull(project: project, title: title, body: text, source: source, target: target, draft: draft)), as: OpenedPull.self)
      dismiss()
    } catch {
      problem = error.localizedDescription
    }
  }
}

/// Opens the pull requests and workflow runs of the project, when the computer can ask for them.
struct HostingButton: ViewModifier {
  let project: String?

  @Environment(Session.self) private var session
  /// The project that is shown; kept apart so that switching projects underneath changes nothing on the sheet.
  @State private var shown: Shown?

  private struct Shown: Identifiable { let id: String }

  func body(content: Content) -> some View {
    content
      .toolbar {
        if let project, session.supports(.pulls) {
          ToolbarItem(placement: .secondaryAction) {
            Button("Pull requests", systemImage: "arrow.triangle.pull") { shown = Shown(id: project) }
          }
        }
      }
      .sheet(item: $shown) { HostingView(project: $0.id) }
  }
}
