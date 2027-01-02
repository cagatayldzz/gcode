import RemoteCore
import SwiftUI

/// The notes of the current project, searched on the computer, beside the one that is open.
struct NotesView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @State private var query = ""
  /// The rows and the project they were read for.
  @State private var listed: (project: String, rows: [NoteList.Row])?
  @State private var problem: String?

  var body: some View {
    @Bindable var model = model
    Split(selection: $model.navigation.selections.note, empty: String(localized: "Pick a note")) {
      ZStack {
        if let project = model.navigation.project {
          list(of: project)
        } else {
          ContentUnavailableView("No project", systemImage: "folder")
        }
      }
      .modifier(ProjectMenu())
    } detail: { note in
      NoteView(ref: note)
    }
  }

  private func list(of project: String) -> some View {
    @Bindable var model = model
    // Only the rows of the project on screen, not of the one just left.
    let rows = listed?.project == project ? listed?.rows : nil
    return List(selection: $model.navigation.selections.note) {
      if let problem {
        Label(problem, systemImage: "wifi.exclamationmark").font(.footnote).foregroundStyle(.orange)
      }
      if let rows {
        if rows.isEmpty {
          Text(query.isEmpty ? "No notes yet" : "No note has this text.").foregroundStyle(.secondary)
        }
        ForEach(rows) { row in
          NavigationLink(value: NoteRef(project: project, id: row.id)) {
            VStack(alignment: .leading) {
              Label(row.title.isEmpty ? String(localized: "New note") : row.title, systemImage: row.pinned ? "pin.fill" : "note.text")
              Text(row.preview.isEmpty ? String(localized: "No description") : row.preview).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
          }
          .accessibilityValue(row.pinned ? "Pinned" : "")
        }
      } else if problem == nil {
        ProgressView()
      }
    }
    .searchable(text: $query, prompt: "Search notes")
    .toolbar {
      ToolbarItem(placement: .primaryAction) {
        Button("New note", systemImage: "square.and.pencil") {
          let note = NoteRef(project: project, id: UUID().uuidString)
          model.navigation.setNoteDraft(NoteDraft(), of: note)
          model.navigation.selections.note = note
        }
        .disabled(!session.supports(.createnote))
      }
    }
    .refreshable { await read(project) }
    // Notes are written on the computer too, so the list is read again while on screen.
    .task(id: Reading(project: project, query: query, phase: phase, reload: model.reload)) {
      while phase == .active && !Task.isCancelled {
        await read(project)
        try? await Task.sleep(for: .seconds(5))
      }
    }
  }

  private struct Reading: Equatable {
    let project: String
    let query: String
    let phase: ScenePhase
    let reload: Int
  }

  private func read(_ project: String) async {
    do {
      let answer = try await session.read(.notes(project: project, query: query), as: NoteList.self)
      if let answer, !Task.isCancelled { listed = (project, answer.value.notes) }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }
}

/// One note. What is written stays on the phone until it is saved, and a note that changed on the computer meanwhile is only
/// overwritten when the user says so.
private struct NoteView: View {
  let ref: NoteRef

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  /// The note as the computer has it; nil before it was read, or when it has none.
  @State private var saved: Note?
  /// Whether the computer has said that there is no such note.
  @State private var gone = false
  @State private var problem: String?
  @State private var saving = false
  @State private var deleting = false

  private var draft: NoteDraft? { model.navigation.noteDraft(of: ref) }
  private var conflicted: Bool { (saved != nil || gone) && draft?.conflicts(with: saved) == true }
  private var ready: Bool { saved != nil || draft != nil }

  var body: some View {
    Form {
      if let problem {
        Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
      }
      if conflicted { conflict }
      if ready {
        TextField("Title", text: field(\.title, saved?.title) { NoteDraft.writing(over: saved, draft, title: $0) })
          .font(.headline)
        TextEditor(text: field(\.text, saved?.text) { NoteDraft.writing(over: saved, draft, text: $0) })
          .frame(minHeight: 240)
          .accessibilityLabel("Description")
      } else if gone {
        Text("This note is not on the computer any more.").foregroundStyle(.secondary)
      } else if problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle("Note")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItemGroup(placement: .primaryAction) {
        if let saved {
          Button(saved.pinned ? "Unpin" : "Pin", systemImage: saved.pinned ? "pin.slash" : "pin") {
            Task { await send(.pinNote(ref, pinned: !saved.pinned)) }
          }
          Button("Delete", systemImage: "trash", role: .destructive) { deleting = true }
        }
        Button("Save") { Task { await save() } }
          .disabled(draft == nil || conflicted || saving)
      }
    }
    .confirmationDialog("Delete this note?", isPresented: $deleting, titleVisibility: .visible) {
      Button("Delete", role: .destructive) { Task { await delete() } }
    }
    .task(id: Reading(phase: phase, reload: model.reload)) {
      while phase == .active && !Task.isCancelled {
        await read()
        try? await Task.sleep(for: .seconds(5))
      }
    }
    .onDisappear { model.keepNavigation() }
    .onChange(of: phase) { model.keepNavigation() }
  }

  /// Both sides of a change made in two places.
  private var conflict: some View {
    Section(saved == nil ? "Deleted on your computer" : "Changed on your computer") {
      if let saved {
        Text(saved.title).bold()
        Text(saved.text).lineLimit(8)
        Button("Keep what I wrote") {
          // Saved over the version shown here, and over no other.
          if var mine = draft {
            mine.base = saved.revision
            model.navigation.setNoteDraft(mine, of: ref)
            Task { await save() }
          }
        }
      }
      Button("Save mine as a new note") { saveCopy() }
      Button("Discard what I wrote", role: .destructive) { discard() }
    }
  }

  private func field(_ key: KeyPath<NoteDraft, String>, _ fallback: String?, write: @escaping (String) -> NoteDraft) -> Binding<String> {
    Binding(
      get: { draft?[keyPath: key] ?? fallback ?? "" },
      set: { value in
        if value != (draft?[keyPath: key] ?? fallback ?? "") { model.navigation.setNoteDraft(write(value), of: ref) }
      })
  }

  private struct Reading: Equatable {
    let phase: ScenePhase
    let reload: Int
  }

  private func read() async {
    // A note that was never saved is not on the computer yet.
    if saved == nil, let draft, draft.base == nil { return }
    do {
      let answer = try await session.read(.note(ref), as: NoteReply.self)
      guard !Task.isCancelled else { return }
      (saved, gone, problem) = (answer?.value.note ?? saved, false, nil)
    } catch RemoteError.refused(let reason) {
      // Also said when Notes is switched off, which keeps what is on screen.
      if !Task.isCancelled { problem = reason }
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  /// Sends a change and takes over what the computer answers; nil when it failed.
  @discardableResult
  private func send(_ request: Request) async -> NoteReply? {
    do {
      guard let reply = try await session.read(request, as: NoteReply.self)?.value else { return nil }
      problem = nil
      if reply.note != nil || reply.isConflict { (saved, gone) = (reply.note, reply.note == nil) }
      return reply
    } catch {
      problem = error.localizedDescription
      return nil
    }
  }

  private func save() async {
    guard let sent = draft, !saving else { return }
    saving = true
    defer { saving = false }
    guard let reply = await send(sent.saving(ref)), !reply.isConflict, let note = reply.note else { return }
    model.navigation.setNoteDraft(draft?.remaining(after: sent, saved: note), of: ref)
    model.keepNavigation()
  }

  private func delete() async {
    guard let shown = saved else { return }
    guard let reply = await send(.deleteNote(ref, revision: shown.revision)) else { return }
    if reply.isConflict {
      problem = String(localized: "The note was changed on your computer, so it was not deleted.")
    } else {
      discard()
      model.navigation.selections.note = nil
    }
  }

  private func saveCopy() {
    guard var mine = draft else { return }
    mine.base = nil
    let copy = NoteRef(project: ref.project, id: UUID().uuidString)
    model.navigation.setNoteDraft(mine, of: copy)
    model.navigation.setNoteDraft(nil, of: ref)
    model.navigation.selections.note = copy
  }

  private func discard() {
    model.navigation.setNoteDraft(nil, of: ref)
    model.keepNavigation()
    if gone { model.navigation.selections.note = nil }
  }
}

/// The computer's extensions, switched from here.
struct ExtensionsScreen: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var listed: [ExtensionList.Entry]?
  @State private var problem: String?

  var body: some View {
    Form {
      if let problem {
        Label(problem, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.orange)
      }
      if let listed {
        section(String(localized: "Enabled"), listed.filter(\.enabled))
        section(String(localized: "Available"), listed.filter { !$0.enabled })
      } else if problem == nil {
        ProgressView()
      }
    }
    .themedScreen()
    .navigationTitle("Extensions")
    .refreshable { await read() }
    .task(id: model.reload) { await read() }
  }

  private func section(_ title: String, _ entries: [ExtensionList.Entry]) -> some View {
    Section(title) {
      ForEach(entries) { entry in
        Toggle(isOn: Binding(get: { entry.enabled }, set: { toggle(entry, $0) })) {
          VStack(alignment: .leading) {
            Text(entry.name)
            Text(entry.description).font(.caption).foregroundStyle(.secondary)
            if entry.recommended && !entry.enabled {
              Text("Recommended by this project").font(.caption).foregroundStyle(.green)
            }
            if entry.restartDue {
              Text("Restart the app on your computer to apply.").font(.caption).foregroundStyle(.orange)
            } else if let requirement = entry.requirement {
              Text(requirement).font(.caption).foregroundStyle(.secondary)
            }
          }
        }
        .disabled(!entry.switchable || !session.supports(.toggle))
      }
    }
  }

  private func toggle(_ entry: ExtensionList.Entry, _ enabled: Bool) {
    Task {
      await session.perform(.toggle(extension: entry.id, enabled: enabled))
      await read()
      // The tabs follow what runs.
      await session.refresh()
    }
  }

  private func read() async {
    do {
      let answer = try await session.read(.extensions(project: model.navigation.project), as: ExtensionList.self)
      if let answer { listed = answer.value.extensions }
      problem = nil
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }
}
