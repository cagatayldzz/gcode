import BackgroundTasks
import RemoteCore
@preconcurrency import UserNotifications

/// The system's side of notifications: showing them and hearing that one was opened. They are local to the phone, made from what
/// it read itself, and have no buttons, so that none can answer a request.
final class Notifications: NSObject, AlertCenter, UNUserNotificationCenterDelegate {
  /// Called with where an opened notification leads.
  private let opened: @MainActor @Sendable (AlertRoute) -> Void
  /// Called with what an opened push notification carries, which the computer has to be asked about.
  @MainActor var pushed: (@MainActor (PushRoute) -> Void)?
  /// The tag of the pairing while the computer pushes to this phone.
  @MainActor var pushTag: (@MainActor () -> String?)?

  init(opened: @escaping @MainActor @Sendable (AlertRoute) -> Void) {
    self.opened = opened
    super.init()
    // Set at launch, or a tap that started the app is lost.
    UNUserNotificationCenter.current().delegate = self
  }

  func isAllowed() async -> Bool {
    switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
    case .authorized, .provisional, .ephemeral: true
    default: false
    }
  }

  func requestPermission() async -> Bool {
    (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
  }

  func post(_ alert: Alert) async throws {
    // What already arrived by push is not told a second time; a push is named after its event.
    if let tag = await pushTag?() {
      let event = PushRoute.eventID(tag: tag, alert: alert)
      let delivered = await UNUserNotificationCenter.current().deliveredNotifications()
      if delivered.contains(where: { $0.request.identifier == event }) { return }
    }
    let content = UNMutableNotificationContent()
    content.title = alert.title
    content.body = alert.body
    content.sound = .default
    content.threadIdentifier = alert.thread
    content.userInfo = alert.route.values
    try await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: alert.id, content: content, trigger: nil))
  }

  func withdraw(_ ids: [String]?) async {
    let center = UNUserNotificationCenter.current()
    if let ids {
      center.removeDeliveredNotifications(withIdentifiers: ids)
      center.removePendingNotificationRequests(withIdentifiers: ids)
    } else {
      center.removeAllDeliveredNotifications()
      center.removeAllPendingNotificationRequests()
    }
  }

  /// A tap only says where to go.
  func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
    let values = response.notification.request.content.userInfo
    if let push = PushRoute(values: values) {
      await MainActor.run { pushed?(push) }
      return
    }
    guard let route = AlertRoute(values: values) else { return }
    await opened(route)
  }
}

/// The looks iOS lets the app make while it is not in front. When they happen, if at all, is up to iOS.
enum BackgroundRefresh {
  static let identifier = "\(Bundle.main.bundleIdentifier ?? "").refresh"
  /// The soonest another look is asked for.
  private static let interval: TimeInterval = 15 * 60

  static func schedule() {
    let request = BGAppRefreshTaskRequest(identifier: identifier)
    request.earliestBeginDate = Date(timeIntervalSinceNow: interval)
    // Refused when background refresh is switched off for the app, which the settings screen says.
    try? BGTaskScheduler.shared.submit(request)
  }

  static func cancel() {
    BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: identifier)
  }
}
