import RemoteCore
import SwiftUI

/// The entry point: pairing first, then the conversations.
@main
struct MobileApp: App {
  @UIApplicationDelegateAdaptor private var delegate: PushDelegate
  @State private var model = AppModel()
  @Environment(\.scenePhase) private var phase
  @AppStorage(Appearance.key) private var appearance = Appearance.system
  /// A link that was opened and waits for the user's consent.
  @State private var offered: Pairing?

  var body: some Scene {
    // Read here, since the background task runs apart from the interface.
    let model = model
    return WindowGroup {
      Group {
        if let session = model.session {
          // A new pairing rebuilds the screens, so that the path, sheets and loaded text of the old computer are gone.
          RootView()
            .environment(session)
            .id(session.id)
        } else if model.catalog.hosts.isEmpty {
          PairingView()
        } else {
          // Computers are saved and none is chosen, such as after the one in use was removed.
          NavigationStack { ComputersView() }
        }
      }
      .environment(model)
      .tint(.brand)
      .preferredColorScheme(appearance.scheme)
      // A launch straight into the foreground changes no phase.
      .task { if phase != .background { model.network.start() } }
      .onChange(of: phase) {
        if phase != .active { model.keepNavigation() }
        if phase != .inactive { Task { await model.sceneChanged(toBackground: phase == .background) } }
      }
      // The Live Activity follows the list while the app is in front.
      .onChange(of: model.session?.overview) { Task { await model.push.show(model.session?.overview) } }
      .onChange(of: model.push.status) { Task { await model.push.show(model.session?.overview) } }
      // Any page or message can open such a link, so it never pairs by itself. One to a place only chooses what is shown.
      .onOpenURL { url in
        if let place = DeepLink(url) {
          if model.session != nil { model.link = place }
        } else {
          offered = Pairing(link: url.absoluteString)
        }
      }
      .confirmationDialog(
        "Pair with this computer?", isPresented: Binding(get: { offered != nil }, set: { if !$0 { offered = nil } }),
        titleVisibility: .visible, presenting: offered
      ) { pairing in
        Button("Pair") { model.pair(pairing) }
      } message: { pairing in
        Text("\(pairing.hosts.first ?? "") will see what you write here. Only continue with a code from your own computer.")
      }
    }
    .commands {
      CommandMenu("Go") {
        ForEach(Array(Destination.allCases.enumerated()), id: \.element) { index, destination in
          Button(destination.title) { model.navigation.destination = destination }
            .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")), modifiers: .command)
            .disabled(model.session.map { !$0.offers(destination) } ?? true)
        }
        Divider()
        Button("New Conversation") { model.composing = true }
          .keyboardShortcut("n", modifiers: .command)
          .disabled(!(model.session?.supports(.start) ?? false))
        Button("Refresh") { model.refresh() }
          .keyboardShortcut("r", modifiers: .command)
          .disabled(model.session == nil)
      }
    }
    .backgroundTask(.appRefresh(BackgroundRefresh.identifier)) { await model.refreshInBackground() }
  }
}

/// The name shown to the user, which the build takes from the product's configuration.
let appName = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? ""
