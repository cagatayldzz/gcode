import RemoteCore
import SwiftUI

/// How often the list is read again while it is on screen, so that a clone's progress and a run are seen to move.
private let lookEvery = Duration.seconds(2)

/// The computer's projects: favorites, recent and all of them, what is being added, and the way to add one.
struct ProjectsView: View {
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      RemoteContent(request: .managed(.list), every: lookEvery) { (board: ProjectBoard) in
        ProjectList(board: board)
      }
      .navigationTitle("Projects")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Done") { dismiss() }
        }
      }
      .failureAlert()
    }
  }
}

private struct ProjectList: View {
  let board: ProjectBoard

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var adding = false

  var body: some View {
    List {
      if !board.tasks.isEmpty {
        Section("Being added") {
          ForEach(board.tasks) { TaskRow(task: $0) }
        }
      }
      rows("Favorites", board.favorites)
      rows("Recent", board.recentEntries)
      rows("All projects", board.projects)
    }
    .toolbar {
      ToolbarItem(placement: .primaryAction) {
        Button("Add project", systemImage: "plus") { adding = true }
          .disabled(!session.supports(.cloneProject))
      }
    }
    .sheet(isPresented: $adding) { AddProjectView(board: board) }
  }

  @ViewBuilder
  private func rows(_ title: String, _ projects: [ProjectBoard.Entry]) -> some View {
    if !projects.isEmpty {
      Section(title) {
        ForEach(projects) { project in
          NavigationLink {
            ProjectDetail(project: project)
          } label: {
            HStack {
              Text(project.name)
              Spacer()
              if project.path == model.navigation.project {
                Image(systemName: "checkmark").accessibilityLabel("Selected")
              }
            }
          }
          .swipeActions {
            Button(project.favorite ? "Unstar" : "Star", systemImage: project.favorite ? "star.slash" : "star") {
              Task { await session.perform(.managed(.favorite(project.path, !project.favorite))) }
            }
            .tint(.yellow)
          }
        }
      }
    }
  }
}

/// A clone or a new project, with Git's progress while it runs.
private struct TaskRow: View {
  let task: ProjectBoard.Work

  @Environment(Session.self) private var session

  var body: some View {
    HStack {
      VStack(alignment: .leading, spacing: 2) {
        Text(task.name)
        Text(detail).font(.caption).foregroundStyle(task.state == "failed" ? .red : .secondary).lineLimit(3)
      }
      Spacer()
      if task.state == "running" {
        ProgressView()
        if task.cancellable {
          Button("Cancel", role: .destructive) {
            Task { await session.perform(.managed(.cancel(task: task.id))) }
          }
          .buttonStyle(.borderless)
        }
      }
    }
  }

  private var detail: String {
    switch task.state {
    case "running": task.progress.isEmpty ? "Working…" : task.progress
    case "done": "Added"
    case "cancelled": "Cancelled"
    default: task.error ?? "Failed"
    }
  }
}

/// One project: switching to it, its star and its actions.
private struct ProjectDetail: View {
  let project: ProjectBoard.Entry

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var favorite: Bool?

  var body: some View {
    RemoteContent(request: .managed(.actions(project.path)), every: lookEvery) { (list: ProjectActions) in
      List {
        Section {
          Button("Switch to this project", systemImage: "arrow.right.circle") { model.navigation.project = project.path }
            .disabled(model.navigation.project == project.path)
          Toggle("Favorite", isOn: Binding(get: { favorite ?? project.favorite }, set: star))
        } footer: {
          Text(project.path)
        }
        if session.supports(.toolServers) {
          Section {
            NavigationLink("Tool servers") { ToolServersScreen(project: project.path) }
          }
        }
        Section {
          ForEach(list.actions) { action in
            ActionRow(project: project.path, action: action, trusted: list.trusted)
          }
          if list.actions.isEmpty {
            Text("No actions. Add them to the project on your computer.").foregroundStyle(.secondary)
          }
        } header: {
          Text("Actions")
        } footer: {
          if !list.trusted {
            Text("Trust this project on your computer to run its actions.")
          }
        }
      }
    }
    .navigationTitle(project.name)
  }

  private func star(_ on: Bool) {
    Task {
      if await session.perform(.managed(.favorite(project.path, on))) { favorite = on }
    }
  }
}

private struct ActionRow: View {
  let project: String
  let action: ProjectActions.Action
  let trusted: Bool

  @Environment(Session.self) private var session

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack {
        VStack(alignment: .leading, spacing: 2) {
          Text(action.name)
          Text(action.command).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(2)
        }
        Spacer()
        if let state {
          Text(state).font(.caption).foregroundStyle(.secondary)
        }
        if action.run?.state == "running" {
          Button("Stop", systemImage: "stop.fill") {
            Task { await session.perform(.managed(.stop(project: project, name: action.name))) }
          }
        } else {
          Button("Run", systemImage: "play.fill") {
            Task { await session.perform(.managed(.run(project: project, name: action.name, command: action.command))) }
          }
          .disabled(!trusted || action.run?.state == "stopping")
        }
      }
      .labelStyle(.iconOnly)
      .buttonStyle(.borderless)
      if let output = action.run?.output, !output.isEmpty {
        DisclosureGroup("Output") {
          ScrollView(.horizontal) {
            Text(output).font(.caption2.monospaced()).textSelection(.enabled)
          }
        }
        .font(.caption)
      }
    }
  }

  private var state: String? {
    guard let run = action.run else { return nil }
    return switch run.state {
    case "running": "Running"
    case "stopping": "Stopping"
    case "stopped": "Stopped"
    default: run.code.map { "Exit \($0)" } ?? "Ended"
    }
  }
}

/// Clones, creates or imports a project in a folder the computer approved.
private struct AddProjectView: View {
  let board: ProjectBoard

  private enum Way: String, CaseIterable {
    case clone = "Clone"
    case create = "New"
    case importFolder = "Import"
  }

  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var way = Way.clone
  @State private var destination = ""
  @State private var url = ""
  @State private var name = ""
  @State private var template: String?
  /// One id for this form, so that trying again after a lost answer starts nothing twice.
  @State private var task = UUID().uuidString
  @State private var sending = false

  var body: some View {
    NavigationStack {
      Form {
        Picker("Way", selection: $way) {
          ForEach(Way.allCases, id: \.self) { Text($0.rawValue).tag($0) }
        }
        .pickerStyle(.segmented)
        if board.destinations.isEmpty {
          Text("On your computer, allow a folder for the phone under Settings → Mobile.").foregroundStyle(.secondary)
        } else if way == .importFolder {
          importRows
        } else {
          Picker("Folder", selection: $destination) {
            ForEach(board.destinations) { Text($0.name).tag($0.path) }
          }
          if way == .clone {
            TextField("Repository address", text: $url)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .keyboardType(.URL)
          } else {
            TextField("Project name", text: $name).autocorrectionDisabled()
            Picker("Template", selection: $template) {
              Text("Empty").tag(String?.none)
              ForEach(board.templates, id: \.self) { Text($0).tag(Optional($0)) }
            }
          }
        }
      }
      .navigationTitle("Add project")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        if way != .importFolder {
          ToolbarItem(placement: .confirmationAction) {
            Button(way == .clone ? "Clone" : "Create") { send(request) }
              .disabled(sending || destination.isEmpty || written.isEmpty)
          }
        }
      }
      .failureAlert()
      .onAppear { destination = board.destinations.first?.path ?? "" }
    }
  }

  @ViewBuilder
  private var importRows: some View {
    ForEach(board.importable) { folder in
      Button(folder.name, systemImage: "folder.badge.plus") { send(.importFolder(folder.path)) }
        .disabled(sending)
    }
    if board.importable.isEmpty {
      Text("Every repository in the allowed folders is listed already.").foregroundStyle(.secondary)
    }
  }

  private var written: String {
    (way == .clone ? url : name).trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private var request: ProjectRequest {
    way == .clone
      ? .clone(destination: destination, url: written, task: task)
      : .create(destination: destination, name: written, template: template, task: task)
  }

  private func send(_ request: ProjectRequest) {
    sending = true
    Task {
      if await session.perform(.managed(request)) { dismiss() }
      sending = false
    }
  }
}
