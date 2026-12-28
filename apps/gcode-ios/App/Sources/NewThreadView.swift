import RemoteCore
import SwiftUI

/// Starts a conversation in one of the computer's projects.
struct NewThreadView: View {
  /// Opens the conversation that was started.
  let started: (String) -> Void

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var project = ""
  @State private var text = ""
  @State private var sending = false

  var body: some View {
    NavigationStack {
      Form {
        Picker("Project", selection: $project) {
          ForEach(session.overview?.projects ?? []) { Text($0.name).tag($0.path) }
        }
        TextField("What should be done?", text: $text, axis: .vertical)
          .lineLimit(4...12)
        // The computer may have been replaced by an earlier version while this sheet was open.
        if !session.supports(.start) {
          UnsupportedNote("start conversations")
        }
      }
      .navigationTitle("New conversation")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Start") { start() }
            .disabled(sending || !session.supports(.start) || project.isEmpty || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
      }
      .failureAlert()
      // Each project keeps what was written for it, also after the sheet is closed.
      .onChange(of: project) { text = model.navigation.newDraft(in: project) }
      .onChange(of: text) { model.navigation.setNewDraft(text, in: project) }
      .onAppear {
        if project.isEmpty {
          let listed = session.overview?.projects ?? []
          let current = listed.first { $0.path == model.navigation.project }
          project = (current ?? listed.first)?.path ?? ""
          text = model.navigation.newDraft(in: project)
        }
      }
    }
  }

  private func start() {
    sending = true
    Task {
      if let thread = await session.start(project: project, text: text) {
        model.navigation.setNewDraft("", in: project)
        dismiss()
        started(thread)
      }
      sending = false
    }
  }
}
