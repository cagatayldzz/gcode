import Foundation

/// A project the computer lists.
public struct Project: Decodable, Hashable, Sendable, Identifiable {
  public let path: String
  public let name: String
  public var id: String { path }
  /// The ids of the profiles that list it; missing from an older computer.
  public var profiles: [String]? = nil
}

/// Where a conversation stands. A status this app does not know yet reads as open.
public enum ThreadStatus: String, Decodable, Sendable {
  case draft, working, approval, changed
  case pullRequest = "pull_request"
  case done, open

  public init(from decoder: Decoder) throws {
    let name = try decoder.singleValueContainer().decode(String.self)
    // A computer with an earlier version still says "closed" of a finished conversation.
    self = name == "closed" ? .done : ThreadStatus(rawValue: name) ?? .open
  }

  /// Whether something waits for the user.
  public var needsUser: Bool { self == .approval || self == .changed || self == .pullRequest }
}

/// One line of the list of conversations.
public struct ThreadSummary: Decodable, Hashable, Sendable, Identifiable {
  public let id: String
  public let title: String
  public let project: String
  public let assistant: String
  public internal(set) var status: ThreadStatus
  /// Seconds since 1970.
  public let updated: UInt64
  public internal(set) var waiting: Int
  /// The ids of the waiting requests; missing from an older computer.
  public internal(set) var pending: [String]?
  public let unseen: Bool
  public let pinned: Bool
  /// Set for one that was set aside, which only a search, its branches and its own screen show.
  public var archived: Bool? = nil
  /// When it began, in seconds since 1970; missing from an older computer, as are the fields below.
  public var started: UInt64? = nil
  /// The lines its work added and removed that wait on the computer.
  public var added: Int? = nil
  public var removed: Int? = nil
  /// The number of the pull request of its branch.
  public var pullRequest: UInt64? = nil
  /// What became of its work; each is only sent when it holds.
  public var discarded: Bool? = nil
  public var unmerged: Bool? = nil
  public var merged: Bool? = nil
  /// The ids of the profiles that show it; missing for one without a project, which every profile shows.
  public var profiles: [String]? = nil

  private enum CodingKeys: String, CodingKey {
    case id, title, project, assistant, status, updated, waiting, pending, unseen, pinned, archived
    case started, added, removed, discarded, unmerged, merged, profiles
    case pullRequest = "pull_request"
  }
}

/// The projects and conversations of the computer.
public struct Overview: Decodable, Equatable, Sendable {
  public let projects: [Project]
  public let threads: [ThreadSummary]
  /// The cursor to ask for the conversations below these with; missing when there are none.
  public let older: String?
  /// The ids of the extensions that run; missing from an older computer.
  public let extensions: [String]?
  /// The profiles of the computer and the one used there last; missing from an older computer.
  public var profiles: [ProfileEntry]? = nil
  public var profile: String? = nil
}

/// One entry of a transcript.
public struct Item: Decodable, Equatable, Sendable, Identifiable {
  public enum Kind: String, Decodable, Sendable {
    case user, reply, thought, tool, worked, notice
  }

  public let kind: Kind
  /// Its place in the whole transcript, which does not change as entries are added.
  public let position: Int
  public let text: String?
  public let name: String?
  public let summary: String?
  public let output: String?
  public let failed: Bool?
  public let milliseconds: UInt64?
  /// Whether the summary or output of a tool step was sent cut off.
  public let cut: Bool?
  /// What the assistant said a command is for.
  public let about: String?
  /// What a notice tells of; nil for something that went wrong.
  public let event: String?
  /// The assistant's own name of a tool call.
  let call: String?
  /// When a message was said or a reply came, which names a message together with its position.
  public let at: UInt64?
  public var id: Int { position }

  private enum CodingKeys: String, CodingKey {
    case kind, position, text, name, summary, output, failed, milliseconds, cut, at, about, event
    case call = "id"
  }
}

/// A choice of a question.
public struct Option: Decodable, Hashable, Sendable {
  public let label: String
  public let description: String
}

/// A question of the assistant.
public struct Question: Decodable, Equatable, Sendable {
  public let text: String
  public let several: Bool
  public let options: [Option]
}

/// Something the assistant waits for.
public struct PendingRequest: Decodable, Equatable, Sendable, Identifiable {
  public enum Kind: String, Decodable, Sendable {
    case permission, question, plan
  }

  public let id: String
  public let kind: Kind
  public let tool: String
  public let summary: String
  /// The input of the tool, or only its start when `isComplete` is false.
  public let detail: String
  public let plan: String
  public let questions: [Question]
  /// Missing from an older computer, which is read as incomplete.
  let complete: Bool?
  /// Whether the input is too long to be reviewed here.
  let desktop: Bool?
  /// The name of the request as it is now.
  let revision: String?

  public var isComplete: Bool { complete == true }
  public var needsComputer: Bool { desktop == true }
  /// Whether the computer says enough for this request to ever be agreed to from here.
  public var isAnswerable: Bool { revision != nil }

  /// The whole input, if `loaded` still belongs to the request as it is now.
  public func wholeInput(loaded: FullInput?) -> String? {
    guard let loaded, let revision, loaded.revision == revision else { return nil }
    return loaded.input
  }

  /// The revision to agree with; nil while what is on screen is not all of the request as it is now.
  public func approvalRevision(loaded: FullInput?) -> String? {
    guard !needsComputer, isComplete || wholeInput(loaded: loaded) != nil else { return nil }
    return revision
  }
}

/// The whole input of a waiting request.
public struct FullInput: Decodable, Equatable, Sendable {
  public let input: String
  public let revision: String
}

/// A long text in pieces small enough to be drawn, broken after a line where one ends in reach. Joined they are the text again.
public func pieces(of text: String, limit: Int = 2_000) -> [String] {
  var pieces: [String] = []
  var rest = Substring(text)
  while !rest.isEmpty {
    var head = rest.prefix(limit)
    if head.endIndex < rest.endIndex, let line = head.lastIndex(where: \.isNewline) {
      head = rest[...line]
    }
    pieces.append(String(head))
    rest = rest[head.endIndex...]
  }
  return pieces
}

/// A file the latest turn changed.
public struct ChangedFile: Decodable, Equatable, Sendable, Identifiable {
  public let path: String
  public let added: Int
  public let removed: Int
  public var id: String { path }
}

/// Everything shown of one conversation.
public struct ThreadDetail: Decodable, Equatable, Sendable {
  public internal(set) var summary: ThreadSummary
  public internal(set) var items: [Item]
  /// How many entries before these stayed on the computer.
  public internal(set) var earlier: Int
  /// The reply as far as it has arrived.
  public internal(set) var writing: String
  /// Messages that wait for the running turn to end.
  public internal(set) var queued: [String]
  /// The same messages with their names; missing from an older computer.
  public internal(set) var queue: [QueuedMessage]?
  public internal(set) var requests: [PendingRequest]
  public internal(set) var working: Bool
  public internal(set) var branch: String?
  public internal(set) var changes: [ChangedFile]
  /// The model that answers, as the assistant reports it; missing until it has, and from an older computer.
  public internal(set) var model: String? = nil
}

/// What the user decided about a permission or a plan.
public enum Decision: String, Sendable {
  case allow, always, deny
}
