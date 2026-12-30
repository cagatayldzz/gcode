import Network
import Observation
import RemoteCore

/// Follows the phone's own network while the app is in front, so that a change is noted and the computer is asked again at once.
@MainActor @Observable
final class NetworkWatch {
  /// Nil until the system said.
  private(set) var kind: NetworkKind?
  private(set) var vpn = false
  /// Raised when the network changed, for the screens that wait before asking again.
  private(set) var generation = 0
  @ObservationIgnored private var monitor: NWPathMonitor?
  @ObservationIgnored var changed: ((NetworkKind, Bool) -> Void)?

  func start() {
    guard monitor == nil else { return }
    let monitor = NWPathMonitor()
    monitor.pathUpdateHandler = { [weak self] path in
      let kind: NetworkKind =
        if path.status != .satisfied { .none }
        else if path.usesInterfaceType(.wifi) { .wifi }
        else if path.usesInterfaceType(.cellular) { .cellular }
        else if path.usesInterfaceType(.wiredEthernet) { .wired }
        else { .other }
      // A VPN, such as Tailscale's, shows as an interface of no particular type.
      let vpn = path.availableInterfaces.contains { $0.type == .other }
      Task { @MainActor [weak self] in self?.take(kind, vpn: vpn) }
    }
    monitor.start(queue: .global(qos: .utility))
    self.monitor = monitor
  }

  func stop() {
    monitor?.cancel()
    monitor = nil
  }

  private func take(_ new: NetworkKind, vpn: Bool) {
    guard new != kind || vpn != self.vpn else { return }
    // The first answer only says how things are.
    if kind != nil { generation += 1 }
    (kind, self.vpn) = (new, vpn)
    changed?(new, vpn)
  }
}
