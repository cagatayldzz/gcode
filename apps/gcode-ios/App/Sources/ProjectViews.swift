import RemoteCore
import SwiftUI

/// Something read from the computer: progress until it is there, why it is not, and then the content.
struct RemoteContent<Value: Decodable & Sendable, Content: View>: View {
  let request: Request
  /// How often to ask again while on screen; once when nil.
  var every: Duration?
  @ViewBuilder let content: (Value) -> Content

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var value: Value?
  @State private var revision: String?
  @State private var problem: String?

  var body: some View {
    // A stack stays while its child changes; a group would hand the loading to each child and start it again.
    ZStack {
      if let value {
        content(value)
      } else if let problem {
        ContentUnavailableView("Not available", systemImage: "exclamationmark.triangle", description: Text(problem))
      } else {
        ProgressView()
      }
    }
    .safeAreaInset(edge: .top) {
      // What was read stays, with why it is no longer current.
      if value != nil, let problem {
        Label(problem, systemImage: "wifi.exclamationmark").font(.footnote).foregroundStyle(.orange).padding(.horizontal)
      }
    }
    .refreshable { await read() }
    .task(id: Reading(phase: phase, reload: model.reload)) {
      while phase == .active && !Task.isCancelled {
        await read()
        guard let every else { return }
        try? await Task.sleep(for: every)
      }
    }
  }

  private struct Reading: Equatable {
    let phase: ScenePhase
    let reload: Int
  }

  private func read() async {
    do {
      if let answer = try await session.read(request, as: Value.self, known: revision) {
        (value, revision) = answer
      }
      problem = nil
    } catch {
      // Leaving the screen cuts a read short, which says nothing.
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }
}

/// Picks the project the Code, Git and Terminal areas show.
struct ProjectMenu: ViewModifier {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var managing = false

  func body(content: Content) -> some View {
    @Bindable var model = model
    let projects = session.overview?.projects ?? []
    let name = projects.first { $0.path == model.navigation.project }?.name
    content
      .themedScreen()
      .navigationTitle(name ?? String(localized: "No project"))
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) {
          Menu("Switch project", systemImage: "folder") {
            Picker("Project", selection: $model.navigation.project) {
              ForEach(projects) { Text($0.name).tag(Optional($0.path)) }
            }
            if session.supports(.projects) {
              Button("Manage projects…", systemImage: "folder.badge.gearshape") { managing = true }
            }
          }
          .accessibilityValue(name ?? String(localized: "None"))
        }
      }
      .sheet(isPresented: $managing) { ProjectsView() }
  }
}

/// The checked-out branch of the project, under a list. A project without a repository has none.
struct BranchContext: ViewModifier {
  let project: String?

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var branch: (project: String, name: String)?

  func body(content: Content) -> some View {
    content
      .safeAreaInset(edge: .bottom) {
        // Only the branch of the project on screen, not of the one just left.
        if let branch, branch.project == project {
          Label(branch.name, systemImage: "arrow.triangle.branch")
            .font(.footnote)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 8)
            .background(.bar)
            .accessibilityLabel("Branch \(branch.name)")
        }
      }
      .task(id: Reading(project: project, reload: model.reload)) {
        guard let project, session.supports(.git) else { return }
        let state = try? await session.read(.git(.project(project)), as: GitState.self)
        branch = state.map { (project, $0.value.branch) }
      }
  }

  private struct Reading: Equatable {
    let project: String?
    let reload: Int
  }
}

/// The files of the current project, a folder at a time, beside the one that is open.
struct CodeView: View {
  @Environment(AppModel.self) private var model
  /// The rename, deletion or new entry whose sheet is open.
  @State private var pending: PendingChange?

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.selections.file, empty: String(localized: "Pick a file")) {
      ZStack {
        if let project = model.navigation.project {
          let folder = model.navigation.selections.folder
          RemoteContent(request: .folder(.project(project), path: folder)) { (listing: FolderListing) in
            list(listing, project: project, folder: folder)
          }
          .id([project, folder])
        } else {
          ContentUnavailableView("No project", systemImage: "folder")
        }
      }
      .modifier(ProjectMenu())
      .modifier(FileManaging(project: model.navigation.project, folder: model.navigation.selections.folder, pending: $pending))
      .modifier(BranchContext(project: model.navigation.project))
      .modifier(DraftsButton())
    } detail: { file in
      FileView(file: file)
    }
  }

  private func list(_ listing: FolderListing, project: String, folder: String) -> some View {
    @Bindable var model = model
    return List(selection: $model.navigation.selections.file) {
      if !folder.isEmpty {
        let parent = folder.split(separator: "/").dropLast().joined(separator: "/")
        Button(folder, systemImage: "arrow.turn.left.up") { model.navigation.selections.folder = parent }
          .accessibilityLabel("Up from \(folder)")
      }
      ForEach(listing.entries, id: \.self) { entry in
        let path = folder.isEmpty ? entry.name : "\(folder)/\(entry.name)"
        Group {
          if entry.folder {
            Button(entry.name, systemImage: "folder") { model.navigation.selections.folder = path }
              .accessibilityLabel("Folder \(entry.name)")
          } else {
            NavigationLink(value: FileRef(place: .project(project), path: path)) { Label(entry.name, systemImage: "doc.text") }
          }
        }
        .modifier(EntryActions(path: path, pending: $pending))
      }
      if listing.truncated {
        Text("The rest of this folder is on your computer.").font(.footnote).foregroundStyle(.secondary)
      }
    }
  }
}

/// The text of a file from a computer that cannot save, which comes back at the line it was left at.
struct ReadOnlyFileView: View {
  let file: FileRef

  var body: some View {
    RemoteContent(request: .file(file.place, path: file.path)) { (content: FileText) in
      FileLines(file: file, content: content)
    }
    .themedScreen()
    .navigationTitle(file.name)
    .navigationBarTitleDisplayMode(.inline)
  }
}

private struct FileLines: View {
  let file: FileRef
  let content: FileText

  @Environment(AppModel.self) private var model
  @Environment(\.scenePhase) private var phase
  @State private var lines: [TextRow] = []
  /// The row at the top of the screen.
  @State private var top: Int?

  var body: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 0) {
        ForEach(Array(lines.enumerated()), id: \.offset) { _, row in
          HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(row.number.map(String.init) ?? "").foregroundStyle(.secondary).accessibilityHidden(true)
            Text(row.text).frame(maxWidth: .infinity, alignment: .leading)
          }
        }
      }
      .scrollTargetLayout()
      .font(.caption.monospaced())
      .padding(.horizontal)
      if content.truncated {
        Text("The rest of this file is on your computer.").font(.footnote).foregroundStyle(.secondary).padding()
      }
    }
    .scrollPosition(id: $top, anchor: .top)
    .onChange(of: content, initial: true) {
      lines = rows(of: content.text)
      top = top ?? model.navigation.line(of: file)
    }
    // Kept when the screen is left, not while it scrolls, so that scrolling redraws nothing else.
    .onDisappear { keep() }
    .onChange(of: phase) { keep() }
  }

  private func keep() {
    model.navigation.setLine(top, of: file)
    model.keepNavigation()
  }
}

/// The branch and the changed files of the current project, beside the one that is open.
struct GitView: View {
  @Environment(AppModel.self) private var model

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.selections.change, empty: String(localized: "Pick a changed file")) {
      ZStack {
        if let project = model.navigation.project {
          RemoteContent(request: .git(.project(project)), every: .seconds(5)) { (state: GitState) in
            list(state, project: project)
          }
          .id(project)
        } else {
          ContentUnavailableView("No project", systemImage: "folder")
        }
      }
      .modifier(ProjectMenu())
      .modifier(HostingButton(project: model.navigation.project))
      .modifier(ChangesButton(project: model.navigation.project))
      .modifier(RepositoryButton(project: model.navigation.project))
      .modifier(IssuesButton(project: model.navigation.project))
    } detail: { file in
      FileView(file: file)
    }
  }

  private func list(_ state: GitState, project: String) -> some View {
    @Bindable var model = model
    return List(selection: $model.navigation.selections.change) {
      Section {
        Label(state.branch, systemImage: "arrow.triangle.branch").accessibilityLabel("Branch \(state.branch)")
        if let ahead = state.ahead, let behind = state.behind {
          Text("\(ahead) to push, \(behind) to pull").font(.footnote).foregroundStyle(.secondary)
        }
      }
      Section(state.changes.isEmpty ? "No changes" : "Changes") {
        ForEach(state.changes) { change in
          // A deleted file has no text to open.
          if change.kind == "D" {
            row(change)
          } else {
            NavigationLink(value: FileRef(place: .project(project), path: change.path)) { row(change) }
          }
        }
        if state.truncated {
          Text("More changes are on your computer.").font(.footnote).foregroundStyle(.secondary)
        }
      }
    }
  }

  private func row(_ change: GitState.Change) -> some View {
    HStack {
      Text(change.kind).font(.body.monospaced().bold())
      Text(change.path).lineLimit(2).truncationMode(.head)
      Spacer()
      Text("+\(change.added)").foregroundStyle(.green)
      Text("−\(change.removed)").foregroundStyle(.red)
    }
    .font(.callout)
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(
      "\(change.kindName) \(change.path), \(change.added) lines added, \(change.removed) removed\(change.staged ? String(localized: ", staged") : "")")
  }
}
