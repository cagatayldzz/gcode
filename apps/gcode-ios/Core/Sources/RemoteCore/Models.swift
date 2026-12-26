import Foundation

/// A project the computer lists.
public struct Project: Decodable, Hashable, Sendable, Identifiable {
  public let path: String
  public let name: String
  public var id: String { path }
}

/// Where a conversation stands. A status this app does not know yet reads as open.
public enum ThreadStatus: String, Decodable, Sendable {
  case draft, working, approval, changed
  case pullRequest = "pull_request"
  case done, open

  public init(from decoder: Decoder) throws {
    let name = try decoder.singleValueContainer().decode(String.self)
    self = ThreadStatus(rawValue: name) ?? .open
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
  public let status: ThreadStatus
  /// Seconds since 1970.
  public let updated: UInt64
  public let waiting: Int
  public let unseen: Bool
  public let pinned: Bool
}

/// The projects and conversations of the computer.
public struct Overview: Decodable, Equatable, Sendable {
  public let projects: [Project]
  public let threads: [ThreadSummary]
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
  public var id: Int { position }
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
  /// The whole input of the tool.
  public let detail: String
  public let plan: String
  public let questions: [Question]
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
  public let summary: ThreadSummary
  public let items: [Item]
  /// How many entries before these stayed on the computer.
  public let earlier: Int
  /// The reply as far as it has arrived.
  public let writing: String
  /// Messages that wait for the running turn to end.
  public let queued: [String]
  public let requests: [PendingRequest]
  public let working: Bool
  public let branch: String?
  public let changes: [ChangedFile]
}

/// What the user decided about a permission or a plan.
public enum Decision: String, Sendable {
  case allow, always, deny
}
