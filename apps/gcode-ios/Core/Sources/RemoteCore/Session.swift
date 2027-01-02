import Foundation
import Observation

/// One pairing with a computer: its connection and what is known through it. A new pairing gets a new session, so that an answer
/// which arrives late, or a screen left over from the old pairing, can only reach the session it belongs to. A closed session
/// sends nothing and takes no answer.
@MainActor @Observable
public final class Session: Identifiable {
  public let pairing: Pairing
  public private(set) var overview: Overview?
  /// The profile picked on this phone; `shownProfile` says which one that comes to.
  public var chosenProfile: String?
  /// The conversations below those of the overview, as far as they were loaded.
  public internal(set) var older = OlderThreads()
  /// Why the last look failed; nil while the computer answers.
  public private(set) var problem: String?
  /// Whether that was because the two apps do not fit, which is not a matter of the network.
  public private(set) var outdated = false
  /// Whether it was because the computer no longer accepts the pairing, which only pairing again repairs.
  public private(set) var unpaired = false
  /// Whether it was because another certificate answered than the paired computer's.
  public private(set) var untrusted = false
  /// The wait before the next look, longer while the computer stays away.
  @ObservationIgnored private var looking = Backoff(base: .seconds(3))
  /// What the computer said of itself; nil before it was reached.
  public private(set) var host: HostInfo?
  /// Why the last thing the user did failed.
  public var failure: String?

  /// The files of the messages being written, by where each goes. They last as long as the pairing and are not kept on disk.
  @ObservationIgnored private var trays: [Place: AttachmentTray] = [:]

  /// Staging and publishing of each place (`Changes.swift`), with the message being written.
  @ObservationIgnored var changePanels: [Place: ChangesPanel] = [:]

  /// The files of the message for this conversation, or for a new one in this project.
  public func tray(for place: Place) -> AttachmentTray {
    if let tray = trays[place] { return tray }
    let tray = AttachmentTray()
    trays[place] = tray
    return tray
  }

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

  /// The profiles of the computer; empty for an older one.
  public var profiles: [ProfileEntry] { overview?.profiles ?? [] }

  /// The profile whose projects and conversations are shown. Only one with a window open on the computer can be read, so a
  /// picked one that was closed gives way to the one used there last.
  public var shownProfile: ProfileEntry? {
    let open = profiles.filter(\.open)
    return open.first { $0.id == chosenProfile } ?? open.first { $0.id == overview?.profile } ?? open.first
  }

  /// Whether something that names its profiles belongs to the shown one. What names none belongs to all.
  public func inShownProfile(_ profiles: [String]?) -> Bool {
    guard let profiles, let shown = shownProfile?.id else { return true }
    return profiles.contains(shown)
  }

  /// The listed projects of the shown profile.
  public var projects: [Project] { (overview?.projects ?? []).filter { inShownProfile($0.profiles) } }

  /// Whether a control can be offered. Everything is until the computer has said otherwise.
  public func supports(_ capability: Capability) -> Bool {
    host?.capabilities.contains(capability) ?? true
  }

  /// Whether an area is offered: the computer can serve it and, for an extension's area, that extension runs there.
  public func offers(_ destination: Destination) -> Bool {
    guard destination.needs.allSatisfy(supports) else { return false }
    guard let id = destination.extensionID else { return true }
    return overview?.extensions?.contains(id) == true
  }

  /// A further connection of this pairing, which closing the session closes.
  public func connection() async -> any RemoteCalling {
    await client.dedicated()
  }

  /// How long the screen that keeps the list current waits before it looks again.
  public var pause: Duration { looking.failures == 0 ? looking.base : looking.delay }

  /// What is known of the computer from this session; nil before the first look ended.
  public var observation: HostObservation? {
    if unpaired { return HostObservation(state: .unpaired) }
    if outdated { return HostObservation(state: .outdated) }
    if untrusted { return HostObservation(state: .untrusted) }
    if problem != nil { return HostObservation(state: .unreachable) }
    return host.map { HostObservation(state: .reachable, info: $0) }
  }

  /// Looks at the list of conversations.
  public func refresh() async {
    guard !closed else { return }
    do {
      let answer = try await client.call(.overview, as: Overview.self, known: overviewRevision)
      // The pairing may have changed while the computer answered; the same is checked after every wait below.
      guard !closed else { return }
      if case .value(let value, let revision) = answer {
        older.follow(overview, value)
        overview = value
        overviewRevision = revision
      }
      (problem, outdated, unpaired, untrusted) = (nil, false, false, false)
      looking.succeeded()
    } catch {
      note(error)
      // A look cut short by leaving the screen says nothing about the computer.
      if !Task.isCancelled { looking.failed() }
    }
    await greeted()
  }

  /// Looks at one conversation; nil while nothing changed or it failed.
  public func look(at thread: String, known: String?) async -> (ThreadDetail, String)? {
    guard !closed else { return nil }
    do {
      let answer = try await client.call(.thread(thread), as: ThreadDetail.self, known: known)
      guard !closed else { return nil }
      (problem, outdated, unpaired, untrusted) = (nil, false, false, false)
      await greeted()
      guard !closed else { return nil }
      if case .value(let value, let revision) = answer { return (value, revision) }
    } catch {
      note(error)
      await greeted()
    }
    return nil
  }

  /// Keeps a conversation current until the task is cancelled, which the screen does when it is no longer visible. The computer
  /// sends the changes; after a lost connection or a gap the subscription is opened again from the feed's cursor. A computer that
  /// cannot subscribe is asked every second while a turn runs and every three otherwise. A subscription that had held for
  /// `settled` is opened again after `soon`, since a cut network is usually back at once; one that had not waits for `retry`, so
  /// that an absent computer does not keep the radio busy.
  public func follow(
    _ thread: String, into feed: ThreadFeed, retry: Duration = .seconds(2), soon: Duration = .milliseconds(200),
    settled: Duration = .seconds(5)
  ) async {
    var polls = false
    // A short limit, since nothing else wakes a subscription when the computer comes back.
    var absent = Backoff(base: retry, limit: .seconds(10))
    while !closed && !Task.isCancelled {
      if polls {
        await look(at: thread, into: feed)
        try? await Task.sleep(for: .seconds(feed.detail?.working == true ? 1 : 3))
        continue
      }
      // When the subscription delivered its first line; nil while it has not.
      var since: ContinuousClock.Instant?
      do {
        try await receive(thread, into: feed) { since = since ?? .now }
      } catch RemoteError.unsupported {
        polls = true
        continue
      } catch {
        note(error)
      }
      let held = since.map { $0.duration(to: .now) >= settled } ?? false
      // Each failure in a row waits longer; a subscription that held starts over.
      if held { absent.succeeded() } else { absent.failed() }
      try? await Task.sleep(for: held ? soon : absent.delay)
    }
  }

  /// Takes the lines of one subscription until it fails.
  private func receive(_ thread: String, into feed: ThreadFeed, received: () -> Void) async throws {
    let stream = try await client.watch(thread: thread, known: feed.cursor)
    feed.isStreaming = true
    defer {
      feed.isStreaming = false
      Task { await stream.close() }
    }
    while !closed && !Task.isCancelled {
      let line = try await stream.next()
      // The screen or the pairing may have gone while waiting.
      guard !closed, !Task.isCancelled else { return }
      try feed.take(line)
      received()
      (problem, outdated, unpaired, untrusted) = (nil, false, false, false)
    }
  }

  /// Looks at a conversation once, unless a subscription keeps it current.
  public func look(at thread: String, into feed: ThreadFeed) async {
    guard !feed.isStreaming else { return }
    // A subscription that started meanwhile is ahead of this answer.
    if let (detail, revision) = await look(at: thread, known: feed.cursor), !feed.isStreaming {
      feed.show(detail, revision: revision)
    }
  }

  /// The whole input of a waiting request. A failure is thrown, so that the request's card can say it and offer another try.
  public func input(thread: String, request: String) async throws -> FullInput {
    guard !closed else { throw RemoteError.unreachable }
    let answer = try await client.call(.input(thread: thread, request: request), as: FullInput.self, known: nil)
    // An answer that arrives after the pairing was given up is dropped like every other.
    guard !closed, case .value(let input, _) = answer else { throw RemoteError.unreachable }
    return input
  }

  /// Reads something the computer only shows, such as a folder or a terminal. Nil while it is the same as `known`; a failure
  /// is thrown, so that the screen can say it in its place.
  public func read<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String? = nil) async throws
    -> (value: Value, revision: String)?
  {
    guard !closed else { throw RemoteError.unreachable }
    let answer = try await client.call(request, as: type, known: known)
    guard !closed else { throw RemoteError.unreachable }
    await greeted()
    guard case .value(let value, let revision) = answer else { return nil }
    return (value, revision)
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
  public func start(project: String, text: String, choice: StartChoice? = nil) async -> String? {
    guard !closed else { return nil }
    do {
      let answer = try await client.call(.start(project: project, text: text, choice: choice), as: Started.self, known: nil)
      guard !closed, case .value(let started, _) = answer else { return nil }
      await refresh()
      return closed ? nil : started.thread
    } catch {
      fail(error)
      return nil
    }
  }

  /// Starts a run of an automation now and returns the id of its conversation, which the caller opens.
  public func run(automation: String) async -> String? {
    guard !closed else { return nil }
    do {
      let answer = try await client.call(.runAutomation(id: automation), as: Started.self, known: nil)
      guard !closed, case .value(let started, _) = answer else { return nil }
      await refresh()
      return closed ? nil : started.thread
    } catch {
      fail(error)
      return nil
    }
  }

  /// Takes over what the computer said of itself, which a new connection may have changed.
  private func greeted() async {
    let info = await client.host
    if !closed, let info { host = info }
  }

  /// Keeps why a look failed.
  private func note(_ error: Error) {
    // A look that was cut short by leaving the screen, or that belongs to a pairing given up, says nothing.
    guard !closed, !Task.isCancelled else { return }
    problem = error.localizedDescription
    if case RemoteError.incompatible = error { outdated = true } else { outdated = false }
    unpaired = error as? RemoteError == .unpaired
    untrusted = error as? RemoteError == .untrusted
  }

  /// Keeps why something the user did failed.
  private func fail(_ error: Error) {
    guard !closed else { return }
    failure = error.localizedDescription
  }
}
