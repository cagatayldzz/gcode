import RemoteCore
import SwiftUI
import UniformTypeIdentifiers

/// Changes here need “Trust paired phones with everything”, which is switched on at the computer.
private let trustNote = String(localized: "Changes need “Trust paired phones with everything” under Settings → Mobile on your computer.")

/// The projects the computer trusts; taking trust back stops what it allowed.
struct TrustListView: View {
  private struct Found: Decodable, Sendable { let projects: [Project] }
  private struct Project: Decodable, Sendable, Hashable {
    let path: String
    let name: String?
  }

  @Environment(Session.self) private var session
  @State private var removing: Project?

  var body: some View {
    RemoteContent(request: .tool(.trustList)) { (found: Found) in
      List(found.projects, id: \.self) { project in
        VStack(alignment: .leading) {
          Text(project.name ?? project.path)
          Text(project.path).font(.caption).foregroundStyle(.secondary)
        }
        .swipeActions { Button("Remove trust", role: .destructive) { removing = project } }
      }
      .overlay { if found.projects.isEmpty { ContentUnavailableView("No trusted projects", systemImage: "shield") } }
    }
    .themedScreen()
    .navigationTitle("Trusted projects")
    .confirmationDialog(
      "Take this project's trust back?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
      titleVisibility: .visible, presenting: removing
    ) { project in
      Button("Remove trust", role: .destructive) { Task { await session.perform(.tool(.distrust(project: project.path))) } }
    }
    .failureAlert()
  }
}

/// A project's environment profiles and which one is active. Values are written and never read back.
struct EnvironmentsView: View {
  let project: String

  private struct Found: Decodable, Sendable {
    let active: String
    let profiles: [Profile]
  }
  private struct Profile: Decodable, Sendable, Identifiable {
    let name: String
    let variables: [String]
    var id: String { name }
  }

  @Environment(Session.self) private var session
  @State private var adding = false
  @State private var profile = ""
  @State private var name = ""
  @State private var value = ""

  var body: some View {
    RemoteContent(request: .tool(.environment(project: project, .list))) { (found: Found) in
      List {
        ForEach(found.profiles) { entry in
          Section(entry.name) {
            if entry.name == found.active {
              Label("Active", systemImage: "checkmark")
            } else {
              Button("Use this profile") { send(.activate(profile: entry.name)) }
            }
            ForEach(entry.variables, id: \.self) { variable in
              Text(variable).font(.callout.monospaced())
                .swipeActions { Button("Remove", role: .destructive) { send(.remove(profile: entry.name, name: variable)) } }
            }
          }
        }
        Section {
          Button("Set a variable…", systemImage: "plus") {
            (profile, name, value) = (found.active, "", "")
            adding = true
          }
        } footer: {
          Text(trustNote)
        }
      }
    }
    .themedScreen()
    .navigationTitle("Environments")
    .alert("Set a variable", isPresented: $adding) {
      TextField("Profile", text: $profile).textInputAutocapitalization(.never).autocorrectionDisabled()
      TextField("Name", text: $name).textInputAutocapitalization(.never).autocorrectionDisabled()
      SecureField("Value", text: $value)
      Button("Save") { send(.set(profile: profile, name: name, value: value)) }
      Button("Cancel", role: .cancel) {}
    }
    .failureAlert()
  }

  private func send(_ command: EnvironmentCommand) {
    Task { await session.perform(.tool(.environment(project: project, command))) }
  }
}

/// The computer's named secrets: adding, replacing and removing them. Their values never come to the phone.
struct SecretsView: View {
  private struct Found: Decodable, Sendable { let secrets: [Secret] }
  private struct Secret: Decodable, Sendable, Hashable {
    let name: String
    let category: String
    let description: String
  }

  @Environment(Session.self) private var session
  @State private var adding = false
  @State private var name = ""
  @State private var category = ""
  @State private var value = ""
  @State private var removing: Secret?

  var body: some View {
    RemoteContent(request: .tool(.secrets(.list))) { (found: Found) in
      List {
        ForEach(found.secrets, id: \.self) { secret in
          VStack(alignment: .leading) {
            Text(secret.name).font(.callout.monospaced())
            let about = [secret.category, secret.description].filter { !$0.isEmpty }.joined(separator: " · ")
            if !about.isEmpty { Text(about).font(.caption).foregroundStyle(.secondary) }
          }
          .swipeActions {
            Button("Remove", role: .destructive) { removing = secret }
            Button("Replace") {
              (name, category, value) = (secret.name, secret.category, "")
              adding = true
            }
          }
        }
        Section {
          Button("Add a secret…", systemImage: "plus") {
            (name, category, value) = ("", "", "")
            adding = true
          }
        } footer: {
          Text(trustNote)
        }
      }
    }
    .themedScreen()
    .navigationTitle("Secrets")
    .alert("Secret", isPresented: $adding) {
      TextField("Name", text: $name).textInputAutocapitalization(.never).autocorrectionDisabled()
      TextField("Category", text: $category)
      SecureField("Value", text: $value)
      Button("Save") { send(.set(name: name, category: category, value: value)) }
      Button("Cancel", role: .cancel) {}
    }
    .confirmationDialog(
      "Remove this secret from your computer?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
      titleVisibility: .visible, presenting: removing
    ) { secret in
      Button("Remove \(secret.name)", role: .destructive) { send(.remove(name: secret.name)) }
    }
    .failureAlert()
  }

  private func send(_ command: SecretCommand) {
    Task { await session.perform(.tool(.secrets(command))) }
  }
}

/// The profiles of the app on the computer.
struct ProfilesView: View {
  private struct Found: Decodable, Sendable { let profiles: [Profile] }
  private struct Profile: Decodable, Sendable, Identifiable {
    let id: String
    let name: String
    let open: Bool
    let `default`: Bool
  }

  @Environment(Session.self) private var session
  @State private var adding = false
  @State private var renaming: Profile?
  @State private var deleting: Profile?
  @State private var name = ""

  var body: some View {
    RemoteContent(request: .tool(.profiles(.list))) { (found: Found) in
      List {
        ForEach(found.profiles) { profile in
          LabeledContent(profile.name, value: profile.open ? String(localized: "Open") : "")
            .swipeActions {
              if !profile.default && !profile.open { Button("Delete", role: .destructive) { deleting = profile } }
              Button("Rename") {
                name = profile.name
                renaming = profile
              }
            }
        }
        Section {
          Button("New profile…", systemImage: "plus") {
            name = ""
            adding = true
          }
        } footer: {
          Text(trustNote)
        }
      }
    }
    .themedScreen()
    .navigationTitle("Profiles")
    .alert("New profile", isPresented: $adding) {
      TextField("Name", text: $name)
      Button("Create") { send(.add(name: name)) }
      Button("Cancel", role: .cancel) {}
    }
    .alert(
      "Rename profile", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } }), presenting: renaming
    ) { profile in
      TextField("Name", text: $name)
      Button("Rename") { send(.rename(id: profile.id, name: name)) }
      Button("Cancel", role: .cancel) {}
    }
    .confirmationDialog(
      "Delete this profile with its settings and account tokens?",
      isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting
    ) { profile in
      Button("Delete \(profile.name)", role: .destructive) { send(.delete(id: profile.id)) }
    }
    .failureAlert()
  }

  private func send(_ command: ProfileCommand) {
    Task { await session.perform(.tool(.profiles(command))) }
  }
}

/// The skills the computer's assistants find.
struct SkillsView: View {
  private struct Found: Decodable, Sendable { let skills: [Skill] }
  private struct Skill: Decodable, Sendable, Hashable {
    let owner: String
    let name: String
    let description: String
  }

  var body: some View {
    RemoteContent(request: .tool(.skills)) { (found: Found) in
      List(found.skills, id: \.self) { skill in
        VStack(alignment: .leading) {
          Text(skill.name)
          Text(skill.owner).font(.caption2).foregroundStyle(.secondary)
          Text(skill.description).font(.caption).foregroundStyle(.secondary).lineLimit(3)
        }
      }
      .overlay { if found.skills.isEmpty { ContentUnavailableView("No skills", systemImage: "book") } }
    }
    .themedScreen()
    .navigationTitle("Skills")
  }
}

/// What the app's data takes on the computer's disk, with the leftovers that can be removed.
struct StorageView: View {
  private struct Found: Decodable, Sendable {
    let total: Int
    let parts: [Part]
    let items: [Part]
  }
  private struct Part: Decodable, Sendable, Identifiable {
    let id: String
    let bytes: Int
  }

  @Environment(Session.self) private var session
  @State private var cleaning: Part?

  private static let names = [
    "conversations": String(localized: "Conversations"), "attachments": String(localized: "Attachments"), "agent-accounts": String(localized: "Assistant accounts"), "relays": String(localized: "Run output"),
    "simulator": String(localized: "Emulator setup"), "worktrees": String(localized: "Work copies"), "run_output": String(localized: "Run output"), "downloads": String(localized: "Downloads"),
    "previews": String(localized: "Previews"), "crash_reports": String(localized: "Crash reports"),
  ]

  var body: some View {
    RemoteContent(request: .tool(.storage(clean: nil))) { (found: Found) in
      List {
        LabeledContent("Total", value: size(found.total))
        Section("Used by") {
          ForEach(found.parts) { LabeledContent(Self.names[$0.id] ?? $0.id, value: size($0.bytes)) }
        }
        Section {
          ForEach(found.items) { item in
            LabeledContent(Self.names[item.id] ?? item.id) {
              Button(size(item.bytes)) { cleaning = item }.disabled(item.bytes == 0)
            }
          }
        } header: {
          Text("Can be removed")
        } footer: {
          Text(trustNote)
        }
      }
    }
    .themedScreen()
    .navigationTitle("Storage")
    .confirmationDialog(
      "Remove these files from your computer?", isPresented: Binding(get: { cleaning != nil }, set: { if !$0 { cleaning = nil } }),
      titleVisibility: .visible, presenting: cleaning
    ) { item in
      Button("Remove", role: .destructive) { Task { await session.perform(.tool(.storage(clean: item.id))) } }
    }
    .failureAlert()
  }

  private func size(_ bytes: Int) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file)
  }
}

/// Checking, previewing, restoring and undoing the computer's newest backup.
struct BackupToolsView: View {
  private struct Checked: Decodable, Sendable {
    let created: Int
    let sections: [String]
    let problems: Int
  }
  private struct Preview: Decodable, Sendable {
    let sections: [Section]
    struct Section: Decodable, Sendable, Hashable {
      let name: String
      let items: Int
      let replaces: Int
    }
  }
  private struct Undone: Decodable, Sendable { let files: Int }

  @Environment(Session.self) private var session
  @State private var checked: Checked?
  @State private var preview: Preview?
  @State private var message: String?
  @State private var busy = false
  @State private var asking: Asked?

  private enum Asked: Equatable {
    case replace, merge, undo
  }

  var body: some View {
    List {
      if let message { Text(message).foregroundStyle(.secondary) }
      SwiftUI.Section {
        Button("Check the newest backup", systemImage: "checkmark.seal") { run { try await check() } }
        if let checked {
          LabeledContent("Made", value: commitDate(checked.created))
          LabeledContent("Sections", value: String(checked.sections.count))
          LabeledContent("Problems", value: checked.problems == 0 ? String(localized: "None") : String(checked.problems))
        }
      }
      SwiftUI.Section("What a restore would change") {
        Button("Preview", systemImage: "eye") { run { preview = try await read(.preview, as: Preview.self) } }
        ForEach(preview?.sections ?? [], id: \.self) { section in
          LabeledContent(section.name, value: String(localized: "\(section.items) · replaces \(section.replaces)"))
        }
      }
      SwiftUI.Section {
        Button("Restore, replacing…", role: .destructive) { asking = .replace }
        Button("Restore, keeping what is there…") { asking = .merge }
        Button("Undo the last restore…") { asking = .undo }
      } footer: {
        Text("Secrets are not restored from the phone. Restart the app on your computer afterwards. \(trustNote)")
      }
    }
    .disabled(busy)
    .themedScreen()
    .navigationTitle("Backups")
    .confirmationDialog(
      asking == .undo ? "Take the last restore back?" : "Restore the newest backup on your computer?",
      isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }), titleVisibility: .visible, presenting: asking
    ) { choice in
      Button(choice == .undo ? "Undo restore" : "Restore", role: .destructive) {
        run {
          if choice == .undo {
            let undone = try await read(.undo, as: Undone.self)
            message = String(localized: "\(undone.files) files put back. Restart the app on your computer.")
          } else {
            _ = try await read(.restore(merge: choice == .merge), as: Preview.self)
            message = String(localized: "Restored. Restart the app on your computer.")
          }
        }
      }
    }
  }

  private func check() async throws {
    checked = try await read(.check, as: Checked.self)
  }

  private func read<Value: Decodable & Sendable>(_ command: BackupCommand, as type: Value.Type) async throws -> Value {
    guard let answer = try await session.read(.tool(.backup(command)), as: type) else { throw RemoteError.garbled }
    return answer.value
  }

  private func run(_ work: @escaping @MainActor () async throws -> Void) {
    Task {
      busy = true
      defer { busy = false }
      message = nil
      do {
        try await work()
      } catch {
        message = error.localizedDescription
      }
    }
  }
}

/// Takes the computer's project list out as a file, or adds the projects of such a file to it.
struct WorkspaceFileView: View {
  private struct Exported: Decodable, Sendable { let text: String }

  @Environment(Session.self) private var session
  @State private var exported: String?
  @State private var picking = false
  @State private var message: String?

  var body: some View {
    Form {
      if let message { Text(message).foregroundStyle(.secondary) }
      Section("Export") {
        if let exported {
          ShareLink(item: exported) { Label("Share the project list", systemImage: "square.and.arrow.up") }
        } else {
          Button("Read the project list") { Task { await export() } }
        }
      }
      Section {
        Button("Import a file…", systemImage: "square.and.arrow.down") { picking = true }
      } footer: {
        Text(trustNote)
      }
    }
    .themedScreen()
    .navigationTitle("Workspace file")
    .fileImporter(isPresented: $picking, allowedContentTypes: [.json, .plainText]) { result in
      Task { await load(result) }
    }
    .failureAlert()
  }

  private func export() async {
    do {
      exported = try await session.read(.tool(.workspaceExport), as: Exported.self)?.value.text
    } catch {
      message = error.localizedDescription
    }
  }

  private func load(_ result: Result<URL, Error>) async {
    guard let url = try? result.get() else { return }
    let scoped = url.startAccessingSecurityScopedResource()
    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
    // A workspace file is small; anything large is not one.
    guard let data = try? Data(contentsOf: url), data.count <= 4 << 20, let text = String(data: data, encoding: .utf8) else {
      message = String(localized: "That is not a workspace file.")
      return
    }
    if await session.perform(.tool(.workspaceImport(text: text))) { message = String(localized: "Imported.") }
  }
}
