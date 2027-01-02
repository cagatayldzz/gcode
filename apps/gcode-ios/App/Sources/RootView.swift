import RemoteCore
import SwiftUI

/// The areas of the app as tabs. Each is a split view, which is a list beside what is picked where there is room and one after
/// the other where there is not, so the tabs and what they show stay when the width changes.
struct RootView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase

  var body: some View {
    @Bindable var model = model
    TabView(selection: $model.navigation.destination) {
      ForEach(Destination.allCases.filter(offered), id: \.self) { destination in
        screen(destination)
          .tabItem { Label(destination.title, systemImage: destination.icon) }
          .tag(destination)
      }
    }
    .sheet(isPresented: $model.composing) {
      NewThreadView { model.navigation.open(.thread($0)) }
    }
    .failureAlert()
    // The list of conversations and projects, which every area needs, while the app is in front.
    // A change of the phone's network starts over at once, however long an absent computer was being left alone.
    .task(id: Looking(phase: phase, network: model.network.generation)) {
      while phase == .active && !Task.isCancelled {
        await session.refresh()
        model.observe(session)
        try? await Task.sleep(for: session.pause)
      }
    }
    .onChange(of: session.overview, initial: true) { arrive() }
    .onChange(of: model.link) { arrive() }
    // The computer lists the projects switched to as its recent ones.
    .onChange(of: model.navigation.project) { _, project in
      guard let project, session.supports(.openProject) else { return }
      Task { _ = try? await session.read(.managed(.open(project)), as: Nothing.self) }
    }
    .onChange(of: session.host, initial: true) { model.navigation.hide(unless: session.supports) }
    // Goes to the conversation of an opened notification, also one that started the app.
    .onChange(of: model.route, initial: true) { follow(model.route) }
  }

  private struct Looking: Equatable {
    let phase: ScenePhase
    let network: Int
  }

  private func offered(_ destination: Destination) -> Bool {
    session.offers(destination)
  }

  @ViewBuilder
  private func screen(_ destination: Destination) -> some View {
    switch destination {
    case .activity: ThreadListView()
    case .code: CodeView()
    case .git: GitView()
    case .terminal: TerminalsView()
    case .preview: PreviewView()
    case .browser: BrowserTabsView()
    case .notes: NotesView()
    case .devices: DevicesView()
    case .automations: AutomationsView()
    }
  }

  /// Follows an opened link once the computer's projects are known, and keeps a listed project selected.
  private func arrive() {
    guard let overview = session.overview else { return }
    if let link = model.link {
      model.link = nil
      if let project = link.project, !project.isEmpty, !overview.projects.contains(where: { $0.path == project }) {
        session.failure = String(localized: "That project is not open on your computer.")
      } else {
        model.navigation.open(link)
        model.navigation.hide(unless: session.supports)
      }
    }
    model.navigation.settle(on: overview.projects)
    // An extension switched off on the computer takes its tab away.
    if !offered(model.navigation.destination) { model.navigation.destination = .activity }
  }

  private func follow(_ route: AlertRoute?) {
    guard let route else { return }
    guard route.computer == session.pairing.pin else {
      // A notification of another saved computer switches to it, which then follows the route.
      guard model.catalog[route.computer] == nil else { return model.open(route) }
      model.route = nil
      session.failure = String(localized: "That notification is from a computer this phone is no longer paired with.")
      return
    }
    model.composing = false
    model.navigation.open(.thread(route.thread))
  }
}

extension Destination {
  var title: String {
    switch self {
    case .activity: String(localized: "Activity")
    case .code: String(localized: "Code")
    case .git: String(localized: "Git")
    case .terminal: String(localized: "Terminal")
    case .preview: String(localized: "Preview")
    case .browser: String(localized: "Browser")
    case .notes: String(localized: "Notes")
    case .devices: String(localized: "Devices")
    case .automations: String(localized: "Automations")
    }
  }

  var icon: String {
    switch self {
    case .activity: "bubble.left.and.bubble.right"
    case .code: "chevron.left.forwardslash.chevron.right"
    case .git: "arrow.triangle.branch"
    case .terminal: "terminal"
    case .preview: "globe"
    case .browser: "macwindow"
    case .notes: "note.text"
    case .devices: "iphone"
    case .automations: "calendar.badge.clock"
    }
  }
}

/// A list beside what is picked in it. Where only one fits, a pick covers the list and going back gives the pick up.
struct Split<Selection: Hashable, Sidebar: View, Detail: View>: View {
  @Binding var selection: Selection?
  /// What the detail says while nothing is picked.
  let empty: String
  @ViewBuilder let sidebar: () -> Sidebar
  @ViewBuilder let detail: (Selection) -> Detail

  @State private var column = NavigationSplitViewColumn.sidebar

  var body: some View {
    NavigationSplitView(preferredCompactColumn: $column) {
      sidebar()
    } detail: {
      if let selection {
        // Told apart by what is picked, so that another pick does not keep what was loaded.
        detail(selection).id(selection)
      } else {
        ContentUnavailableView(empty, systemImage: "sidebar.left")
      }
    }
    // A pick made elsewhere, such as from a conversation or a link, is not a row of this list, so the column is named.
    .onChange(of: selection, initial: true) { column = selection == nil ? .sidebar : .detail }
    .onChange(of: column) {
      if column == .sidebar { selection = nil }
    }
  }
}
