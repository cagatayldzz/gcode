import Foundation
import Observation
import RemoteCore
import UIKit

/// The pairing the app holds, and the notifications about it. What is known of the computer lives in its session.
@MainActor @Observable
final class AppModel {
  /// Nil while no computer is paired.
  private(set) var session: Session?
  /// Whether the user switched notifications on.
  private(set) var notifies = false
  /// Push notifications and the Live Activity, a choice of their own beside the local notifications.
  let push = PushController()
  /// Where an opened notification leads, until a screen has gone there.
  var route: AlertRoute?
  /// An opened link, until the computer's projects are known.
  var link: DeepLink?
  /// Where the user is, kept between launches.
  var navigation = Navigation()
  /// Whether the sheet of a new conversation is open.
  var composing = false
  /// The editors of the open tabs.
  @ObservationIgnored let files = OpenFiles()
  /// The messages being written, kept on the phone by computer and conversation.
  @ObservationIgnored let composers = ComposerDrafts(root: draftsFolder.appending(path: "messages", directoryHint: .isDirectory))
  /// Raised to read what is on screen again.
  private(set) var reload = 0

  @ObservationIgnored private var notifications: Notifications!
  @ObservationIgnored private var notifier: Notifier!

  init() {
    session = Keychain.load().map(Self.open)
    notifications = Notifications { [weak self] in self?.route = $0 }
    notifier = Notifier(center: notifications, file: URL.applicationSupportDirectory.appending(path: "alerts.json"))
    notifies = notifier.isEnabled
    notifications.pushed = { [weak self] push in Task { await self?.follow(push) } }
    notifications.pushTag = { [weak self] in self?.push.tag }
    if let pin = session?.pairing.pin { navigation = Self.kept(for: pin) }
  }

  func pair(_ new: Pairing) {
    // Changes not saved yet are still for this computer when it is the same one, paired again.
    unpair(keepingDrafts: new.pin == session?.pairing.pin)
    let kept = Keychain.save(new, inBackground: notifies)
    session = Self.open(new)
    navigation = Self.kept(for: new.pin)
    if !kept { session?.failure = "The pairing could not be kept and will be gone after the app closes." }
  }

  func unpair(keepingDrafts: Bool = false) {
    let left = session?.pairing
    Task { await push.disable(left) }
    files.closeAll()
    composers.close()
    if !keepingDrafts {
      DraftStore.removeAll(in: draftsFolder)
      try? FileManager.default.removeItem(at: Self.operationsFile)
    }
    // What was selected and written belongs to the computer that is left.
    UserDefaults.standard.removeObject(forKey: Self.navigationKey)
    navigation = Navigation()
    (link, composing) = (nil, false)
    session?.close()
    session = nil
    route = nil
    Keychain.save(nil)
    BackgroundRefresh.cancel()
    Task { await notifier.reset() }
  }

  /// Reads what is on screen again.
  func refresh() {
    reload += 1
    Task { await session?.refresh() }
  }

  /// Saves where the user is, for the next launch.
  func keepNavigation() {
    guard let pin = session?.pairing.pin, let data = try? JSONEncoder().encode(Kept(pin: pin, navigation: navigation)) else { return }
    UserDefaults.standard.set(data, forKey: Self.navigationKey)
  }

  private struct Kept: Codable {
    let pin: String
    let navigation: Navigation
  }

  private static let navigationKey = "navigation"
  /// Where changes of unknown outcome are kept, so that trying one again after the app was ended does not do it twice.
  private static let operationsFile = URL.applicationSupportDirectory.appending(path: "operations.json")

  /// Where the user was with this computer; a fresh start for another one.
  private static func kept(for pin: String) -> Navigation {
    let data = UserDefaults.standard.data(forKey: navigationKey)
    let kept = data.flatMap { try? JSONDecoder().decode(Kept.self, from: $0) }
    return kept?.pin == pin ? kept?.navigation ?? Navigation() : Navigation()
  }

  /// Switches notifications on or off; false when the system does not allow them.
  func setNotifications(_ on: Bool) async -> Bool {
    if on {
      guard await notifier.enable() else { return false }
    } else {
      BackgroundRefresh.cancel()
      await notifier.disable()
    }
    notifies = notifier.isEnabled
    // A look in the background may find the phone locked, so the secret is only then readable while locked.
    Keychain.setBackgroundAccess(notifies)
    // Records what there is now, so that only what happens from here on is reported.
    if notifies { await check(quietly: true) }
    return true
  }

  /// Whether the system shows the app's notifications.
  func notificationsAllowed() async -> Bool {
    await notifications.isAllowed()
  }

  /// Records what is on the computer while the user has the app at hand, and plans the next look when it is being left.
  func sceneChanged(toBackground: Bool) async {
    if !toBackground { push.refresh(session?.pairing) }
    guard notifies, session != nil else { return }
    guard toBackground else { return await check(quietly: true) }
    BackgroundRefresh.schedule()
    // Time to finish the look, as the app is suspended soon after it is left.
    let time = UIApplication.shared.beginBackgroundTask()
    await check(quietly: true)
    UIApplication.shared.endBackgroundTask(time)
  }

  /// One look that iOS started.
  func refreshInBackground() async {
    guard notifies, session != nil else { return }
    // Asked for first: the system may end this look before it is done.
    BackgroundRefresh.schedule()
    await check(quietly: false)
  }

  /// Asks the computer where a tapped push notification leads; the screens then read the conversation anew.
  private func follow(_ tapped: PushRoute) async {
    guard let pairing = session?.pairing, push.accepts(tapped) else {
      session?.failure = "That notification is from a computer this phone is no longer paired with."
      return
    }
    if let found = await push.resolve(tapped, pairing: pairing) {
      route = found
    } else {
      navigation.destination = .activity
      session?.failure = "The computer could not say what that notification was about."
    }
  }

  /// Looks at the computer over a connection of its own.
  private func check(quietly: Bool) async {
    guard let pairing = session?.pairing else { return }
    let outcome = await notifier.check(pairing: pairing, client: Client(pairing: pairing), quietly: quietly)
    // A computer that no longer accepts this phone is not asked again until it is paired again.
    if outcome == .unpaired { BackgroundRefresh.cancel() }
  }

  private static func open(_ pairing: Pairing) -> Session {
    Session(pairing: pairing, client: Client(pairing: pairing, operations: operationsFile))
  }
}
