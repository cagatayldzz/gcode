import RemoteCore
import SwiftUI

/// Starts a conversation in one of the computer's projects.
struct NewThreadView: View {
  /// Opens the conversation that was started.
  let started: (String) -> Void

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
      }
      .navigationTitle("New conversation")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Start") { start() }
            .disabled(sending || project.isEmpty || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
      }
      .failureAlert()
      .onAppear {
        if project.isEmpty { project = session.overview?.projects.first?.path ?? "" }
      }
    }
  }

  private func start() {
    sending = true
    Task {
      if let thread = await session.start(project: project, text: text) {
        dismiss()
        started(thread)
      }
      sending = false
    }
  }
}
