import Foundation
import Observation

/// One pairing with a computer: its connection and what is known through it. A new pairing gets a new session, so that an answer
/// which arrives late, or a screen left over from the old pairing, can only reach the session it belongs to. A closed session
/// sends nothing and takes no answer.
@MainActor @Observable
public final class Session: Identifiable {
  public let pairing: Pairing
  public private(set) var overview: Overview?
  /// Why the last look failed; nil while the computer answers.
  public private(set) var problem: String?
  /// Why the last thing the user did failed.
  public var failure: String?

  private let client: any RemoteCalling
  private var overviewRevision: String?
  private var closed = false

  public init(pairing: Pairing, client: any RemoteCalling) {
    self.pairing = pairing
    self.client = client
  }

  /// Gives the pairing up: requests in flight fail and their outcome is dropped.
  public func close() {
    guard !closed else { return }
    closed = true
    let client = client
    Task { await client.close() }
  }

  /// Looks at the list of conversations.
  public func refresh() async {
    guard !closed else { return }
    do {
      let answer = try await client.call(.overview, as: Overview.self, known: overviewRevision)
      // The pairing may have changed while the computer answered; the same is checked after every wait below.
      guard !closed else { return }
      if case .value(let value, let revision) = answer {
        overview = value
        overviewRevision = revision
      }
      problem = nil
    } catch {
      note(error)
    }
  }

  /// Looks at one conversation; nil while nothing changed or it failed.
  public func look(at thread: String, known: String?) async -> (ThreadDetail, String)? {
    guard !closed else { return nil }
    do {
      let answer = try await client.call(.thread(thread), as: ThreadDetail.self, known: known)
      guard !closed else { return nil }
      problem = nil
      if case .value(let value, let revision) = answer { return (value, revision) }
    } catch {
      note(error)
    }
    return nil
  }

  /// The whole input of a waiting request. A failure is thrown, so that the request's card can say it and offer another try.
  public func input(thread: String, request: String) async throws -> FullInput {
    guard !closed else { throw RemoteError.unreachable }
    let answer = try await client.call(.input(thread: thread, request: request), as: FullInput.self, known: nil)
    // An answer that arrives after the pairing was given up is dropped like every other.
    guard !closed, case .value(let input, _) = answer else { throw RemoteError.unreachable }
    return input
  }

  /// Does what the user asked and says whether it worked.
  @discardableResult
  public func perform(_ request: Request) async -> Bool {
    guard !closed else { return false }
    do {
      _ = try await client.call(request, as: Nothing.self, known: nil)
      return !closed
    } catch {
      fail(error)
      return false
    }
  }

  /// Starts a conversation and returns its id, which the caller opens.
  public func start(project: String, text: String) async -> String? {
    guard !closed else { return nil }
    do {
      let answer = try await client.call(.start(project: project, text: text), as: Started.self, known: nil)
      guard !closed, case .value(let started, _) = answer else { return nil }
      await refresh()
      return closed ? nil : started.thread
    } catch {
      fail(error)
      return nil
    }
  }

  /// Keeps why a look failed.
  private func note(_ error: Error) {
    // A look that was cut short by leaving the screen, or that belongs to a pairing given up, says nothing.
    guard !closed, !Task.isCancelled else { return }
    problem = error.localizedDescription
  }

  /// Keeps why something the user did failed.
  private func fail(_ error: Error) {
    guard !closed else { return }
    failure = error.localizedDescription
  }
}
