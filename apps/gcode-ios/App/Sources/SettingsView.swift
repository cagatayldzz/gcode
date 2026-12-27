import RemoteCore
import SwiftUI

/// The paired computer and the way to leave it.
struct SettingsView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var confirming = false

  var body: some View {
    NavigationStack {
      Form {
        Section("Computer") {
          ForEach(session.pairing.hosts, id: \.self) { Text($0) }
          LabeledContent("Port", value: String(session.pairing.port))
        }
        Section {
          LabeledContent("Status", value: session.problem == nil ? "Connected" : session.outdated ? "Update needed" : "Not reachable")
        } footer: {
          Text("The app on the computer must be running and awake. Away from home, a private network such as Tailscale reaches it.")
        }
        Section {
          Button("Unpair", role: .destructive) { confirming = true }
        }
      }
      .navigationTitle("Settings")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
      .confirmationDialog("Unpair this computer?", isPresented: $confirming, titleVisibility: .visible) {
        Button("Unpair", role: .destructive) {
          dismiss()
          model.unpair()
        }
      }
    }
  }
}
