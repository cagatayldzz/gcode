import RemoteCore
import SwiftUI

/// The areas of the app as tabs. Each is a split view, which is a list beside what is picked where there is room and one after
/// the other where there is not, so the tabs and what they show stay when the width changes.
struct RootView: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @Environment(\.scenePhase) private var phase
  @Environment(\.horizontalSizeClass) private var sizeClass
  /// The area that was last open under More, which its tab leads back to.
  @State private var lastExtra: Destination?

  /// The areas with a tab of their own on a narrow screen. The others share one, under More.
  private static let primary: [Destination] = [.activity, .code, .git, .terminal]

  /// What a tab shows.
  private enum Tab: Hashable {
    case area(Destination)
    case more
  }

  var body: some View {
    @Bindable var model = model
    let offeredAreas = Destination.allCases.filter(offered)
    let extras = offeredAreas.filter { !Self.primary.contains($0) }
    // A wide screen has room for every area. One area alone needs no More.
    let grouped = sizeClass == .compact && extras.count > 1
    TabView(selection: tab(grouped: grouped, extras: extras)) {
      ForEach(grouped ? offeredAreas.filter(Self.primary.contains) : offeredAreas, id: \.self) { destination in
        screen(destination)
          .tabItem { Label(destination.title, image: destination.icon) }
          .tag(Tab.area(destination))
      }
      if grouped {
        more(extras)
          .tabItem { Label("More", image: "ellipsis") }
          .tag(Tab.more)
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
    // Before the first arrival, so that it settles on a project of the picked profile.
    .onChange(of: model.navigation.profile, initial: true) { session.chosenProfile = model.navigation.profile }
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

  /// The open tab, which follows where the user is, so that links and shortcuts reach the areas under More too.
  private func tab(grouped: Bool, extras: [Destination]) -> Binding<Tab> {
    Binding {
      let open = model.navigation.destination
      return grouped && extras.contains(open) ? .more : .area(open)
    } set: { picked in
      switch picked {
      case .area(let destination): model.navigation.destination = destination
      case .more:
        if !extras.contains(model.navigation.destination), let first = extras.first {
          model.navigation.destination = lastExtra.flatMap { extras.contains($0) ? $0 : nil } ?? first
        }
      }
    }
  }

  /// The areas without a tab of their own, one at a time under a row that picks between them.
  private func more(_ extras: [Destination]) -> some View {
    let open = model.navigation.destination
    let shown = extras.contains(open) ? open : lastExtra ?? extras[0]
    return VStack(spacing: 0) {
      ScrollView(.horizontal) {
        HStack(spacing: 8) {
          ForEach(extras, id: \.self) { destination in
            Button {
              model.navigation.destination = destination
            } label: {
              Label {
                Text(destination.title)
              } icon: {
                // The tab bar takes the drawing's own size; beside a pill's small text it is scaled down.
                Image(destination.icon).resizable().frame(width: 16, height: 16)
              }
                .font(.footnote.weight(.medium))
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .foregroundStyle(destination == shown ? Color.white : Color.primary)
                .background(destination == shown ? Color.blue : Color.card, in: Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(destination == shown ? .isSelected : [])
          }
        }
        .padding(.horizontal)
        .padding(.vertical, 8)
      }
      .scrollIndicators(.hidden)
      .background(Color.canvas)
      screen(shown)
    }
    .onChange(of: shown, initial: true) { lastExtra = shown }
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
        // A link into another profile's project moves to that profile, or settling would lead away from it again.
        if let project = link.project, !session.projects.contains(where: { $0.path == project }),
          let other = overview.projects.first(where: { $0.path == project })?.profiles?.first
        {
          model.navigation.pick(profile: other)
          session.chosenProfile = other
        }
        model.navigation.open(link)
        model.navigation.hide(unless: session.supports)
      }
    }
    model.navigation.settle(on: session.projects)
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

  /// The drawing in the asset catalog: the Lucide icon the desktop app shows for the same area.
  var icon: String {
    switch self {
    case .activity: "radar"
    case .code: "layout-grid"
    case .git: "git-branch"
    case .terminal: "terminal"
    case .preview: "globe"
    case .browser: "app-window"
    case .notes: "notebook-pen"
    case .devices: "smartphone"
    case .automations: "calendar-clock"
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
      // Only the list carries the profile button, so that it never covers what is picked, such as a message box.
      sidebar()
        .safeAreaInset(edge: .bottom, alignment: .leading, spacing: 0) { ProfileButton() }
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
