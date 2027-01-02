import Foundation
import Observation
import RemoteCore
import UIKit

/// The computers the app is paired with, the one it works with and the notifications about it. What is known of that computer
/// lives in its session; the others keep only what `SavedHost` names.
@MainActor @Observable
final class AppModel {
  /// Nil while no computer is chosen.
  private(set) var session: Session?
  /// The saved computers, as the Keychain holds them.
  private(set) var catalog = HostCatalog()
  /// The phone's own network, watched while the app is in front.
  let network = NetworkWatch()
  /// What the connections of each computer did since the app started, by computer.
  @ObservationIgnored private var logs: [String: ConnectionLog] = [:]
  /// Set while the Keychain could not be read, when nothing must be written over it.
  @ObservationIgnored private var unread = false
  /// Asks the other saved computers whether they are there, while a screen lists them.
  @ObservationIgnored private(set) lazy var probe = HostProbe { [weak self] pairing in
    self?.probeConnection(pairing) ?? Client(pairing: pairing)
  }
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
    notifications = Notifications { [weak self] in self?.route = $0 }
    notifier = Notifier(center: notifications, file: URL.applicationSupportDirectory.appending(path: "alerts.json"))
    notifies = notifier.isEnabled
    notifications.pushed = { [weak self] push in Task { await self?.follow(push) } }
    notifications.pushTag = { [weak self] in self?.push.tag }
    network.changed = { [weak self] kind, vpn in
      guard let self, let pin = session?.pairing.pin else { return }
      log(of: pin).network(kind, vpn: vpn)
    }
    load()
  }

  /// Saves a computer and works with it. A known one, told by its certificate, takes the new address and secret and keeps its
  /// drafts.
  func pair(_ new: Pairing) {
    // While the Keychain cannot be read, the pairing is only held in memory: `store` writes nothing over what is there.
    load()
    let left = leave()
    catalog.pair(new)
    let kept = store()
    enter(leaving: left)
    if !kept { session?.failure = String(localized: "The pairing could not be kept and will be gone after the app closes.") }
  }

  /// Works with another saved computer. What is on screen of the one before is given up with its session.
  func use(_ id: String) {
    guard id != session?.pairing.pin, catalog[id] != nil else { return }
    let left = leave()
    catalog.select(id)
    store()
    enter(leaving: left)
  }

  /// Goes to what a tapped notification is about, on the saved computer it came from. The tap is the choice of that computer.
  func open(_ route: AlertRoute) {
    use(route.computer)
    self.route = route
  }

  func rename(_ id: String, to name: String) {
    catalog.rename(id, to: name)
    store()
  }

  /// Forgets a computer and everything the phone holds for it. The others are not touched.
  func remove(_ id: String) {
    guard let host = catalog[id] else { return }
    if catalog.selected == id {
      _ = leave()
      Task { await push.disable(host.pairing) }
      BackgroundRefresh.cancel()
      Task { await notifier.reset() }
    }
    DraftStore(root: draftsFolder, pin: id).removeAll()
    composers.remove(pin: id)
    try? FileManager.default.removeItem(at: Self.operationsFile(id))
    UserDefaults.standard.removeObject(forKey: Self.navigationKey(id))
    logs[id] = nil
    catalog.remove(id)
    store()
  }

  /// What the connections of a computer did.
  func log(of id: String) -> ConnectionLog {
    if let log = logs[id] { return log }
    let log = ConnectionLog()
    logs[id] = log
    return log
  }

  /// Takes over how a computer answered, from its session or from a probe.
  func observe(_ id: String, _ observation: HostObservation) {
    if catalog.observe(id, observation) { store() }
  }

  /// Takes over what the session in use found; a session that was left says nothing.
  func observe(_ looked: Session) {
    guard looked === session, let observation = looked.observation else { return }
    observe(looked.pairing.pin, observation)
  }

  /// A probe's connection, which shares the computer's log.
  func probeConnection(_ pairing: Pairing) -> Client {
    Client(pairing: pairing, diagnostics: log(of: pairing.pin))
  }

  /// Reads the saved computers, once. A phone that is still locked is asked again when the app comes to the front.
  private func load() {
    guard catalog.hosts.isEmpty, session == nil else { return }
    switch Keychain.load(inBackground: notifies) {
    case .unavailable: unread = true
    case .catalog(let found):
      unread = false
      catalog = found
      migrate()
      if session == nil && catalog.current != nil { enter(leaving: nil) }
    }
  }

  @discardableResult
  private func store() -> Bool {
    !unread && Keychain.save(catalog, inBackground: notifies)
  }

  /// Gives up everything of the computer in use and returns its pairing. Its drafts and unsettled changes stay on the phone,
  /// under its own name.
  private func leave() -> Pairing? {
    let left = session?.pairing
    keepNavigation()
    files.closeAll()
    navigation = Navigation()
    (link, composing, route) = (nil, false, nil)
    session?.close()
    session = nil
    return left
  }

  /// Opens the chosen computer, and moves push to it when another one was in use.
  private func enter(leaving left: Pairing?) {
    guard let pairing = catalog.current?.pairing else { return }
    navigation = Self.kept(for: pairing.pin)
    session = Session(
      pairing: pairing,
      client: Client(pairing: pairing, operations: Self.operationsFile(pairing.pin), diagnostics: log(of: pairing.pin)))
    guard let left else { return }
    // The same computer paired again only brought a new address or secret.
    if left.pin != pairing.pin { push.move(from: left, to: pairing) } else { push.refresh(pairing) }
  }

  /// An earlier app kept one file of unsettled changes and one place; they move to the computer they were kept for.
  private func migrate() {
    let files = FileManager.default
    let old = URL.applicationSupportDirectory.appending(path: "operations.json")
    if let pin = catalog.selected, files.fileExists(atPath: old.path) {
      try? files.createDirectory(at: Self.operationsFile(pin).deletingLastPathComponent(), withIntermediateDirectories: true)
      try? files.moveItem(at: old, to: Self.operationsFile(pin))
    }
    let defaults = UserDefaults.standard
    if let data = defaults.data(forKey: "navigation"), let kept = try? JSONDecoder().decode(Kept.self, from: data) {
      defaults.set(data, forKey: Self.navigationKey(kept.pin))
      defaults.removeObject(forKey: "navigation")
    }
  }

  /// Reads what is on screen again.
  func refresh() {
    reload += 1
    Task { await session?.refresh() }
  }

  /// Saves where the user is, for the next launch.
  func keepNavigation() {
    guard let pin = session?.pairing.pin, let data = try? JSONEncoder().encode(Kept(pin: pin, navigation: navigation)) else { return }
    UserDefaults.standard.set(data, forKey: Self.navigationKey(pin))
  }

  private struct Kept: Codable {
    let pin: String
    let navigation: Navigation
  }

  private static func navigationKey(_ pin: String) -> String { "navigation.\(pin)" }

  /// Where changes of unknown outcome are kept, one file for each computer, so that trying one again after the app was ended or
  /// another computer was used does not do it twice. The pin is hex, which is safe as a file name.
  private static func operationsFile(_ pin: String) -> URL {
    URL.applicationSupportDirectory.appending(path: "operations/\(pin).json")
  }

  /// Where the user was with this computer; a fresh start for another one.
  private static func kept(for pin: String) -> Navigation {
    let data = UserDefaults.standard.data(forKey: navigationKey(pin))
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
    // The network is only watched while the app is in front.
    if toBackground { network.stop() } else { network.start() }
    if !toBackground { load() }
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
      session?.failure = String(localized: "That notification is from a computer this phone is not working with now.")
      return
    }
    if let found = await push.resolve(tapped, pairing: pairing) {
      route = found
    } else {
      navigation.destination = .activity
      session?.failure = String(localized: "The computer could not say what that notification was about.")
    }
  }

  /// Looks at the computer over a connection of its own.
  private func check(quietly: Bool) async {
    guard let pairing = session?.pairing else { return }
    // Only the computer in use is looked at; the other saved ones are never asked in the background.
    let client = Client(pairing: pairing, diagnostics: log(of: pairing.pin))
    let outcome = await notifier.check(pairing: pairing, client: client, quietly: quietly)
    // A computer that no longer accepts this phone is not asked again until it is paired again.
    if outcome == .unpaired {
      observe(pairing.pin, HostObservation(state: .unpaired))
      BackgroundRefresh.cancel()
    }
  }
}
