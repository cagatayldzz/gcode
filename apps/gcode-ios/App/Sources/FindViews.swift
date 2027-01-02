import RemoteCore
import SwiftUI

/// A change the user started on an entry of the Code area, until its sheet is closed.
struct PendingChange: Identifiable {
  let change: FileChange
  var id: String { "\(change.object["kind"] ?? "") \(change.path)" }
}

/// Rename and delete of one row of a folder.
struct EntryActions: ViewModifier {
  let path: String
  @Binding var pending: PendingChange?

  @Environment(Session.self) private var session

  func body(content: Content) -> some View {
    if session.supports(.changeFile) {
      content
        .contextMenu { buttons }
        .swipeActions { buttons }
    } else {
      content
    }
  }

  @ViewBuilder private var buttons: some View {
    Button("Delete", systemImage: "trash", role: .destructive) { pending = PendingChange(change: .delete(path)) }
    Button("Rename or move", systemImage: "pencil") { pending = PendingChange(change: .move(path, to: path)) }
  }
}

/// Searching the project and adding to the folder on screen, in the Code area's bar.
struct FileManaging: ViewModifier {
  let project: String?
  let folder: String
  @Binding var pending: PendingChange?

  @Environment(Session.self) private var session
  @State private var searching = false
  @State private var finding = false

  func body(content: Content) -> some View {
    content
      .toolbar {
        if project != nil {
          ToolbarItemGroup(placement: .topBarTrailing) {
            if session.supports(.findFiles) {
              Button("Go to file", systemImage: "doc.text.magnifyingglass") { finding = true }
                .keyboardShortcut("p")
            }
            if session.supports(.search) {
              Button("Search project", systemImage: "magnifyingglass") { searching = true }
                .keyboardShortcut("f", modifiers: [.command, .shift])
            }
            if session.supports(.changeFile) {
              Menu("Add", systemImage: "plus") {
                let start = folder.isEmpty ? "" : "\(folder)/"
                Button("New file", systemImage: "doc.badge.plus") { pending = PendingChange(change: .file(start)) }
                Button("New folder", systemImage: "folder.badge.plus") { pending = PendingChange(change: .folder(start)) }
              }
            }
          }
        }
      }
      .sheet(isPresented: $finding) {
        if let project { FileFinder(project: project) }
      }
      .sheet(isPresented: $searching) {
        if let project { ProjectSearchView(project: project) }
      }
      .sheet(item: $pending) { pending in
        if let project { ChangeView(project: project, change: pending.change) }
      }
  }
}

/// The files whose path matches what is typed, the best first.
private struct FileFinder: View {
  let project: String

  private struct Found: Decodable, Sendable {
    let files: [String]
    let truncated: Bool
  }

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var query = ""
  @State private var found: Found?
  @State private var problem: String?

  var body: some View {
    NavigationStack {
      List {
        if let problem { Text(problem).foregroundStyle(.orange) }
        ForEach(found?.files ?? [], id: \.self) { path in
          Button {
            model.navigation.selections.file = FileRef(place: .project(project), path: path)
            dismiss()
          } label: {
            Text(path).lineLimit(2).truncationMode(.head)
          }
          .tint(.primary)
        }
        if found?.truncated == true { Text("Type more to narrow the list.").foregroundStyle(.secondary) }
      }
      .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "File name")
      .autocorrectionDisabled()
      .textInputAutocapitalization(.never)
      .themedScreen()
      .navigationTitle("Go to file")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
      // Typing cancels the search before it, and a short pause keeps one request for each word.
      .task(id: query) {
        try? await Task.sleep(for: .milliseconds(250))
        guard !Task.isCancelled else { return }
        do {
          if let answer = try await session.read(.findFiles(.project(project), query: query), as: Found.self) { found = answer.value }
          problem = nil
        } catch {
          if !Task.isCancelled { problem = error.localizedDescription }
        }
      }
    }
  }
}

/// Shows what a change would meet before it is made.
private struct ChangeView: View {
  let project: String

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var change: FileChange
  @State private var destination: String
  /// The plan of `change`; nil until it is reviewed and after the path is edited.
  @State private var plan: ChangePlan?
  @State private var problem: String?
  @State private var working = false

  init(project: String, change: FileChange) {
    self.project = project
    _change = State(initialValue: change)
    _destination = State(initialValue: change.destination ?? "")
  }

  private var deletes: Bool { change.destination == nil }

  /// The path being moved, which is not a new one.
  private var moved: String? {
    if case .move(let path, _) = change { path } else { nil }
  }

  var body: some View {
    NavigationStack {
      Form {
        if deletes {
          Text(change.path)
        } else {
          TextField("Path in the project", text: $destination)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .onChange(of: destination) {
              if destination != change.destination { plan = nil }
            }
        }
        if let plan { review(plan) }
        if let problem {
          Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
        }
      }
      .themedScreen()
      .navigationTitle(title)
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          if let plan, plan.conflict == nil {
            Button(deletes ? "Move to Trash" : "Confirm", role: deletes ? .destructive : nil) {
              Task { await apply(plan) }
            }
            .disabled(working)
          } else {
            Button("Review") { Task { await review() } }
              .disabled(working || !deletes && (destination.isEmpty || destination == moved))
          }
        }
      }
      // A deletion has nothing to type, so it is reviewed at once.
      .task { if deletes { await review() } }
    }
  }

  private var title: String {
    switch change {
    case .file: String(localized: "New file")
    case .folder: String(localized: "New folder")
    case .move: String(localized: "Rename or move")
    case .delete: String(localized: "Delete")
    }
  }

  @ViewBuilder private func review(_ plan: ChangePlan) -> some View {
    if plan.conflict == "inside" {
      Text("A folder cannot be moved into itself.").foregroundStyle(.orange)
    } else if plan.conflict != nil {
      Text("“\(destination)” already exists. Nothing is replaced.").foregroundStyle(.orange)
      if let suggestion = plan.suggestion {
        Button("Use “\(suggestion)”") {
          destination = suggestion
          Task { await review() }
        }
      }
    } else if plan.folder {
      Text(plan.more ? String(localized: "A folder with more than \(plan.entries) entries.") : String(localized: "A folder with \(plan.entries) entries.")).foregroundStyle(.secondary)
    } else {
      Text("Nothing is in the way.").foregroundStyle(.secondary)
    }
  }

  private func review() async {
    if !deletes { change = change.renamed(to: destination) }
    working = true
    defer { working = false }
    do {
      plan = try await session.read(.find(.plan(.project(project), change)), as: ChangePlan.self)?.value
      problem = nil
    } catch {
      problem = error.localizedDescription
    }
  }

  private func apply(_ plan: ChangePlan) async {
    working = true
    defer { working = false }
    do {
      _ = try await session.read(.find(.change(.project(project), change, revision: plan.revision)), as: Nothing.self)
      // What was open may be gone or have another name.
      if let open = model.navigation.selections.file, open.path == change.path || open.path.hasPrefix("\(change.path)/"),
        !(deletes == false && change.destination == change.path)
      {
        model.navigation.selections.file = nil
      }
      model.refresh()
      dismiss()
    } catch {
      problem = error.localizedDescription
      self.plan = nil
    }
  }
}

/// Search across a project, with the matches as they arrive, and replacement after a preview.
private struct ProjectSearchView: View {
  let project: String

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var query = SearchQuery()
  @State private var replacement = ""
  @State private var preserveCase = false
  @State private var matches: [SearchMatch] = []
  @State private var summary: SearchSummary?
  @State private var problem: String?
  @State private var running: Task<Void, Never>?
  @State private var previewing: PreviewRequest?

  var body: some View {
    NavigationStack {
      List {
        Section {
          TextField("Search", text: $query.query).onSubmit(start)
          Toggle("Match case", isOn: $query.caseSensitive)
          Toggle("Whole word", isOn: $query.wholeWord)
          Toggle("Regular expression", isOn: $query.regex)
          TextField("Only these paths, e.g. src, *.rs", text: $query.include)
          TextField("Not these paths", text: $query.exclude)
          if running == nil {
            Button("Search", action: start).disabled(query.query.isEmpty)
          } else {
            HStack {
              ProgressView()
              Button("Stop", role: .cancel, action: stop)
            }
          }
        }
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()

        if session.supports(.replace) {
          Section("Replace") {
            TextField("Replace with", text: $replacement)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
            Toggle("Keep capitals", isOn: $preserveCase)
            Button("Preview replacement") {
              stop()
              previewing = PreviewRequest(query: query, replacement: replacement, preserveCase: preserveCase)
            }
            .disabled(query.query.isEmpty)
          }
        }

        if let problem {
          Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
        }
        if let summary {
          Text(
            summary.occurrences == 0
              ? "No matches"
              : "\(summary.occurrences) matches in \(summary.files) files\(summary.truncated ? String(localized: ", not all shown") : "")"
          )
          .font(.footnote).foregroundStyle(.secondary)
        }
        results
      }
      .themedScreen()
      .navigationTitle("Search")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Close") { dismiss() }
        }
      }
      .navigationDestination(item: $previewing) { request in
        ReplaceView(project: project, request: request)
      }
    }
    // Leaving closes the connection, which ends the search on the computer.
    .onDisappear { running?.cancel() }
  }

  private var results: some View {
    let files = Dictionary(grouping: matches, by: \.path).sorted { $0.key < $1.key }
    return ForEach(files, id: \.key) { path, found in
      Section(path) {
        ForEach(found, id: \.self) { match in
          Button {
            open(match)
          } label: {
            HStack(alignment: .firstTextBaseline) {
              Text("\(match.line)").foregroundStyle(.secondary)
              Text("\(match.before)\(Text(match.match).bold().foregroundStyle(.tint))\(match.after)").lineLimit(2)
            }
            .font(.caption.monospaced())
          }
        }
      }
    }
  }

  private func start() {
    guard !query.query.isEmpty else { return }
    stop()
    matches = []
    (summary, problem) = (nil, nil)
    let query = query
    running = Task {
      do {
        try await search(query)
      } catch {
        // A stopped search says nothing.
        if !Task.isCancelled { problem = error.localizedDescription }
      }
      if !Task.isCancelled { running = nil }
    }
  }

  private func search(_ query: SearchQuery) async throws {
    let connection = await session.connection()
    let stream = try await connection.search(.project(project), query)
    defer {
      Task {
        await stream.close()
        await connection.close()
      }
    }
    while !Task.isCancelled {
      let line = try await stream.nextSearch()
      guard !Task.isCancelled else { return }
      switch line {
      case .matches(let found): matches += found
      case .ping: break
      case .done(let done):
        summary = done
        return
      }
    }
  }

  private func stop() {
    running?.cancel()
    running = nil
  }

  private func open(_ match: SearchMatch) {
    let file = FileRef(place: .project(project), path: match.path)
    model.navigation.selections.folder = match.path.split(separator: "/").dropLast().joined(separator: "/")
    model.navigation.setLine(match.line - 1, of: file)
    model.navigation.selections.file = file
    dismiss()
  }
}

/// What one preview was asked with, which is what is then applied.
private struct PreviewRequest: Hashable {
  let query: SearchQuery
  let replacement: String
  let preserveCase: Bool

  static func == (left: Self, right: Self) -> Bool {
    left.query == right.query && left.replacement == right.replacement && left.preserveCase == right.preserveCase
  }

  func hash(into hasher: inout Hasher) {
    hasher.combine(query.query)
    hasher.combine(replacement)
  }
}

/// The files a replacement would change, each of which can be left out, and then what happened.
private struct ReplaceView: View {
  let project: String
  let request: PreviewRequest

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var preview: ReplacementPreview?
  @State private var excluded: Set<String> = []
  @State private var result: ReplacementResult?
  @State private var problem: String?
  @State private var working = false
  @State private var confirming = false

  private var chosen: [ReviewedFile] {
    (preview?.files ?? []).filter { !excluded.contains($0.path) }.map { ReviewedFile(path: $0.path, revision: $0.revision) }
  }

  var body: some View {
    List {
      if let problem {
        Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
      }
      if let result {
        Text("Replaced in \(result.written.count) files.")
        ForEach(result.failed, id: \.self) { failure in
          Text("\(failure.path): \(failure.words)").foregroundStyle(.orange)
        }
      } else if let preview {
        if preview.files.isEmpty {
          Text("Nothing would change.")
        }
        if preview.truncated {
          Text("More files would change. Replace these, then preview again.").font(.footnote)
        }
        ForEach(preview.files) { file in
          Section {
            Toggle(file.path, isOn: included(file.path))
            ForEach(file.lines, id: \.self) { line in
              VStack(alignment: .leading) {
                Text("\(line.line)  − \(line.before)").foregroundStyle(.red)
                Text("\(line.line)  + \(line.after)").foregroundStyle(.green)
              }
              .font(.caption.monospaced())
              .lineLimit(4)
            }
            if file.more > 0 {
              Text("\(file.more) more lines").font(.footnote).foregroundStyle(.secondary)
            }
          }
        }
      } else if problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle("Replacement")
    .toolbar {
      if result == nil && !chosen.isEmpty {
        ToolbarItem(placement: .confirmationAction) {
          Button("Replace") { confirming = true }.disabled(working)
        }
      }
    }
    .confirmationDialog("Replace in \(chosen.count) files?", isPresented: $confirming, titleVisibility: .visible) {
      Button("Replace", role: .destructive) { Task { await apply() } }
    }
    .task { await read() }
  }

  private func included(_ path: String) -> Binding<Bool> {
    Binding {
      !excluded.contains(path)
    } set: {
      if $0 { excluded.remove(path) } else { excluded.insert(path) }
    }
  }

  private func read() async {
    guard preview == nil else { return }
    do {
      preview = try await session.read(
        .find(.preview(.project(project), request.query, replacement: request.replacement, preserveCase: request.preserveCase)),
        as: ReplacementPreview.self)?.value
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  private func apply() async {
    working = true
    defer { working = false }
    do {
      result = try await session.read(
        .find(
          .replace(
            .project(project), request.query, replacement: request.replacement, preserveCase: request.preserveCase,
            files: chosen)),
        as: ReplacementResult.self)?.value
      model.refresh()
    } catch {
      // Some files may have been written before the answer was lost, so the preview is no longer offered.
      problem = String(localized: "\(error.localizedDescription) Preview again to see what changed.")
      preview = nil
    }
  }
}
