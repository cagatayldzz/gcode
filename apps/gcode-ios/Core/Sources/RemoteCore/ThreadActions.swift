import Foundation

/// A message that waits for the running turn, under the name the computer gave it.
public struct QueuedMessage: Decodable, Equatable, Sendable, Identifiable {
  public let id: String
  public let text: String
}

/// What organizes conversations and changes what waits in them.
public enum ThreadRequest: Sendable {
  /// Pins or unpins and archives or restores; nil leaves a mark as it is.
  case organize(thread: String, pinned: Bool?, archived: Bool?)
  /// Searches all conversations of the computer; without words it lists the archived ones.
  case find(query: String, archived: Bool)
  /// Where a conversation came from and what was branched off it.
  case lineage(thread: String)
  case editQueued(thread: String, id: String, text: String)
  case cancelQueued(thread: String, id: String)
  /// Asks the message at `position` again, while it is still the one said at `at`.
  case regenerate(thread: String, position: Int, at: UInt64)
  /// Starts a new conversation that refers to this one.
  case branch(thread: String, text: String)

  var capability: Capability {
    switch self {
    case .organize: .organize
    case .find: .findThreads
    case .lineage: .lineage
    case .editQueued: .editQueued
    case .cancelQueued: .cancelQueued
    case .regenerate: .regenerate
    case .branch: .branch
    }
  }

  var fields: [String: Any] {
    switch self {
    case .organize(let thread, let pinned, let archived):
      var fields: [String: Any] = ["thread": thread]
      fields["pinned"] = pinned
      fields["archived"] = archived
      return fields
    case .find(let query, let archived): return ["query": query, "archived": archived]
    case .lineage(let thread): return ["thread": thread]
    // `id` is the number of the request itself, so the queued message is named `message`.
    case .editQueued(let thread, let id, let text): return ["thread": thread, "message": id, "text": text]
    case .cancelQueued(let thread, let id): return ["thread": thread, "message": id]
    case .regenerate(let thread, let position, let at): return ["thread": thread, "position": position, "at": at]
    case .branch(let thread, let text): return ["thread": thread, "text": text]
    }
  }

  /// Changes of one conversation keep their order with its messages. What would do harm twice keeps its operation id.
  var effect: Effect {
    switch self {
    case .find, .lineage: .read
    case .organize(let thread, _, _), .cancelQueued(let thread, _): .write(lane: "thread:\(thread)", keeps: false)
    case .editQueued(let thread, _, _), .regenerate(let thread, _, _): .write(lane: "thread:\(thread)", keeps: true)
    case .branch(let thread, _): .write(lane: "branch:\(thread)", keeps: true)
    }
  }
}

/// The conversations a search found, the newest first.
public struct FoundThreads: Decodable, Equatable, Sendable {
  public let threads: [ThreadSummary]
  /// Whether more matched than were sent.
  public let more: Bool
}

/// Where a conversation came from and what was branched off it.
public struct Lineage: Decodable, Equatable, Sendable {
  public let parent: ThreadSummary?
  public let children: [ThreadSummary]
  public let more: Bool
  /// The name of the folder it works in, when that is not the project's own.
  public let worktree: String?
  /// The assistant's own id for the session it goes on with.
  public let session: String?
}

/// A message with a passage of an answer quoted above what is written, as the computer writes it.
public func quoting(_ passage: String, in text: String) -> String {
  let passage = passage.trimmingCharacters(in: .whitespacesAndNewlines)
  guard !passage.isEmpty else { return text }
  let quote = passage.split(separator: "\n", omittingEmptySubsequences: false).map { "> \($0)" }.joined(separator: "\n")
  return text.isEmpty ? "\(quote)\n\n" : "\(quote)\n\n\(text)"
}

extension Session {
  /// Pins or archives a conversation and reads the list again; false when the computer did not do it.
  public func organize(_ thread: String, pinned: Bool? = nil, archived: Bool? = nil) async -> Bool {
    guard await perform(.organizing(.organize(thread: thread, pinned: pinned, archived: archived))) else { return false }
    // One on an older page is not listed again by the overview, so the pages are asked for afresh.
    if overview?.threads.contains(where: { $0.id == thread }) != true { forgetOlderThreads() }
    await refresh()
    return true
  }

  /// Starts a conversation that refers to `thread` and returns its id, which the caller opens.
  public func branch(_ thread: String, text: String) async -> String? {
    do {
      let started = try await read(.organizing(.branch(thread: thread, text: text)), as: Started.self)?.value
      await refresh()
      return started?.thread
    } catch {
      failure = error.localizedDescription
      return nil
    }
  }
}
