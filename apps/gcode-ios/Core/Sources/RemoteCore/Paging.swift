import CryptoKit
import Foundation

/// A request for what the first look at the computer leaves there.
public enum PagingRequest: Sendable {
  /// The conversations listed after a cursor.
  case threads(before: String)
  /// Up to `limit` entries that end before the position `before`. `at` and `mark` name an entry the phone holds.
  case entries(thread: String, at: Int, mark: String, before: Int, limit: Int)
  /// The whole summary and output of a tool step, a piece from the character `offset` on.
  case output(thread: String, position: Int, mark: String, offset: Int)

  var capability: Capability {
    switch self {
    case .threads: .threads
    case .entries: .entries
    case .output: .toolOutput
    }
  }

  var fields: [String: Any] {
    switch self {
    case .threads(let before): ["before": before]
    case .entries(let thread, let at, let mark, let before, let limit):
      ["thread": thread, "at": at, "mark": mark, "before": before, "limit": limit]
    case .output(let thread, let position, let mark, let offset):
      ["thread": thread, "position": position, "mark": mark, "offset": offset]
    }
  }
}

/// An older page of the list of conversations.
public struct ThreadPage: Decodable, Equatable, Sendable {
  public let threads: [ThreadSummary]
  /// The cursor of the page after this one; nil when this is the last.
  public let older: String?
}

/// An older page of a transcript.
public struct EntryPage: Decodable, Equatable, Sendable {
  public let items: [Item]?
  /// The transcript was rewritten, so what the phone holds of its past is no longer part of it.
  public let reset: Bool?
}

/// A piece of the whole output of a tool step.
public struct OutputPiece: Decodable, Equatable, Sendable {
  public let text: String
  /// Where the next piece starts; nil when this is the last.
  public let next: Int?
}

extension Item {
  /// A short name of the entry that stays while the entry is the same, computed as the computer does (`pages.rs`).
  public var mark: String {
    let value =
      switch kind {
      case .tool: call ?? ""
      case .worked: String(milliseconds ?? 0)
      default: text ?? ""
      }
    let digest = SHA256.hash(data: Data("\(kind.rawValue)\n\(value)".utf8))
    return digest.prefix(12).map { String(format: "%02x", $0) }.joined()
  }
}

/// The place of a conversation in the list: the newest first, and by id among those of the same time, as the computer orders it.
struct ThreadKey: Comparable {
  let updated: UInt64
  let id: String

  init(_ thread: ThreadSummary) {
    (updated, id) = (thread.updated, thread.id)
  }

  init?(cursor: String) {
    let parts = cursor.split(separator: ":", maxSplits: 1)
    guard parts.count == 2, let updated = UInt64(parts[0]) else { return nil }
    (self.updated, id) = (updated, String(parts[1]))
  }

  /// Less means listed earlier.
  static func < (first: ThreadKey, second: ThreadKey) -> Bool {
    first.updated == second.updated ? first.id < second.id : first.updated > second.updated
  }
}

/// The conversations listed below those of the overview, which the computer sends a page at a time. The overview is asked again
/// and again and only holds the newest, so this also keeps those that new ones push out of it.
public struct OlderThreads: Equatable, Sendable {
  /// The most that are kept; beyond that no further page is asked for.
  public static let limit = 2_000

  private(set) var kept: [ThreadSummary] = []
  /// Where the next page starts, once one was loaded.
  private var cursor: String?
  private var loaded = false

  public init() {}

  /// The cursor of the next page; nil when there is nothing more to load.
  public func next(after overview: Overview?) -> String? {
    guard kept.count < Self.limit else { return nil }
    return loaded ? cursor : overview?.older
  }

  /// Whether more is left on the computer only because of the limit.
  public var isFull: Bool { kept.count >= Self.limit }

  /// The whole list as far as it is known: each conversation once, newest first.
  public func list(with overview: Overview?) -> [ThreadSummary] {
    let newest = overview?.threads ?? []
    let listed = Set(newest.map(\.id))
    return (newest + kept.filter { !listed.contains($0.id) }).sorted { ThreadKey($0) < ThreadKey($1) }
  }

  /// Takes over a new overview, which replaced `previous`. Nothing is kept before a page was asked for.
  mutating func follow(_ previous: Overview?, _ overview: Overview) {
    guard loaded else { return }
    // Everything fits into the overview again, or so much is new that some may lie between it and what is kept.
    guard let boundary = overview.older.flatMap(ThreadKey.init(cursor:)),
      let newestKnown = previous?.threads.map(ThreadKey.init).min(), boundary >= newestKnown
    else {
      self = OlderThreads()
      return
    }
    let listed = Set(overview.threads.map(\.id))
    let tail = cursor.flatMap(ThreadKey.init(cursor:))
    // One that left the overview although it is below its end was pushed out; one above it was set aside or removed.
    let pushed = (previous?.threads ?? []).filter { thread in
      let key = ThreadKey(thread)
      return key > boundary && tail.map { key <= $0 } ?? true
    }
    var byID = Dictionary(kept.map { ($0.id, $0) }, uniquingKeysWith: { _, new in new })
    for thread in pushed { byID[thread.id] = thread }
    kept = byID.values.filter { !listed.contains($0.id) && ThreadKey($0) > boundary }
      // The overview lists every conversation that waits, so one that is not there waits no more.
      .map { $0.waiting > 0 ? $0.answered : $0 }
      .sorted { ThreadKey($0) < ThreadKey($1) }
  }

  /// Adds the page that was asked for with `before`; one that was overtaken meanwhile is dropped.
  mutating func take(_ page: ThreadPage, before: String, overview: Overview?) {
    guard next(after: overview) == before else { return }
    var byID = Dictionary(kept.map { ($0.id, $0) }, uniquingKeysWith: { _, new in new })
    for thread in page.threads { byID[thread.id] = thread }
    kept = byID.values.sorted { ThreadKey($0) < ThreadKey($1) }
    (cursor, loaded) = (page.older, true)
  }
}

extension ThreadSummary {
  /// The same line once nothing of it waits.
  var answered: ThreadSummary {
    // A copy, so that nothing else the computer told of the line is lost.
    var line = self
    if line.status == .approval { line.status = .open }
    (line.waiting, line.pending) = (0, [])
    return line
  }
}

/// The entries of a transcript before those the computer sends with every look, held as one unbroken run. It holds a limited
/// number: paging back gives up its newest ones, which leaves a gap that can be loaded again.
public struct History: Equatable, Sendable {
  /// The most entries that are kept.
  public static let limit = 1_200
  /// The entries asked for at once.
  public static let page = 150

  public private(set) var items: [Item] = []
  /// Whether the user asked for older entries, which are then not given up for new ones.
  private var paged = false

  public init() {}

  /// Whether entries are missing between these and the ones of `detail`.
  public func hasGap(before detail: ThreadDetail) -> Bool {
    items.last.map { $0.position + 1 < detail.earlier } ?? false
  }

  /// Whether the computer has entries before the first one held.
  public func hasOlder(than detail: ThreadDetail) -> Bool {
    (items.first?.position ?? detail.earlier) > 0
  }

  /// The request for the page before the first entry held.
  public func older(thread: String, _ detail: ThreadDetail) -> PagingRequest? {
    guard hasOlder(than: detail), let first = items.first ?? detail.items.first else { return nil }
    return .entries(thread: thread, at: first.position, mark: first.mark, before: first.position, limit: Self.page)
  }

  /// The request for the page after the last entry held, while there is a gap.
  public func newer(thread: String, _ detail: ThreadDetail) -> PagingRequest? {
    guard hasGap(before: detail), let last = items.last else { return nil }
    let start = last.position + 1
    let before = min(start + Self.page, detail.earlier)
    return .entries(thread: thread, at: last.position, mark: last.mark, before: before, limit: before - start)
  }

  /// Takes over a newer state of the conversation: what moved out of its latest entries stays here, and a transcript that was
  /// rewritten is forgotten.
  mutating func follow(_ previous: ThreadDetail?, _ detail: ThreadDetail) {
    guard let previous else { return }
    let now = Dictionary(detail.items.map { ($0.position, $0.mark) }, uniquingKeysWith: { _, new in new })
    if previous.items.contains(where: { item in now[item.position].map { $0 != item.mark } ?? false }) {
      self = History()
      return
    }
    // Entries taken back move the latest ones down over what is held.
    items.removeAll { $0.position >= detail.earlier }
    let attached = items.last.map { $0.position + 1 == previous.earlier } ?? true
    let departed = previous.items.filter { $0.position < detail.earlier }
    guard attached, !departed.isEmpty else { return }
    // Someone reading further back keeps what is there; the newer ones are then a gap.
    if paged && items.count + departed.count > Self.limit { return }
    items.append(contentsOf: departed)
    if items.count > Self.limit { items.removeFirst(items.count - Self.limit) }
  }

  /// Adds the page `request` asked for; one that no longer fits what is held is dropped.
  mutating func take(_ page: EntryPage, for request: PagingRequest, _ detail: ThreadDetail) {
    guard case .entries(_, let at, let mark, let before, _) = request else { return }
    // Only while the entry the request named is still held.
    guard let anchor = (items + detail.items).first(where: { $0.position == at }), anchor.mark == mark else { return }
    if page.reset == true {
      self = History()
      return
    }
    guard let found = page.items, let first = found.first, let last = found.last else { return }
    if before == at {
      // Older: it has to end where what is held begins.
      guard last.position + 1 == (items.first?.position ?? detail.earlier) else { return }
      items.insert(contentsOf: found, at: 0)
      if items.count > Self.limit { items.removeLast(items.count - Self.limit) }
    } else {
      // Newer: it has to begin where what is held ends.
      guard first.position == at + 1, items.last?.position == at else { return }
      items.append(contentsOf: found.filter { $0.position < detail.earlier })
      if items.count > Self.limit { items.removeFirst(items.count - Self.limit) }
    }
    paged = true
  }
}

extension Session {
  /// The conversations of the shown profile as far as they are known, newest first.
  public var threads: [ThreadSummary] { older.list(with: overview).filter { inShownProfile($0.profiles) } }

  /// Forgets the older pages, so that they are asked for afresh.
  public func forgetOlderThreads() {
    older = OlderThreads()
  }

  /// Loads the next page of older conversations. A failure is shown like that of anything the user asked for.
  public func loadOlderThreads() async {
    guard let before = older.next(after: overview) else { return }
    do {
      guard let page = try await read(.paged(.threads(before: before)), as: ThreadPage.self)?.value else { return }
      older.take(page, before: before, overview: overview)
    } catch {
      failure = error.localizedDescription
    }
  }

  /// Loads the page of a transcript `request` names into the feed.
  public func load(_ request: PagingRequest, into feed: ThreadFeed) async {
    do {
      guard let page = try await read(.paged(request), as: EntryPage.self)?.value else { return }
      guard let detail = feed.detail else { return }
      feed.history.take(page, for: request, detail)
    } catch {
      failure = error.localizedDescription
    }
  }
}
