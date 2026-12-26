import RemoteCore
import SwiftUI

/// The entry point: pairing first, then the conversations.
@main
struct MobileApp: App {
  @State private var model = AppModel()
  /// A link that was opened and waits for the user's consent.
  @State private var offered: Pairing?

  var body: some Scene {
    WindowGroup {
      Group {
        if model.pairing == nil {
          PairingView()
        } else {
          ThreadListView()
        }
      }
      .environment(model)
      // Any page or message can open such a link, so it never pairs by itself.
      .onOpenURL { offered = Pairing(link: $0.absoluteString) }
      .confirmationDialog(
        "Pair with this computer?", isPresented: Binding(get: { offered != nil }, set: { if !$0 { offered = nil } }),
        titleVisibility: .visible, presenting: offered
      ) { pairing in
        Button("Pair") { model.pair(pairing) }
      } message: { pairing in
        Text("\(pairing.hosts.first ?? "") will see what you write here. Only continue with a code from your own computer.")
      }
    }
  }
}

/// The name shown to the user, which the build takes from the product's configuration.
let appName = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? ""
