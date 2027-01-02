import RemoteCore
import SwiftUI

/// The tool servers the assistants of one project would be given, read when the screen is shown or pulled down.
struct ToolServersScreen: View {
  let project: String

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var list: ToolServerList?
  @State private var problem: String?
  /// What the computer answered to the last change that did not go through.
  @State private var refusal: String?
  @State private var busy = false
  @State private var editing: Editing?
  @State private var removing: ToolServerEntry?
  @State private var allowing: ToolServerEntry?

  /// The form that is open: a new server, or a new definition for a listed one.
  private struct Editing: Identifiable {
    let server: ToolServerEntry?
    /// The list the form was opened from, whose revision the change names.
    let revision: String
    var id: String { server?.id ?? "" }
  }

  var body: some View {
    List {
      if let list {
        status(list)
        ForEach(ToolSource.allCases, id: \.self) { source in
          let servers = list.servers.filter { $0.source == source }
          if !servers.isEmpty {
            Section(source == .project ? "Project" : "Profile") {
              ForEach(servers) { row($0, list: list) }
            }
          }
        }
        Section {
          if list.servers.isEmpty { Text("No tool servers are set up.").foregroundStyle(.secondary) }
          if list.more > 0 { Text("\(list.more) more are listed on your computer.").foregroundStyle(.secondary) }
        } footer: {
          Text(
            "Sign-ins, keys and servers set up inside an assistant stay on your computer. A change applies when an assistant next starts."
          )
        }
      } else if problem == nil {
        ProgressView().frame(maxWidth: .infinity)
      }
      if let problem { Text(problem).foregroundStyle(.red) }
    }
    .themedScreen()
    .navigationTitle("Tool servers")
    .toolbar {
      ToolbarItem(placement: .primaryAction) {
        Button("Add server", systemImage: "plus") {
          if let list { editing = Editing(server: nil, revision: list.revision) }
        }
        .disabled(busy || list?.changeable != true || !session.supports(.changeToolServer))
      }
    }
    .refreshable { await load() }
    .task(id: model.reload) { await load() }
    .sheet(item: $editing) { form in
      ToolServerForm(server: form.server) { change in
        Task { await send(change, revision: form.revision) }
      }
    }
    .confirmationDialog(
      "Switch on \(allowing?.name ?? String(localized: "this server"))?", isPresented: presented($allowing), titleVisibility: .visible,
      presenting: allowing
    ) { server in
      Button("Switch on") {
        if let list { Task { await send(.enable(server: server.id), revision: list.revision) } }
      }
    } message: { server in
      Text(String(localized: "Your computer will run or contact this as you:\n\(([server.runs] + server.settings).joined(separator: "\n"))"))
    }
    .confirmationDialog(
      "Remove \(removing?.name ?? String(localized: "this server"))?", isPresented: presented($removing), titleVisibility: .visible,
      presenting: removing
    ) { server in
      Button("Remove", role: .destructive) {
        if let list { Task { await send(.remove(server: server.id), revision: list.revision) } }
      }
    } message: { _ in
      Text("It is removed from its file on your computer.")
    }
    .alert("Not changed", isPresented: presented($refusal), presenting: refusal) { _ in
      Button("OK", role: .cancel) {}
    } message: {
      Text($0)
    }
  }

  /// Why changes are not offered, when they are not.
  @ViewBuilder
  private func status(_ list: ToolServerList) -> some View {
    if !list.trusted {
      Text("Trust this project on your computer to manage its tool servers.").foregroundStyle(.secondary)
    } else if !list.manageable {
      Text("To change them here, turn on Settings → Mobile → Let paired phones manage tool servers on your computer.")
        .foregroundStyle(.secondary)
    }
  }

  private func row(_ server: ToolServerEntry, list: ToolServerList) -> some View {
    let changeable = list.changeable && session.supports(.changeToolServer) && !busy
    return VStack(alignment: .leading, spacing: 4) {
      Toggle(
        server.name,
        isOn: Binding(
          get: { server.enabled },
          set: { on in
            // Switching on is reviewed first; switching off takes nothing from anyone.
            if on {
              allowing = server
            } else {
              Task { await send(.disable(server: server.id), revision: list.revision) }
            }
          })
      )
      .disabled(!changeable || (server.hidden && !server.enabled))
      Text(server.runs).font(.caption.monospaced()).foregroundStyle(.secondary)
      ForEach(server.settings, id: \.self) { Text($0).font(.caption.monospaced()).foregroundStyle(.secondary) }
      Text(server.healthNote).font(.caption).foregroundStyle(server.health == "missing" ? .red : .secondary)
      if server.hidden {
        Text("Partly hidden. Review it on your computer.").font(.caption).foregroundStyle(.secondary)
      }
    }
    .swipeActions {
      if changeable && server.writable {
        Button("Remove", systemImage: "trash", role: .destructive) { removing = server }
      }
      if changeable && server.editable {
        Button("Edit", systemImage: "pencil") { editing = Editing(server: server, revision: list.revision) }
      }
    }
  }

  /// A dialog is shown while its value is set.
  private func presented<Value>(_ value: Binding<Value?>) -> Binding<Bool> {
    Binding(get: { value.wrappedValue != nil }, set: { if !$0 { value.wrappedValue = nil } })
  }

  private func load() async {
    do {
      if let answer = try await session.read(.toolServers(.list(project: project)), as: ToolServerList.self) {
        list = answer.value
      }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  /// Sends one change and reads the list again, whatever became of it: after a lost answer only the list tells what happened.
  private func send(_ change: ToolChange, revision: String) async {
    busy = true
    do {
      _ = try await session.read(.toolServers(.change(project: project, revision: revision, change)), as: Nothing.self)
    } catch {
      refusal = error.localizedDescription
    }
    await load()
    busy = false
  }
}

/// A new server, or a new definition for one: an address, or a program with its arguments.
private struct ToolServerForm: View {
  let server: ToolServerEntry?
  let save: (ToolChange) -> Void

  @Environment(\.dismiss) private var dismiss
  @State private var name = ""
  @State private var typed = ""
  @State private var source = ToolSource.profile

  private var change: ToolChange? {
    guard let draft = ToolDraft(typed: typed) else { return nil }
    if let server { return .edit(server: server.id, draft: draft) }
    let name = name.trimmingCharacters(in: .whitespaces)
    return name.isEmpty ? nil : .add(source: source, name: name, draft: draft)
  }

  var body: some View {
    NavigationStack {
      Form {
        if server == nil {
          TextField("Name", text: $name).textInputAutocapitalization(.never).autocorrectionDisabled()
          Picker("Saved in", selection: $source) {
            Text("Profile").tag(ToolSource.profile)
            Text("Project").tag(ToolSource.project)
          }
        }
        Section {
          TextField("Address or command", text: $typed, axis: .vertical)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .font(.body.monospaced())
        } footer: {
          Text(
            "An https address, or a program with options and package names. Keys and folders are set up on your computer. The server stays off until you switch it on."
          )
        }
      }
      .themedScreen()
      .navigationTitle(server?.name ?? String(localized: "New server"))
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Save") {
            if let change { save(change) }
            dismiss()
          }
          .disabled(change == nil)
        }
      }
      .onAppear { typed = server?.runs ?? "" }
    }
  }
}
