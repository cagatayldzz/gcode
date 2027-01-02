import RemoteCore
import SwiftUI

/// What this device chooses for itself, the paired computer with what it can show about itself, and the way to leave it.
struct SettingsView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @Environment(\.openURL) private var openURL
  @State private var confirming = false
  /// Whether iOS shows the app's notifications, and whether switching them on was just refused.
  @State private var allowed = true
  @State private var refused = false
  /// The profile and period chosen for the computer's screens, shared by them while the settings are open.
  @State private var host = HostSummary()
  @AppStorage(Appearance.key) private var appearance = Appearance.system

  /// The state of the connection in a few words. A refused pairing is told apart from a computer that does not answer.
  private var status: String {
    guard let observation = session.observation, observation.state != .reachable else { return String(localized: "Connected") }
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
        if session.supports(.runningCommands) || session.supports(.notices) || session.supports(.feedback) {
          Section("Activity on your computer") {
            if session.supports(.runningCommands) { NavigationLink("Running commands") { RunningCommandsView() } }
            if session.supports(.notices) { NavigationLink("Notification history") { NoticesView() } }
            if session.supports(.feedback) { Button("Send feedback…") { Task { await feedback() } } }
          }
        }
        Section("Computer") {
          LabeledContent("Name", value: model.catalog.current?.title ?? "")
          LabeledContent("Status", value: status)
          if session.supports(.trustList) {
            NavigationLink("Manage your computer") { ManageComputerView() }
          }
          NavigationLink("Computers") { ComputersView() }
          NavigationLink("Connection diagnostics") { ConnectionDiagnosticsView(computer: session.pairing.pin) }
        }
        notifications
        PushSettingsSection()
        DictationSettingsSection()
        Section {
          Button("Remove this computer", role: .destructive) { confirming = true }
        } footer: {
          Text("The app on the computer must be running and awake. Away from home, a private network such as Tailscale reaches it.")
        }
      }
      .themedScreen()
      .navigationTitle("Settings")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done") { dismiss() }
        }
      }
      .preferredColorScheme(appearance.scheme)
      .task {
        // The computer's screens start with the profile picked on the phone.
        host.choose(profile: session.shownProfile?.id)
        allowed = await model.notificationsAllowed()
      }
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

  /// Opens the computer's feedback address here, where the user reads it before sending anything.
  private func feedback() async {
    struct Address: Decodable, Sendable { let url: URL }
    if let answer = try? await session.read(.tool(.feedback), as: Address.self) { openURL(answer.value.url) }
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
        String(localized: "Tells you about waiting requests and finished work. The phone asks your computer itself when iOS lets it, so a notification can be late or not come, and none comes while the app is swiped away. No server is involved and no conversation text is shown."))
    }
  }

  private func toggle(_ on: Bool) {
    Task {
      refused = !(await model.setNotifications(on))
      allowed = await model.notificationsAllowed()
    }
  }
}

/// The computer's own pages, apart from the settings of this phone so that neither list is long.
private struct ManageComputerView: View {
  @Environment(Session.self) private var session

  var body: some View {
    Form {
      Section {
        NavigationLink("Search commands") { CommandPalette() }
      }
      Section("Accounts") {
        if session.supports(.profiles) { NavigationLink("Profiles") { ProfilesView() } }
        if session.supports(.hostingAccounts) { NavigationLink("Git accounts") { HostingAccountsView() } }
        if session.supports(.agentAccounts) { NavigationLink("Assistant accounts") { AgentAccountsView() } }
      }
      Section("Projects and data") {
        NavigationLink("Trusted projects") { TrustListView() }
        if session.supports(.secrets) { NavigationLink("Secrets") { SecretsView() } }
        if session.supports(.skills) { NavigationLink("Skills") { SkillsView() } }
        if session.supports(.storage) { NavigationLink("Storage") { StorageView() } }
        if session.supports(.workspaceExport) { NavigationLink("Workspace file") { WorkspaceFileView() } }
      }
      Section("Tools") {
        if session.supports(.computerTerminal) { NavigationLink("Computer terminal") { ComputerTerminalView() } }
        if session.supports(.deviceSetup) { NavigationLink("Set up devices") { DeviceSetupView() } }
        if session.supports(.spotify) { NavigationLink("Spotify") { SpotifyView() } }
      }
    }
    .themedScreen()
    .navigationTitle("Manage your computer")
    .navigationBarTitleDisplayMode(.inline)
  }
}
