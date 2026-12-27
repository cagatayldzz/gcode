import Observation
import RemoteCore

/// The pairing the app holds. What is known of the computer lives in its session.
@MainActor @Observable
final class AppModel {
  /// Nil while no computer is paired.
  private(set) var session: Session?

  init() {
    session = Keychain.load().map(Self.open)
  }

  func pair(_ new: Pairing) {
    unpair()
    let kept = Keychain.save(new)
    session = Self.open(new)
    if !kept { session?.failure = "The pairing could not be kept and will be gone after the app closes." }
  }

  func unpair() {
    session?.close()
    session = nil
    Keychain.save(nil)
  }

  private static func open(_ pairing: Pairing) -> Session {
    Session(pairing: pairing, client: Client(pairing: pairing))
  }
}
