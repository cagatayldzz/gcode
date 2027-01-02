import RemoteCore
import SwiftUI

/// The profile switcher at the bottom of every list, with the ways to the profiles and the settings, as the computer's rail
/// has it at its foot.
struct ProfileButton: View {
  /// What the button's menu opens.
  private enum Screen: String, Identifiable {
    case profiles, settings
    var id: String { rawValue }
  }

  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var screen: Screen?
  /// The side of the round button, which grows with the text size.
  @ScaledMetric private var side = 44.0

  var body: some View {
    let shown = session.shownProfile
    Menu {
      ForEach(session.profiles) { profile in
        // A toggle draws the menu's check mark; picking the shown one again changes nothing.
        Toggle(
          profile.open ? profile.name : String(localized: "\(profile.name) (no window open)"),
          isOn: Binding(get: { profile.id == shown?.id }, set: { _ in pick(profile.id) })
        )
        .disabled(!profile.open)
      }
      Divider()
      if session.supports(.profiles) {
        Button("Manage Profiles…") { screen = .profiles }
      }
      Button("Settings", systemImage: "gearshape") { screen = .settings }
    } label: {
      Group {
        // An older computer names no profiles, which leaves the settings alone.
        if let initial = shown?.name.first {
          Text(verbatim: initial.uppercased()).font(.headline)
        } else {
          Image(systemName: "gearshape")
        }
      }
      .foregroundStyle(Color.brand)
      .frame(width: side, height: side)
      .background(Color.card, in: Circle())
      .overlay(Circle().strokeBorder(Color.brand.opacity(0.5)))
    }
    // The menu opens upwards, which would otherwise turn its order around.
    .menuOrder(.fixed)
    .accessibilityLabel(shown.map { String(localized: "Profile: \($0.name)") } ?? String(localized: "Settings"))
    .padding(.leading)
    .padding(.bottom, 8)
    .sheet(item: $screen) { screen in
      switch screen {
      case .settings: SettingsView()
      case .profiles: ManageProfilesSheet()
      }
    }
    // A notification leads to its conversation, past these sheets.
    .onChange(of: model.route) { screen = nil }
  }

  private func pick(_ id: String) {
    guard id != session.shownProfile?.id else { return }
    model.navigation.pick(profile: id)
    session.chosenProfile = id
    model.navigation.settle(on: session.projects)
  }
}

/// The computer's profiles, opened over whatever list is shown.
private struct ManageProfilesSheet: View {
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      ProfilesView()
        .toolbar {
          ToolbarItem(placement: .confirmationAction) {
            Button("Done") { dismiss() }
          }
        }
        .failureAlert()
    }
  }
}
