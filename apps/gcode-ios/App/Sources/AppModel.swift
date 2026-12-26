import Foundation
import Observation
import RemoteCore

/// What the app knows of the computer. Views ask it to look again while they are on screen.
@MainActor @Observable
final class AppModel {
  private(set) var pairing: Pairing?
  private(set) var overview: Overview?
  /// Why the last look failed; nil while the computer answers.
  private(set) var problem: String?
  /// Why the last thing the user did failed.
  var failure: String?

  private var client: Client?
  private var overviewRevision: String?

  init() {
    let saved = Keychain.load()
    pairing = saved
    client = saved.map(Client.init)
  }

  func pair(_ new: Pairing) {
    unpair()
    if !Keychain.save(new) { failure = "The pairing could not be kept and will be gone after the app closes." }
    pairing = new
    client = Client(pairing: new)
  }

  func unpair() {
    let old = client
    Task { await old?.disconnect() }
    Keychain.save(nil)
    (pairing, client, overview, overviewRevision, problem) = (nil, nil, nil, nil, nil)
  }

  /// Looks at the list of conversations.
  func refresh() async {
    guard let client else { return }
    do {
      if case .value(let value, let revision) = try await client.call(.overview, as: Overview.self, known: overviewRevision) {
        overview = value
        overviewRevision = revision
      }
      problem = nil
    } catch {
      note(error, client: client)
    }
  }

  /// Looks at one conversation; nil while nothing changed or it failed.
  func look(at thread: String, known: String?) async -> (ThreadDetail, String)? {
    guard let client else { return nil }
    do {
      let answer = try await client.call(.thread(thread), as: ThreadDetail.self, known: known)
      problem = nil
      if case .value(let value, let revision) = answer { return (value, revision) }
    } catch {
      note(error, client: client)
    }
    return nil
  }

  /// Does what the user asked and says whether it worked.
  @discardableResult
  func perform(_ request: Request) async -> Bool {
    guard let client else { return false }
    do {
      _ = try await client.call(request, as: Nothing.self)
      return true
    } catch {
      failure = error.localizedDescription
      return false
    }
  }

  /// Starts a conversation and returns its id.
  func start(project: String, text: String) async -> String? {
    guard let client else { return nil }
    do {
      if case .value(let started, _) = try await client.call(.start(project: project, text: text), as: Started.self) {
        await refresh()
        return started.thread
      }
    } catch {
      failure = error.localizedDescription
    }
    return nil
  }

  private func note(_ error: Error, client: Client) {
    // A look that was cut short by leaving the screen, or that belongs to a computer since replaced, says nothing.
    guard !Task.isCancelled, client === self.client else { return }
    problem = error.localizedDescription
  }
}
