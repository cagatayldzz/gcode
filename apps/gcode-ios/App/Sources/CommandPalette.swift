import RemoteCore
import SwiftUI

/// Every screen about the computer, found by typing a few letters of its name.
struct CommandPalette: View {
  @Environment(Session.self) private var session
  @State private var query = ""

  private struct Command: Identifiable {
    let title: String
    let capability: Capability
    let screen: () -> AnyView
    var id: String { title }
  }

  private var commands: [Command] {
    [
      Command(title: String(localized: "Running commands"), capability: .runningCommands) { AnyView(RunningCommandsView()) },
      Command(title: String(localized: "Notification history"), capability: .notices) { AnyView(NoticesView()) },
      Command(title: String(localized: "Computer terminal"), capability: .computerTerminal) { AnyView(ComputerTerminalView()) },
      Command(title: String(localized: "Profiles"), capability: .profiles) { AnyView(ProfilesView()) },
      Command(title: String(localized: "Git accounts"), capability: .hostingAccounts) { AnyView(HostingAccountsView()) },
      Command(title: String(localized: "Assistant accounts"), capability: .agentAccounts) { AnyView(AgentAccountsView()) },
      Command(title: String(localized: "Trusted projects"), capability: .trustList) { AnyView(TrustListView()) },
      Command(title: String(localized: "Secrets"), capability: .secrets) { AnyView(SecretsView()) },
      Command(title: String(localized: "Skills"), capability: .skills) { AnyView(SkillsView()) },
      Command(title: String(localized: "Storage"), capability: .storage) { AnyView(StorageView()) },
      Command(title: String(localized: "Backups"), capability: .backup) { AnyView(BackupToolsView()) },
      Command(title: String(localized: "Workspace file"), capability: .workspaceExport) { AnyView(WorkspaceFileView()) },
      Command(title: String(localized: "Set up devices"), capability: .deviceSetup) { AnyView(DeviceSetupView()) },
      Command(title: String(localized: "Spotify"), capability: .spotify) { AnyView(SpotifyView()) },
    ]
    .filter { session.supports($0.capability) && (query.isEmpty || $0.title.localizedStandardContains(query)) }
  }

  var body: some View {
    List(commands) { command in
      NavigationLink(command.title) { command.screen() }
    }
    .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Search commands")
    .themedScreen()
    .navigationTitle("Commands")
    .navigationBarTitleDisplayMode(.inline)
  }
}
