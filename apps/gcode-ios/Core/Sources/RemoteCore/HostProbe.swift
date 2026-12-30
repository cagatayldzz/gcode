import Foundation

/// Waits longer after each failure in a row, so that an absent computer does not keep the radio busy.
public struct Backoff: Equatable, Sendable {
  public let base: Duration
  public let limit: Duration
  public private(set) var failures = 0

  public init(base: Duration, limit: Duration = .seconds(30)) {
    (self.base, self.limit) = (base, limit)
  }

  /// How long to wait before the next try.
  public var delay: Duration {
    // The first failure waits as long as the base; the shift is bounded so that it cannot overflow.
    min(base * (1 << min(max(failures - 1, 0), 10)), max(limit, base))
  }

  public mutating func failed() { failures += 1 }

  public mutating func succeeded() { failures = 0 }
}

/// Asks saved computers whether they are there, with a greeting and nothing else: no list is read and nothing is changed. It runs
/// only while a screen that shows the computers asks it to, never in the background.
@MainActor
public final class HostProbe {
  /// How long an answer is taken to still hold, and the longest an absent computer is left alone.
  private nonisolated static let fresh: Duration = .seconds(30)
  private nonisolated static let longest: Duration = .seconds(300)

  private struct Track {
    var backoff = Backoff(base: fresh, limit: longest)
    var due = ContinuousClock.now
    /// The pairing that was asked, so that a computer paired again is asked at once.
    var pairing: Pairing?
  }

  private var tracks: [String: Track] = [:]
  /// The computers being asked right now, which another round leaves to the first one.
  private var asking: Set<String> = []
  private let connect: (Pairing) -> any RemoteCalling

  public init(connect: @escaping (Pairing) -> any RemoteCalling) {
    self.connect = connect
  }

  /// Asks each computer that is due, one after the other, and reports every answer as it comes. `force` asks also those that
  /// were asked a moment ago, for a refresh the user asked for.
  public func look(at hosts: [SavedHost], force: Bool = false, report: (String, HostObservation) -> Void) async {
    for host in hosts {
      guard !Task.isCancelled else { return }
      let track = tracks[host.id]
      if !force, let track, track.pairing == host.pairing, track.due > .now { continue }
      guard asking.insert(host.id).inserted else { continue }
      defer { asking.remove(host.id) }
      guard let observation = await greet(host.pairing) else { return }
      var next = tracks[host.id] ?? Track()
      if observation.state == .reachable { next.backoff.succeeded() } else { next.backoff.failed() }
      (next.due, next.pairing) = (.now + next.backoff.delay, host.pairing)
      tracks[host.id] = next
      report(host.id, observation)
    }
  }

  /// One greeting on a connection of its own; nil when the screen was left meanwhile, which says nothing about the computer.
  private func greet(_ pairing: Pairing) async -> HostObservation? {
    let client = connect(pairing)
    let observation = await withTaskCancellationHandler {
      do {
        return HostObservation(state: .reachable, info: try await client.greet())
      } catch {
        return HostObservation(state: HostState(failure: error))
      }
    } onCancel: {
      Task { await client.close() }
    }
    await client.close()
    return Task.isCancelled ? nil : observation
  }
}
