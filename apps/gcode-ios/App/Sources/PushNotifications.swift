@preconcurrency import ActivityKit
import Observation
import RemoteCore
import SwiftUI
import UIKit
@preconcurrency import UserNotifications

/// Hands Apple's answer to the registration to whoever asked for it.
final class PushDelegate: NSObject, UIApplicationDelegate {
  static var answered: ((Result<Data, any Error>) -> Void)?

  func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
    Self.answered?(.success(deviceToken))
  }

  func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error) {
    Self.answered?(.failure(error))
  }
}

/// The system's side of push and of the Live Activity of ongoing work. What is registered is kept by `PushRegistrar`.
@MainActor @Observable
final class PushController {
  private(set) var enabled = false
  private(set) var showsActivity = false
  private(set) var status = PushRegistrar.Status.off
  @ObservationIgnored private let registrar: PushRegistrar
  /// The computer to register with; nil while none is paired.
  @ObservationIgnored private var pairing: Pairing?
  @ObservationIgnored private var tokens: Task<Void, Never>?

  init() {
    #if DEBUG
      let environment = PushEnvironment.sandbox
    #else
      let environment = PushEnvironment.production
    #endif
    registrar = PushRegistrar(file: URL.applicationSupportDirectory.appending(path: "push-state.json"), environment: environment)
    enabled = registrar.isEnabled
    showsActivity = registrar.state.live
    PushDelegate.answered = { [weak self] result in
      guard let self else { return }
      switch result {
      case .success(let token):
        registrar.received(token: token)
        Task { await self.register() }
      case .failure(let error):
        status = .problem(String(localized: "This build cannot receive push notifications: \(error.localizedDescription)"))
      }
    }
  }

  /// Called for the pairing in use, at launch and whenever the app comes to the front: the token may have changed, and the
  /// computer forgets a phone it does not hear from.
  func refresh(_ pairing: Pairing?) {
    self.pairing = pairing
    guard enabled, pairing != nil else { return }
    UIApplication.shared.registerForRemoteNotifications()
    follow(Activity<WorkAttributes>.activities.first)
    Task {
      await register()
      // The user is in the app, so what arrived meanwhile is on screen.
      await removeDelivered()
    }
  }

  /// Switches push on, which needs the user's permission, or off; false when the system does not allow notifications.
  func set(_ on: Bool, pairing: Pairing?) async -> Bool {
    guard on else {
      await disable(pairing)
      return true
    }
    let granted = (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
    guard granted else { return false }
    registrar.enable()
    enabled = true
    status = .waitingForToken
    refresh(pairing)
    return true
  }

  func setActivity(_ on: Bool, overview: Overview?) async {
    registrar.setLive(on)
    showsActivity = on
    if on {
      await show(overview)
    } else {
      await endActivities()
    }
  }

  /// Moves push to another computer: the one left is told to stop, when it can be reached, and the Live Activity of its work
  /// ends. The choice and Apple's token stay.
  func move(from old: Pairing, to new: Pairing) {
    guard enabled else { return }
    let revocation = registrar.leave()
    (pairing, status) = (new, .waitingForToken)
    if let revocation {
      Task {
        let client = Client(pairing: old)
        _ = try? await client.call(.push(revocation), as: Nothing.self, known: nil)
        await client.close()
      }
    }
    Task {
      await endActivities()
      // Unless yet another computer was chosen meanwhile.
      if pairing == new { refresh(new) }
    }
  }

  /// Switches everything of push off. Giving up the token stops delivery even when the computer cannot be told.
  func disable(_ pairing: Pairing?) async {
    guard enabled else { return }
    (enabled, showsActivity, status) = (false, false, .off)
    UIApplication.shared.unregisterForRemoteNotifications()
    await registrar.disable(client: pairing.map { Client(pairing: $0) })
    await endActivities()
    await removeDelivered()
  }

  /// The tag of this pairing while the computer pushes to this phone, to tell what already arrived.
  var tag: String? { enabled && status == .registered ? registrar.state.tag : nil }

  func accepts(_ route: PushRoute) -> Bool { registrar.accepts(route) }

  func resolve(_ route: PushRoute, pairing: Pairing) async -> AlertRoute? {
    await registrar.resolve(route, client: Client(pairing: pairing))
  }

  /// Keeps the Live Activity as the list of conversations says while the app is in front. From then on only the computer's
  /// pushes change it, and it is marked stale when they stop.
  func show(_ overview: Overview?) async {
    guard enabled, showsActivity, status == .registered, let overview else { return }
    let state = WorkState(overview)
    let content = ActivityContent(state: state, staleDate: Date(timeIntervalSinceNow: 600))
    let running = Activity<WorkAttributes>.activities.filter { $0.activityState == .active || $0.activityState == .stale }
    if !state.isActive {
      await endActivities()
    } else if running.isEmpty {
      // Only an app in front may start one.
      guard UIApplication.shared.applicationState == .active, ActivityAuthorizationInfo().areActivitiesEnabled else { return }
      follow(try? Activity.request(attributes: WorkAttributes(), content: content, pushType: .token))
    } else {
      for activity in running { await activity.update(content) }
    }
  }

  /// Registers the activity's own token, which the system may replace at any time.
  private func follow(_ activity: Activity<WorkAttributes>?) {
    guard let activity, showsActivity else { return }
    tokens?.cancel()
    tokens = Task { [weak self] in
      for await token in activity.pushTokenUpdates {
        guard let self else { return }
        registrar.activity = token.map { String(format: "%02x", $0) }.joined()
        await register()
      }
    }
  }

  private func endActivities() async {
    tokens?.cancel()
    tokens = nil
    registrar.activity = nil
    for activity in Activity<WorkAttributes>.activities {
      await activity.end(nil, dismissalPolicy: .immediate)
    }
  }

  private func register() async {
    guard let pairing else { return }
    status = await registrar.register(computer: pairing.pin, client: Client(pairing: pairing))
  }

  /// Takes push notifications off the lock screen; local ones are the notifier's own.
  private func removeDelivered() async {
    let center = UNUserNotificationCenter.current()
    let pushed = await center.deliveredNotifications()
      .filter { PushRoute(values: $0.request.content.userInfo) != nil }
      .map(\.request.identifier)
    center.removeDeliveredNotifications(withIdentifiers: pushed)
  }
}

/// The push switches of the settings, apart from the local notifications.
struct PushSettingsSection: View {
  @Environment(AppModel.self) private var model
  @Environment(Session.self) private var session
  @State private var refused = false

  var body: some View {
    if session.supports(.pushRegister) {
      Section {
        Toggle("Push notifications", isOn: Binding(get: { model.push.enabled }, set: { toggle($0) }))
        if refused, let settings = URL(string: UIApplication.openNotificationSettingsURLString) {
          Text("Notifications are off for this app in iOS Settings.").font(.footnote).foregroundStyle(.orange)
          Link("Open iOS Settings", destination: settings)
        }
        if model.push.enabled {
          if let note { Text(note).font(.footnote).foregroundStyle(.orange) }
          Toggle(
            "Live Activity",
            isOn: Binding(
              get: { model.push.showsActivity },
              set: { on in Task { await model.push.setActivity(on, overview: session.overview) } }))
        }
      } footer: {
        Text(
          String(localized: "Tells you at once, also while the app is closed. It needs a push sender set up on your computer. The sender and Apple see this phone's token, your computer's address as the sender's client and when something happened, never a title, project or text."))
      }
    }
  }

  /// Why push is not working, when it is not.
  private var note: String? {
    switch model.push.status {
    case .off, .registered: nil
    case .waitingForToken: String(localized: "Waiting for Apple to register this phone.")
    case .problem(let reason): reason
    case .unreachable: String(localized: "Not registered yet: the computer cannot be reached.")
    }
  }

  private func toggle(_ on: Bool) {
    Task { refused = !(await model.push.set(on, pairing: session.pairing)) }
  }
}
