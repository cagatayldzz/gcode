import RemoteCore
import SwiftUI

/// Opens staging, committing and publishing for the current project from the Git tab.
struct ChangesButton: ViewModifier {
  let project: String?
  @Environment(Session.self) private var session
  @State private var open = false

  func body(content: Content) -> some View {
    content
      .toolbar {
        if project != nil && session.supports(.gitStatus) {
          ToolbarItem(placement: .primaryAction) {
            Button("Commit and publish", systemImage: "checkmark.circle") { open = true }
          }
        }
      }
      .sheet(isPresented: $open) {
        if let project { PublishView(panel: session.changes(for: .project(project))) }
      }
  }
}

/// One file of one side, as it is opened.
private struct SideFile: Hashable {
  let path: String
  let side: GitSide
}

/// What waits for the user to agree to, with the preview it was asked from.
private struct Proposal: Identifiable {
  let id = UUID()
  let title: String
  let button: String
  let action: GitAction
  let facts: [String]
  let lines: [String]
}

/// The staged and unstaged files, the message and the remote of a repository.
struct PublishView: View {
  @Bindable var panel: ChangesPanel
  @Environment(\.dismiss) private var dismiss
  @Environment(\.scenePhase) private var phase
  @State private var proposal: Proposal?

  var body: some View {
    NavigationStack {
      List {
        if let notice = panel.notice {
          Label(notice, systemImage: panel.failed ? "exclamationmark.triangle" : "checkmark.circle")
            .foregroundStyle(panel.failed ? .orange : .secondary)
        }
        if let problem = panel.problem {
          Label(problem, systemImage: "wifi.exclamationmark").foregroundStyle(.orange)
        }
        if let status = panel.status {
          content(status)
        } else if panel.problem == nil {
          ProgressView()
        }
      }
      .themedScreen()
      .navigationTitle("Commit and publish")
      .navigationBarTitleDisplayMode(.inline)
      .navigationDestination(for: SideFile.self) { file in
        ChangeDiffView(panel: panel, path: file.path, side: file.side)
      }
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
        if panel.busy { ToolbarItem(placement: .primaryAction) { ProgressView() } }
      }
      .refreshable { await panel.refresh() }
      .task(id: phase) {
        while phase == .active && !Task.isCancelled {
          // A task that was left unconfirmed is asked about again.
          await panel.follow()
          await panel.refresh()
          try? await Task.sleep(for: .seconds(5))
        }
      }
      .sheet(item: $proposal) { proposal in
        ProposalView(proposal: proposal) {
          Task { await panel.run(proposal.action) }
        }
      }
      .confirmationDialog(
        "Possible credentials in the staged changes",
        isPresented: Binding(get: { panel.findings != nil }, set: { if !$0 { panel.findings = nil } }), titleVisibility: .visible
      ) {
        Button("Send for a message anyway") {
          if let index = panel.status?.index { Task { await panel.run(.message(index: index, reviewed: true)) } }
        }
      } message: {
        Text((panel.findings ?? []).prefix(10).map { "\($0.kind): \($0.file ?? String(localized: "the diff")):\($0.line)" }.joined(separator: "\n"))
      }
    }
  }

  @ViewBuilder private func content(_ status: GitStatus) -> some View {
    Section {
      Label(status.branch ?? String(localized: "Detached HEAD"), systemImage: "arrow.triangle.branch")
      if !status.operation.isEmpty {
        Text("\(status.operation) in progress. Finish it in the repository view or on your computer.").font(.footnote)
          .foregroundStyle(.orange)
      }
    }
    if !status.conflicted.isEmpty {
      Section("Conflicts") {
        ForEach(status.conflicted, id: \.self) { Text($0).font(.callout) }
      }
    }
    files(String(localized: "Staged"), status.staged, .staged, empty: String(localized: "Nothing is staged"))
    files(String(localized: "Not staged"), status.unstaged, .unstaged, empty: String(localized: "Nothing left to stage"))
    if status.truncated {
      Text("More changes are on your computer.").font(.footnote).foregroundStyle(.secondary)
    }
    commitSection(status)
    publishSection(status)
  }

  private func files(_ title: String, _ files: [GitStatus.File], _ side: GitSide, empty: String) -> some View {
    Section(title) {
      if files.isEmpty { Text(empty).foregroundStyle(.secondary) }
      ForEach(files, id: \.path) { file in
        NavigationLink(value: SideFile(path: file.path, side: side)) {
          HStack {
            Text(file.kind).font(.body.monospaced().bold())
            Text(file.path).lineLimit(2).truncationMode(.head)
          }
          .font(.callout)
        }
      }
    }
  }

  private func commitSection(_ status: GitStatus) -> some View {
    Section("Commit") {
      TextField("Summary", text: $panel.summary)
      TextField("Description", text: $panel.description, axis: .vertical).lineLimit(2...8)
      Button("Write a message on the computer", systemImage: "sparkles") {
        Task { await panel.run(.message(index: status.index, reviewed: false)) }
      }
      .disabled(panel.busy || status.staged.isEmpty)
      Button("Commit…", systemImage: "checkmark") {
        guard let action = status.commit(summary: panel.summary, description: panel.description) else { return }
        proposal = Proposal(
          title: String(localized: "Commit"), button: String(localized: "Commit"), action: action,
          facts: [String(localized: "Branch: \(status.branch ?? String(localized: "detached HEAD"))"), panel.summary],
          lines: status.staged.map { "\($0.kind) \($0.path)" })
      }
      .disabled(panel.busy || status.commit(summary: panel.summary, description: panel.description) == nil)
      if status.outside > 0 {
        Text("\(status.outside) staged files are outside this folder. Commit on your computer.").font(.footnote)
          .foregroundStyle(.orange)
      }
    }
  }

  private func publishSection(_ status: GitStatus) -> some View {
    Section("Remote") {
      if status.remotes.isEmpty {
        Text("This repository has no remote.").foregroundStyle(.secondary)
      }
      if status.remotes.count > 1 {
        Picker("Push to", selection: Binding(get: { panel.remote ?? status.push?.remote ?? "" }, set: pick)) {
          ForEach(status.remotes, id: \.self) { Text($0).tag($0) }
        }
      }
      if let target = status.push {
        Text("\(target.remote)/\(target.branch): \(target.ahead) to push, \(target.behind) to pull")
          .font(.footnote).foregroundStyle(.secondary)
      }
      if let remote = status.fetch {
        Button("Fetch \(remote)", systemImage: "arrow.clockwise") { Task { await panel.run(.fetch(remote: remote)) } }
          .disabled(panel.busy)
      }
      if let action = status.pullAction, let target = status.pull {
        Button("Pull…", systemImage: "arrow.down") {
          proposal = Proposal(
            title: String(localized: "Pull"), button: String(localized: "Pull"), action: action,
            facts: [
              String(localized: "From \(target.remote)/\(target.branch) into \(status.branch ?? "")"), target.url,
              String(localized: "\(target.behind) commits as of the last fetch"),
            ],
            lines: target.incoming.map { "\($0.id) \($0.summary)" })
        }
        .disabled(panel.busy)
      }
      if let action = status.pushAction, let target = status.push {
        Button("Push…", systemImage: "arrow.up") {
          proposal = Proposal(
            title: String(localized: "Push"), button: String(localized: "Push"), action: action,
            facts: [
              String(localized: "From \(status.branch ?? "") to \(target.remote)/\(target.branch)"), target.url,
              target.newBranch ? String(localized: "Creates the branch on the remote") : String(localized: "\(target.ahead) commits"),
            ],
            lines: target.outgoing.map { "\($0.id) \($0.summary)" })
        }
        .disabled(panel.busy || (target.ahead == 0 && !target.newBranch))
      }
    }
  }

  private func pick(_ remote: String) {
    panel.remote = remote
    Task { await panel.refresh() }
  }
}

/// The preview of a commit, pull or push, which only goes ahead with what it shows.
private struct ProposalView: View {
  let proposal: Proposal
  let agree: () -> Void
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      List {
        Section { ForEach(proposal.facts, id: \.self) { Text($0) } }
        Section {
          ForEach(proposal.lines, id: \.self) { Text($0).font(.footnote.monospaced()) }
        }
      }
      .themedScreen()
      .navigationTitle(proposal.title)
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) {
          Button(proposal.button) {
            agree()
            dismiss()
          }
        }
      }
    }
  }
}

/// The diff of one file, with its hunks to pick from.
private struct ChangeDiffView: View {
  let panel: ChangesPanel
  let path: String
  let side: GitSide
  @Environment(\.dismiss) private var dismiss
  @State private var diff: GitDiff?
  @State private var picked: Set<Int> = []
  @State private var problem: String?

  private var verb: String { side == .unstaged ? String(localized: "Stage") : String(localized: "Unstage") }

  var body: some View {
    List {
      // Why a selection was not taken stays above the diff that has to be looked at again.
      if panel.failed, let notice = panel.notice {
        Label(notice, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
      }
      if let problem {
        Text(problem).foregroundStyle(.orange)
      }
      if let diff {
        if !diff.note.isEmpty { Text(diff.note).font(.footnote.monospaced()) }
        ForEach(Array(diff.hunks.enumerated()), id: \.offset) { position, hunk in
          Section {
            ScrollView(.horizontal) { lines(hunk.text) }
          } header: {
            if diff.partial {
              Toggle(
                hunk.header,
                isOn: Binding(
                  get: { picked.contains(position) },
                  set: { if $0 { picked.insert(position) } else { picked.remove(position) } }))
                .textCase(nil)
            } else {
              Text(hunk.header).textCase(nil)
            }
          }
        }
        if diff.truncated {
          Text("The rest of this diff is on your computer.").font(.footnote).foregroundStyle(.secondary)
        }
      } else if problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle(path)
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      if let diff {
        ToolbarItemGroup(placement: .bottomBar) {
          if diff.partial {
            Button("\(verb) \(picked.count) hunks") { move(diff, picked) }.disabled(picked.isEmpty)
          }
          Spacer()
          Button("\(verb) file") { move(diff, []) }
        }
      }
    }
    .task { await load() }
    .refreshable { await load() }
  }

  private func lines(_ text: String) -> some View {
    LazyVStack(alignment: .leading, spacing: 0) {
      ForEach(Array(rows(of: text).enumerated()), id: \.offset) { _, row in
        Text(row.text.isEmpty ? " " : row.text)
          .foregroundStyle(row.text.hasPrefix("+") ? .green : row.text.hasPrefix("-") ? .red : .primary)
      }
    }
    .font(.caption.monospaced())
    .fixedSize(horizontal: true, vertical: false)
  }

  private func load() async {
    do {
      let read = try await panel.diff(path, side)
      // Picks are positions in one diff and mean nothing in another.
      if read.revision != diff?.revision { picked = [] }
      (diff, problem) = (read, nil)
    } catch {
      (diff, problem) = (nil, error.localizedDescription)
    }
  }

  private func move(_ diff: GitDiff, _ hunks: Set<Int>) {
    Task {
      if await panel.stage(path, side, of: diff, hunks: hunks) {
        dismiss()
      } else {
        await load()
      }
    }
  }
}
