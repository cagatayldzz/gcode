import Foundation
import Observation

/// A conversation the computer sends as it changes, over a connection of its own.
public protocol ThreadStream: Sendable {
  /// The next line. Waits for it, so nothing piles up on the phone while it is busy.
  func next() async throws -> WatchLine
  /// Ends the subscription.
  func close() async
}

/// What the computer adds to the reply being written, or puts in its place.
public struct WritingEdit: Decodable, Equatable, Sendable {
  let append: String?
  let set: String?
}

/// The difference between two states of a conversation. A field that is absent did not change.
public struct ThreadChange: Decodable, Equatable, Sendable {
  /// The revision this change applies to, and the one it leads to.
  public let from: String
  public let cursor: String
  let writing: WritingEdit?
  /// The entries that are new or different, with how many are left out before the listed ones and how many there are in all.
  let items: [Item]?
  let earlier: Int?
  let total: Int?
  let summary: ThreadSummary?
  let queued: [String]?
  let queue: [QueuedMessage]?
  let requests: [PendingRequest]?
  let working: Bool?
  /// Set to nil when the branch went away, and absent when it is the same.
  let branch: String??
  let changes: [ChangedFile]?
  let model: String?

  private enum CodingKeys: String, CodingKey {
    case from, cursor, writing, items, earlier, total, summary, queued, queue, requests, working, branch, changes, model
  }

  public init(from decoder: Decoder) throws {
    let values = try decoder.container(keyedBy: CodingKeys.self)
    from = try values.decode(String.self, forKey: .from)
    cursor = try values.decode(String.self, forKey: .cursor)
    writing = try values.decodeIfPresent(WritingEdit.self, forKey: .writing)
    items = try values.decodeIfPresent([Item].self, forKey: .items)
    earlier = try values.decodeIfPresent(Int.self, forKey: .earlier)
    total = try values.decodeIfPresent(Int.self, forKey: .total)
    summary = try values.decodeIfPresent(ThreadSummary.self, forKey: .summary)
    queued = try values.decodeIfPresent([String].self, forKey: .queued)
    queue = try values.decodeIfPresent([QueuedMessage].self, forKey: .queue)
    requests = try values.decodeIfPresent([PendingRequest].self, forKey: .requests)
    working = try values.decodeIfPresent(Bool.self, forKey: .working)
    // `decodeIfPresent` would read a null branch as one that did not change.
    branch = values.contains(.branch) ? .some(try values.decode(String?.self, forKey: .branch)) : nil
    changes = try values.decodeIfPresent([ChangedFile].self, forKey: .changes)
    model = try values.decodeIfPresent(String.self, forKey: .model)
  }
}

/// One line of a subscription.
public enum WatchLine: Sendable, Equatable {
  /// The whole conversation.
  case snapshot(ThreadDetail, revision: String)
  /// The conversation is still the one of the cursor the phone named.
  case unchanged
  case change(ThreadChange)
  /// Nothing changed and the computer is still there.
  case ping
}

/// The fields that tell the lines without a value apart.
private struct Pushed: Decodable {
  let change: ThreadChange?
  let ping: Bool?
}

/// Reads one line of a subscription. A refusal is thrown like that of any request.
public func decodeWatchLine(_ line: Data) throws -> WatchLine {
  if let pushed = try? JSONDecoder().decode(Pushed.self, from: line) {
    if let change = pushed.change { return .change(change) }
    if pushed.ping == true { return .ping }
  }
  switch try decodeAnswer(line, as: ThreadDetail.self) {
  case .value(let detail, let revision): return .snapshot(detail, revision: revision)
  case .unchanged: return .unchanged
  }
}

extension ThreadDetail {
  /// Applies a change. It throws when the entries do not add up, which means something was missed.
  mutating func apply(_ change: ThreadChange) throws {
    if let edit = change.writing {
      if let added = edit.append { writing += added }
      if let text = edit.set { writing = text }
    }
    if let changed = change.items {
      guard let first = change.earlier, let total = change.total, first >= 0, total >= first else { throw RemoteError.garbled }
      var entries = Dictionary(items.map { ($0.position, $0) }, uniquingKeysWith: { _, new in new })
      for entry in changed { entries[entry.position] = entry }
      items = entries.values.filter { $0.position >= first && $0.position < total }.sorted { $0.position < $1.position }
      earlier = first
      guard items.count == total - first else { throw RemoteError.garbled }
    }
    summary = change.summary ?? summary
    queued = change.queued ?? queued
    queue = change.queue ?? queue
    requests = change.requests ?? requests
    working = change.working ?? working
    if let branch = change.branch { self.branch = branch }
    changes = change.changes ?? changes
    model = change.model ?? model
  }
}

/// What the phone holds of one conversation on screen, with the cursor it can resume from.
@MainActor @Observable
public final class ThreadFeed {
  public private(set) var detail: ThreadDetail?
  /// The revision of `detail`; nil asks for the whole conversation again.
  public private(set) var cursor: String?
  /// Whether a subscription keeps it current, so that nothing else has to look.
  public internal(set) var isStreaming = false
  /// The entries before those of `detail`, as far as they are held.
  public internal(set) var history = History()

  public init() {}

  /// Replaces what is held.
  func show(_ detail: ThreadDetail, revision: String) {
    history.follow(self.detail, detail)
    self.detail = detail
    cursor = revision
  }

  /// Takes a line of a subscription. A change that does not continue from the cursor is a gap: it is refused and the cursor is
  /// dropped, so that the next subscription brings the whole conversation. What is on screen stays until then.
  func take(_ line: WatchLine) throws {
    switch line {
    case .snapshot(let detail, let revision):
      show(detail, revision: revision)
    case .change(let change):
      do {
        guard change.from == cursor, var next = detail else { throw RemoteError.garbled }
        try next.apply(change)
        show(next, revision: change.cursor)
      } catch {
        cursor = nil
        throw error
      }
    case .unchanged, .ping:
      break
    }
  }
}
