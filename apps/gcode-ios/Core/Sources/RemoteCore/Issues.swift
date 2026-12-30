import Foundation

/// A request about the issues (work items on Azure DevOps) of a project's repository, which the computer asks with its own
/// account.
public enum IssueRequest: Sendable {
  /// The projects whose repository a connected account serves.
  case repositories
  /// `state` is `open`, `closed` or `all`; `pages` pages of the matches.
  case list(project: String, state: String, search: String, pages: Int)
  case show(project: String, number: Int)
  case create(project: String, title: String, body: String, labels: [String])
  /// Changes the parts that are not nil, while the issue's words are still those of the revision `seen`.
  case edit(project: String, number: Int, seen: String, title: String?, body: String?, labels: [String]?)
  case comment(project: String, number: Int, text: String)
  /// Closes, with a reason where the service keeps one, or reopens.
  case setState(project: String, number: Int, open: Bool, reason: String?)

  public var capability: Capability {
    switch self {
    case .repositories: .repositories
    case .list: .issues
    case .show: .issue
    case .create: .createIssue
    case .edit: .editIssue
    case .comment: .commentIssue
    case .setState: .setIssueState
    }
  }

  /// A change keeps an operation id, so that a lost answer never makes a second issue or comment. Each issue has a lane of its
  /// own: settling one comment must not forget another issue's.
  var effect: Effect {
    switch self {
    case .repositories, .list, .show: .read
    case .create(let project, _, _, _): .write(lane: "issues:\(project)", keeps: true)
    case .edit(let project, let number, _, _, _, _), .comment(let project, let number, _):
      .write(lane: "issue:\(project):\(number)", keeps: true)
    // The computer leaves an issue alone that already is as asked, so asking again is harmless.
    case .setState(let project, let number, _, _): .write(lane: "issue:\(project):\(number)", keeps: false)
    }
  }

  /// The fields of the request line besides its method.
  var fields: [String: Any] {
    switch self {
    case .repositories:
      return [:]
    case .list(let project, let state, let search, let pages):
      return ["project": project, "state": state, "search": search, "pages": pages]
    case .show(let project, let number):
      return ["project": project, "number": number]
    case .create(let project, let title, let body, let labels):
      return ["project": project, "title": title, "body": body, "labels": labels]
    case .edit(let project, let number, let seen, let title, let body, let labels):
      var fields: [String: Any] = ["project": project, "number": number, "seen": seen]
      fields["title"] = title
      fields["body"] = body
      fields["labels"] = labels
      return fields
    case .comment(let project, let number, let text):
      return ["project": project, "number": number, "text": text]
    case .setState(let project, let number, let open, let reason):
      var fields: [String: Any] = ["project": project, "number": number, "open": open]
      fields["reason"] = reason
      return fields
    }
  }
}

/// The repositories issues can be handled in, and the services connected on the computer.
public struct IssueRepositories: Decodable, Equatable, Sendable {
  public struct Repository: Decodable, Hashable, Sendable, Identifiable {
    public let project: String
    public let name: String
    public let service: String
    public let repository: String
    public var id: String { project }
  }

  public struct Provider: Decodable, Hashable, Sendable {
    public let service: String
    public let host: String
  }

  public let repositories: [Repository]
  public let providers: [Provider]
}

/// The newest issues that match, as many pages as were asked for.
public struct IssueList: Decodable, Equatable, Sendable {
  public struct Line: Decodable, Hashable, Sendable, Identifiable {
    public let number: Int
    public let title: String
    public let author: String
    public let open: Bool
    public let labels: [String]
    public let assignees: [String]
    public let comments: Int
    public let updated: String
    public let url: String
    public var id: Int { number }
  }

  public let repository: String
  public let service: String
  /// What the service calls an issue.
  public let noun: String
  /// False when the service is sure to refuse changes; nil when it cannot be told.
  public let write: Bool?
  public let issues: [Line]
  public let more: Bool
  /// The computer stopped looking before the service ran out.
  public let incomplete: Bool
}

/// One issue with its comments.
public struct IssueDetail: Decodable, Equatable, Sendable {
  public struct Issue: Decodable, Equatable, Sendable {
    public let number: Int
    public let title: String
    public let author: String
    public let open: Bool
    public let labels: [String]
    public let assignees: [String]
    public let url: String
    public let body: String
    /// The text was cut, so it cannot be changed here.
    public let bodyTruncated: Bool
    public let reason: String
    public let locked: Bool
    public let milestone: String
    public let kind: String
  }

  public struct Comment: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let author: String
    public let created: String
    public let body: String
  }

  public let issue: Issue
  public let comments: [Comment]
  /// Older comments were left out.
  public let truncated: Bool
  /// Names the words that are shown; a change of them names it.
  public let revision: String
  public let noun: String
  public let write: Bool?
  public let closeReasons: Bool
  /// What an assistant is started with.
  public let task: String
}

/// The labels written in one field, separated by commas.
public func issueLabels(_ text: String) -> [String] {
  text.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
}

/// The draft of a new conversation about an issue: the task first, so that the conversation is linked and named after it, and
/// what was already written after it.
public func issueDraft(task: String, existing: String) -> String {
  if existing.contains(task) { return existing }
  return existing.isEmpty ? task : "\(task)\n\n\(existing)"
}
