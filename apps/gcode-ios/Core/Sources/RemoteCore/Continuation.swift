import Foundation

/// Moving one conversation between the chat and a terminal of the computer. There is one writer at a time: the computer refuses
/// messages while the terminal it started holds the session, and asks nothing of a model to move it.
public enum ContinuationRequest: Sendable {
  /// Who holds the conversation and whether it can change hands.
  case look(thread: String)
  /// The conversation the computer handed to this terminal.
  case find(TerminalRef)
  /// Resumes the conversation's session in a new terminal.
  case toTerminal(thread: String, revision: String)
  /// Ends the program in that terminal and closes it, so that the chat goes on.
  case toChat(thread: String, revision: String)

  var fields: [String: Any] {
    switch self {
    case .look(let thread): ["action": "look", "thread": thread]
    case .find(let terminal): ["action": "find", "project": terminal.project, "terminal": terminal.id]
    case .toTerminal(let thread, let revision): ["action": "to_terminal", "thread": thread, "revision": revision]
    case .toChat(let thread, let revision): ["action": "to_chat", "thread": thread, "revision": revision]
    }
  }

  /// A change keeps its operation id, so that a lost answer never repeats it, and its place among the conversation's changes.
  var effect: Effect {
    switch self {
    case .look, .find: .read
    case .toTerminal(let thread, _), .toChat(let thread, _): .write(lane: "thread:\(thread)", keeps: true)
    }
  }
}

/// A terminal of the computer by its project and id, as answers name it.
public struct ContinuationTerminal: Decodable, Equatable, Sendable {
  public let project: String
  public let id: String
  public var ref: TerminalRef { TerminalRef(project: project, id: id) }
}

/// Why a conversation cannot change hands.
public struct ContinuationReason: Decodable, Equatable, Sendable {
  public let code: String
  /// The computer's words for the user.
  public let message: String
}

/// Where a conversation is, as the computer answers a look.
public struct Continuation: Decodable, Equatable, Sendable {
  /// As the computer names it: `chat` or `terminal`.
  private let holder: String
  public let assistant: String
  public let terminal: ContinuationTerminal?
  public let reason: ContinuationReason?
  /// Names what was seen, which a change has to repeat; nil while nothing can change hands.
  public let revision: String?

  public var inTerminal: Bool { holder == "terminal" }

  /// Only here can a new conversation stand in: this one cannot be resumed in a terminal at all.
  public var offersNewConversation: Bool { reason?.code == "unsupported" || reason?.code == "no_session" }

  /// The move that can be asked now.
  public func move(of thread: String) -> ContinuationRequest? {
    guard let revision, reason == nil else { return nil }
    return inTerminal ? .toChat(thread: thread, revision: revision) : .toTerminal(thread: thread, revision: revision)
  }
}

/// The conversation of a terminal, or why it cannot be told.
public struct TerminalConversation: Decodable, Equatable, Sendable {
  public let thread: String?
  public let reason: ContinuationReason?
}

/// The answer to a move: the terminal that was started, and nothing for a move back.
public struct Moved: Decodable, Equatable, Sendable {
  public let terminal: ContinuationTerminal?
}
