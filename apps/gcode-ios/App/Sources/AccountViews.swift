import RemoteCore
import SwiftUI

/// How often a screen that waits for the computer asks again.
private let lookEvery = Duration.seconds(2)

private let trustNote = String(localized: "Changes need “Trust paired phones with everything” under Settings → Mobile on your computer.")

/// The GitHub, GitLab and Azure DevOps accounts of the computer.
struct HostingAccountsView: View {
  private struct Found: Decodable, Sendable {
    let accounts: [Account]
    let connecting: Bool
    let problem: String?
  }
  private struct Account: Decodable, Sendable, Identifiable {
    let key: String
    let label: String
    let provider: String
    let issue: String?
    var id: String { key }
  }

  @Environment(Session.self) private var session
  @State private var adding = false
  @State private var removing: Account?

  var body: some View {
    RemoteContent(request: .tool(.hostingAccounts(.list)), every: lookEvery) { (found: Found) in
      List {
        ForEach(found.accounts) { account in
          VStack(alignment: .leading) {
            Text(account.label)
            Text(account.provider).font(.caption).foregroundStyle(.secondary)
            if let issue = account.issue { Text(issue).font(.caption).foregroundStyle(.orange) }
          }
          .swipeActions { Button("Disconnect", role: .destructive) { removing = account } }
        }
        if found.connecting { HStack { ProgressView(); Text("Checking the token…") } }
        if let problem = found.problem { Text(problem).foregroundStyle(.orange) }
        Section {
          Button("Connect an account…", systemImage: "plus") { adding = true }
        } footer: {
          Text(trustNote)
        }
      }
    }
    .themedScreen()
    .navigationTitle("Git accounts")
    .sheet(isPresented: $adding) { ConnectAccountForm() }
    .confirmationDialog(
      "Disconnect this account?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
      titleVisibility: .visible, presenting: removing
    ) { account in
      Button("Disconnect", role: .destructive) { Task { await session.perform(.tool(.hostingAccounts(.disconnect(key: account.key)))) } }
    }
    .failureAlert()
  }
}

/// A personal access token for one of the services, sent to the computer, which checks and keeps it.
private struct ConnectAccountForm: View {
  @Environment(Session.self) private var session
  @Environment(\.dismiss) private var dismiss
  @State private var provider = "github"
  @State private var host = ""
  @State private var organization = ""
  @State private var token = ""

  var body: some View {
    NavigationStack {
      Form {
        Picker("Service", selection: $provider) {
          Text("GitHub").tag("github")
          Text("GitLab").tag("gitlab")
          Text("Azure DevOps").tag("azure")
        }
        if provider == "azure" {
          TextField("Organization", text: $organization)
        } else {
          TextField("Host (optional)", text: $host)
        }
        SecureField("Personal access token", text: $token)
      }
      .textInputAutocapitalization(.never)
      .autocorrectionDisabled()
      .themedScreen()
      .navigationTitle("Connect account")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) {
          Button("Connect") {
            Task {
              let command = HostingAccountCommand.connect(provider: provider, host: host, organization: organization, token: token)
              if await session.perform(.tool(.hostingAccounts(command))) { dismiss() }
            }
          }
          .disabled(token.isEmpty)
        }
      }
      .failureAlert()
    }
  }
}

/// The sign-ins of the assistants. Signing in happens in the computer's terminal, which is shown here.
struct AgentAccountsView: View {
  private struct Found: Decodable, Sendable { let assistants: [Assistant] }
  private struct Assistant: Decodable, Sendable, Identifiable {
    let id: String
    let name: String
    let accounts: [Account]
  }
  private struct Account: Decodable, Sendable, Identifiable {
    let id: String
    let name: String
    let selected: Bool
  }

  @Environment(Session.self) private var session
  @State private var terminal = false
  @State private var removing: Account?

  var body: some View {
    RemoteContent(request: .tool(.agentAccounts(.list)), every: lookEvery) { (found: Found) in
      List {
        ForEach(found.assistants) { assistant in
          Section(assistant.name) {
            row(String(localized: "Built-in sign-in"), agent: assistant.id, account: nil)
            ForEach(assistant.accounts) { account in
              row(account.selected ? String(localized: "\(account.name) (in use)") : account.name, agent: assistant.id, account: account.id)
                .swipeActions { Button("Remove", role: .destructive) { removing = account } }
            }
            Button("Add an account", systemImage: "plus") { send(.add(agent: assistant.id)) }
          }
        }
        Section {
          Button("Computer terminal", systemImage: "terminal") { terminal = true }
        } footer: {
          Text(trustNote)
        }
      }
    }
    .themedScreen()
    .navigationTitle("Assistant accounts")
    .navigationDestination(isPresented: $terminal) { ComputerTerminalView() }
    .confirmationDialog(
      "Remove this account and its sign-in?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
      titleVisibility: .visible, presenting: removing
    ) { account in
      Button("Remove", role: .destructive) { send(.remove(account: account.id), showsTerminal: false) }
    }
    .failureAlert()
  }

  private func row(_ title: String, agent: String, account: String?) -> some View {
    Menu(title) {
      Button("Sign in") { send(.signIn(agent: agent, account: account)) }
      Button("Sign out") { send(.signOut(agent: agent, account: account)) }
    }
  }

  private func send(_ command: AgentAccountCommand, showsTerminal: Bool = true) {
    Task {
      if await session.perform(.tool(.agentAccounts(command))) && showsTerminal { terminal = true }
    }
  }
}

/// The computer's own terminal: what it shows, a line to type and Ctrl+C.
struct ComputerTerminalView: View {
  private struct Found: Decodable, Sendable {
    let open: Bool
    let text: String
  }

  @Environment(Session.self) private var session
  @State private var line = ""

  var body: some View {
    RemoteContent(request: .tool(.computerTerminal(.look)), every: lookEvery) { (found: Found) in
      ScrollView {
        Text(found.open ? found.text : String(localized: "No terminal is open on your computer."))
          .font(.caption.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding()
      }
      .defaultScrollAnchor(.bottom)
    }
    .safeAreaInset(edge: .bottom) {
      HStack {
        TextField("Type a line", text: $line).textInputAutocapitalization(.never).autocorrectionDisabled().onSubmit(send)
        Button("Send", systemImage: "return", action: send)
        Button("Interrupt", systemImage: "xmark.octagon") { Task { await session.perform(.tool(.computerTerminal(.interrupt))) } }
      }
      .labelStyle(.iconOnly)
      .padding()
      .background(.bar)
    }
    .themedScreen()
    .navigationTitle("Computer terminal")
    .navigationBarTitleDisplayMode(.inline)
    .failureAlert()
  }

  private func send() {
    let text = line
    Task { if await session.perform(.tool(.computerTerminal(.line(text)))) { line = "" } }
  }
}

/// Making a simulator or emulator, and downloading what they run on.
struct DeviceSetupView: View {
  private struct Options: Decodable, Sendable {
    let ios: IOS?
    let android: Android?
    struct IOS: Decodable, Sendable { let runtimes: [Runtime] }
    struct Runtime: Decodable, Sendable, Identifiable {
      let id: String
      let name: String
      let kinds: [Named]
    }
    struct Android: Decodable, Sendable {
      let images: [Named]
      let profiles: [String]
    }
    struct Named: Decodable, Sendable, Identifiable {
      let id: String
      let name: String
    }
  }

  @Environment(Session.self) private var session
  @State private var name = ""
  @State private var runtime = ""
  @State private var kind = ""
  @State private var image = ""
  @State private var profile = ""
  @State private var version = ""
  @State private var package = ""
  @State private var message: String?
  @State private var terminal = false

  var body: some View {
    RemoteContent(request: .tool(.deviceSetup(.options))) { (options: Options) in
      Form {
        if let message { Text(message).foregroundStyle(.secondary) }
        Section("Name") { TextField("Device name", text: $name) }
        if let ios = options.ios {
          Section("New simulator") {
            Picker("Runtime", selection: $runtime) {
              Text("Choose").tag("")
              ForEach(ios.runtimes) { Text($0.name).tag($0.id) }
            }
            Picker("Model", selection: $kind) {
              Text("Choose").tag("")
              ForEach(ios.runtimes.first { $0.id == runtime }?.kinds ?? []) { Text($0.name).tag($0.id) }
            }
            Button("Create simulator") { create("ios", kind: kind, system: runtime) }.disabled(name.isEmpty || kind.isEmpty)
          }
          Section("Download an iOS runtime") {
            TextField("Version, such as 18.4 (empty for the newest)", text: $version)
            Button("Download") { download("ios", version) }
          }
        }
        if let android = options.android {
          Section("New emulator") {
            Picker("System image", selection: $image) {
              Text("Choose").tag("")
              ForEach(android.images) { Text($0.name).tag($0.id) }
            }
            Picker("Model", selection: $profile) {
              Text("Choose").tag("")
              ForEach(android.profiles, id: \.self) { Text($0).tag($0) }
            }
            Button("Create emulator") { create("android", kind: profile, system: image) }
              .disabled(name.isEmpty || profile.isEmpty || image.isEmpty)
          }
          Section("Download a system image") {
            TextField("system-images;android-36;google_apis;arm64-v8a", text: $package)
            Button("Download") { download("android", package) }.disabled(package.isEmpty)
          }
        }
        Section {
          Button("Computer terminal", systemImage: "terminal") { terminal = true }
        } footer: {
          Text(trustNote)
        }
      }
      .textInputAutocapitalization(.never)
      .autocorrectionDisabled()
    }
    .themedScreen()
    .navigationTitle("Set up devices")
    .navigationDestination(isPresented: $terminal) { ComputerTerminalView() }
    .failureAlert()
  }

  private func create(_ platform: String, kind: String, system: String) {
    Task {
      if await session.perform(.tool(.deviceSetup(.create(platform: platform, name: name, kind: kind, system: system)))) {
        message = String(localized: "Created \(name).")
      }
    }
  }

  private func download(_ platform: String, _ system: String) {
    Task { if await session.perform(.tool(.deviceSetup(.download(platform: platform, system: system)))) { terminal = true } }
  }
}

/// The designs of a project, board by board, drawn by the computer.
struct DesignsView: View {
  let project: String

  private struct Found: Decodable, Sendable { let designs: [Design] }
  private struct Design: Decodable, Sendable, Identifiable {
    let file: String
    let boards: [Board]
    var id: String { file }
  }
  private struct Board: Decodable, Sendable, Identifiable {
    let id: String
    let name: String?
  }

  var body: some View {
    RemoteContent(request: .tool(.design(project: project, .list))) { (found: Found) in
      List(found.designs) { design in
        Section(design.file) {
          ForEach(design.boards) { board in
            NavigationLink(board.name ?? board.id) { BoardView(project: project, file: design.file, board: board.id) }
          }
        }
      }
      .overlay { if found.designs.isEmpty { ContentUnavailableView("No designs", systemImage: "paintbrush") } }
    }
    .themedScreen()
    .navigationTitle("Designs")
    .navigationBarTitleDisplayMode(.inline)
  }
}

/// One board as a picture that can be zoomed and shared.
private struct BoardView: View {
  let project: String
  let file: String
  let board: String

  private struct Found: Decodable, Sendable { let picture: Data }

  @State private var scale = 1.0

  var body: some View {
    RemoteContent(request: .tool(.design(project: project, .board(file: file, board: board)))) { (found: Found) in
      if let picture = UIImage(data: found.picture) {
        ScrollView([.horizontal, .vertical]) {
          Image(uiImage: picture).resizable().scaledToFit().containerRelativeFrame(.horizontal) { width, _ in width * scale }
        }
        .gesture(MagnifyGesture().onChanged { scale = min(max($0.magnification, 1), 6) })
        .toolbar { ShareLink(item: Image(uiImage: picture), preview: SharePreview(board, image: Image(uiImage: picture))) }
      }
    }
    .themedScreen()
    .navigationTitle(board)
    .navigationBarTitleDisplayMode(.inline)
  }
}

/// What the computer's Spotify player plays, with its buttons.
struct SpotifyView: View {
  private struct Found: Decodable, Sendable {
    let playing: Bool?
    let title: String?
    let artist: String?
  }

  @Environment(Session.self) private var session

  var body: some View {
    RemoteContent(request: .tool(.spotify(.look)), every: lookEvery) { (found: Found) in
      VStack(spacing: 24) {
        if let title = found.title {
          VStack {
            Text(title).font(.title2)
            Text(found.artist ?? "").foregroundStyle(.secondary)
          }
          HStack(spacing: 48) {
            Button("Previous", systemImage: "backward.fill") { press(.previous) }
            Button("Play or pause", systemImage: found.playing == true ? "pause.fill" : "play.fill") { press(.toggle) }
            Button("Next", systemImage: "forward.fill") { press(.next) }
          }
          .labelStyle(.iconOnly)
          .font(.title)
        } else {
          ContentUnavailableView("Nothing is playing on your computer", systemImage: "music.note")
        }
      }
      .padding()
    }
    .themedScreen()
    .navigationTitle("Spotify")
    .failureAlert()
  }

  private func press(_ command: SpotifyCommand) {
    Task { await session.perform(.tool(.spotify(command))) }
  }
}
