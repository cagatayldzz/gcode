import RemoteCore
import SwiftUI

/// What this device chooses for itself, the paired computer with what it can show about itself, and the way to leave it.
struct SettingsView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var confirming = false
  /// Whether iOS shows the app's notifications, and whether switching them on was just refused.
  @State private var allowed = true
  @State private var refused = false
  /// The profile and period chosen for the computer's screens, shared by them while the settings are open.
  @State private var host = HostSummary()
  @AppStorage(Appearance.key) private var appearance = Appearance.system

  /// The state of the connection in a few words. A refused pairing is told apart from a computer that does not answer.
  private var status: String {
    guard let observation = session.observation, observation.state != .reachable else { return "Connected" }
    return observation.state.title
  }

  var body: some View {
    NavigationStack {
      Form {
        Section("This device") {
          Picker("Appearance", selection: $appearance) {
            ForEach(Appearance.allCases, id: \.self) { Text($0.title).tag($0) }
          }
          NavigationLink("Keyboard shortcuts") { ShortcutsScreen() }
        }
        if session.supports(.usage) || session.supports(.settings) || session.supports(.extensions) {
          Section("On your computer") {
            if session.supports(.extensions) {
              NavigationLink("Extensions") { ExtensionsScreen() }
            }
            if session.supports(.usage) {
              NavigationLink("Usage and limits") { UsageScreen(host: host) }
            }
            if session.supports(.settings) {
              NavigationLink("Settings") { HostSettingsScreen(host: host) }
            }
          }
        }
        Section("Computer") {
          LabeledContent("Name", value: model.catalog.current?.title ?? "")
          NavigationLink("Computers") { ComputersView() }
          NavigationLink("Connection diagnostics") { ConnectionDiagnosticsView(computer: session.pairing.pin) }
          ForEach(session.pairing.hosts, id: \.self) { Text($0) }
          LabeledContent("Port", value: String(session.pairing.port))
        }
        Section {
          LabeledContent("Status", value: status)
        } footer: {
          Text("The app on the computer must be running and awake. Away from home, a private network such as Tailscale reaches it.")
        }
        notifications
        PushSettingsSection()
        DictationSettingsSection()
        Section {
          Button("Remove this computer", role: .destructive) { confirming = true }
        }
      }
      .navigationTitle("Settings")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
      .preferredColorScheme(appearance.scheme)
      .task { allowed = await model.notificationsAllowed() }
      .confirmationDialog("Remove this computer?", isPresented: $confirming, titleVisibility: .visible) {
        Button("Remove", role: .destructive) {
          let computer = session.pairing.pin
          dismiss()
          model.remove(computer)
        }
      } message: {
        Text("Its pairing and the drafts kept for it are deleted from this phone.")
      }
    }
  }

  private var notifications: some View {
    Section {
      Toggle("Notifications", isOn: Binding(get: { model.notifies }, set: { toggle($0) }))
      if refused || (model.notifies && !allowed), let settings = URL(string: UIApplication.openNotificationSettingsURLString) {
        Text("Notifications are off for this app in iOS Settings.").font(.footnote).foregroundStyle(.orange)
        Link("Open iOS Settings", destination: settings)
      }
    } footer: {
      Text(
        "Tells you about waiting requests and finished work. The phone asks your computer itself when iOS lets it, so a notification "
          + "can be late or not come, and none comes while the app is swiped away. No server is involved and no conversation text is shown.")
    }
  }

  private func toggle(_ on: Bool) {
    Task {
      refused = !(await model.setNotifications(on))
      allowed = await model.notificationsAllowed()
    }
  }
}
