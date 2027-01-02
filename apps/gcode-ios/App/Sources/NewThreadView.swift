import RemoteCore
import SwiftUI

/// Starts a conversation in one of the computer's projects.
struct NewThreadView: View {
  /// The project to start in; nil takes the one that is open.
  var preselected: String? = nil
  /// Opens the conversation that was started.
  let started: (String) -> Void

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var project = ""
  @State private var text = ""
  /// What is selected in that field, which dictated words replace.
  @State private var selection: Range<Int>?
  @State private var sending = false
  /// What the picked project can be started with; nil until it is read, and on a computer that does not tell.
  @State private var options: StartOptions?
  @State private var choice: StartChoice?
  @State private var unread: String?
  /// Raised to read the options again, after a failure or a refused start.
  @State private var reading = 0

  var body: some View {
    NavigationStack {
      Form {
        // With several computers, which one will do the work is said before anything is started.
        if model.catalog.hosts.count > 1, let computer = model.catalog.current?.title {
          LabeledContent("Runs on", value: computer)
        }
        Picker("Project", selection: $project) {
          ForEach(session.overview?.projects ?? []) { Text($0.name).tag($0.path) }
        }
        PromptField(title: String(localized: "What should be done?"), text: $text, selection: $selection)
          .lineLimit(4...12)
        DictationButton(text: $text, selection: selection)
        if session.supports(.submit) && !project.isEmpty {
          Section("Attachments") {
            AttachmentList(place: .project(project))
            AttachButton(place: .project(project))
          }
        }
        if !session.supports(.startOptions) {
          if session.supports(.start) {
            Text("Your computer starts it with its own settings. Update the app there to choose them here.").font(.footnote)
          }
        } else if let options, let picked = choice {
          StartChoiceSection(options: options, choice: Binding(get: { choice ?? picked }, set: { choice = $0 }))
        } else if let unread {
          Label(unread, systemImage: "exclamationmark.triangle")
          Button("Try again") { reading += 1 }
        } else if !project.isEmpty {
          ProgressView()
        }
        // The computer may have been replaced by an earlier version while this sheet was open.
        if !session.supports(.start) {
          UnsupportedNote(String(localized: "start conversations"))
        }
      }
      .themedScreen()
      .navigationTitle("New conversation")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Start") { start() }
            .disabled(sending || !session.supports(.start) || !ready || project.isEmpty || !written)
        }
      }
      .failureAlert()
      .task(id: "\(reading) \(project)") { await readOptions() }
      // Each project keeps what was written for it, also after the sheet is closed.
      .onChange(of: project) { text = model.navigation.newDraft(in: project) }
      // Another project's options say nothing about this one.
      .onChange(of: project) { options = nil }
      .onChange(of: text) { model.navigation.setNewDraft(text, in: project) }
      .onAppear {
        if project.isEmpty {
          let listed = session.overview?.projects ?? []
          let current = listed.first { $0.path == preselected ?? model.navigation.project }
          project = (current ?? listed.first)?.path ?? ""
          text = model.navigation.newDraft(in: project)
        }
      }
    }
  }

  private var tray: AttachmentTray { session.tray(for: .project(project)) }

  /// Whether there is something to start with: words or files, and every file arrived.
  private var written: Bool {
    tray.ready && !(tray.isEmpty && text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
  }

  /// Starts the conversation, with the files that were added when there are any.
  private func begin(_ picked: StartChoice?) async -> String? {
    guard !tray.isEmpty else { return await session.start(project: project, text: text, choice: picked) }
    do {
      let started = try await tray.submit(to: .project(project), text: text, choice: picked, session: session)
      await session.refresh()
      return started.thread
    } catch {
      session.failure = error.localizedDescription
      return nil
    }
  }

  /// Whether what would be started is on screen and can be started. A computer that does not tell needs nothing.
  private var ready: Bool {
    guard session.supports(.startOptions) else { return true }
    guard let options, let choice else { return false }
    return options.problem(with: choice) == nil
  }

  /// Reads what the project can be started with and keeps the earlier pick where it is still offered.
  private func readOptions() async {
    guard session.supports(.startOptions), !project.isEmpty else { return }
    unread = nil
    do {
      let read = try await session.read(.startOptions(project: project), as: StartOptions.self)
      // An answer for a project that was left is dropped.
      guard !Task.isCancelled, let read else { return }
      options = read.value
      choice = read.value.choice(keeping: choice)
    } catch {
      guard !Task.isCancelled else { return }
      options = nil
      unread = error.localizedDescription
    }
  }

  private func start() {
    sending = true
    // Nothing is named to a computer that did not offer it.
    let picked = session.supports(.startOptions) ? choice : nil
    Task {
      if let thread = await begin(picked) {
        model.navigation.setNewDraft("", in: project)
        dismiss()
        started(thread)
      } else {
        // The choice may be stale, so what the computer offers is read again.
        reading += 1
      }
      sending = false
    }
  }
}
