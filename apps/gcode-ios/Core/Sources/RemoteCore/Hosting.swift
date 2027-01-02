import Foundation

/// What a review of a pull request says.
public enum Verdict: String, Sendable {
  case approve, changes, comment

  /// Whether the service would take it with this message and this many line comments.
  public func isReady(body: String, comments: Int) -> Bool {
    let written = !body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    switch self {
    case .approve: return true
    case .changes: return written
    case .comment: return written || comments > 0
    }
  }
}

/// A comment a review puts on one line of the diff.
public struct LineNote: Hashable, Sendable {
  public let path: String
  public let line: Int
  /// On a removed line, numbered as in the old file.
  public let old: Bool
  public var body: String

  public init(path: String, line: Int, old: Bool, body: String) {
    (self.path, self.line, self.old, self.body) = (path, line, old, body)
  }
}

/// A request about the hosting service of a project's repository, which the computer asks with its own account.
public enum HostingRequest: Sendable {
  case pulls(project: String)
  /// The branches a new pull request would start with.
  case pullDraft(project: String)
  case openPull(project: String, title: String, body: String, source: String, target: String, draft: Bool)
  case pull(project: String, number: Int)
  case pullDiff(project: String, number: Int)
  /// A review of the commit `head`; the computer refuses it when the pull request has moved past that commit.
  case review(project: String, number: Int, head: String, verdict: Verdict, body: String, comments: [LineNote])
  /// Merges while the branch is still at `head`. The computer refuses it unless the user lets phones merge.
  case merge(project: String, number: Int, head: String)
  case runs(project: String, pages: Int)
  case jobs(project: String, run: Int)
  /// The part of a job's log before the byte `before`, or its end.
  case log(project: String, job: Int, before: Int?)
  /// Starts a finished run again, or one job of it. `attempt` is the one the user confirmed.
  case rerun(project: String, run: Int, attempt: Int, job: Int?)

  public var capability: Capability {
    switch self {
    case .pulls: .pulls
    case .pullDraft: .pullDraft
    case .openPull: .openPull
    case .pull: .pull
    case .pullDiff: .pullDiff
    case .review: .pullReview
    case .merge: .mergePull
    case .runs: .runs
    case .jobs: .runJobs
    case .log: .jobLog
    case .rerun: .rerunRun
    }
  }

  /// The fields of the request line besides its method.
  var fields: [String: Any] {
    switch self {
    case .pulls(let project), .pullDraft(let project):
      return ["project": project]
    case .openPull(let project, let title, let body, let source, let target, let draft):
      return ["project": project, "title": title, "body": body, "source": source, "target": target, "draft": draft]
    case .pull(let project, let number), .pullDiff(let project, let number):
      return ["project": project, "number": number]
    case .review(let project, let number, let head, let verdict, let body, let comments):
      let notes = comments.map { ["path": $0.path, "line": $0.line, "old": $0.old, "body": $0.body] as [String: Any] }
      return ["project": project, "number": number, "head": head, "verdict": verdict.rawValue, "body": body, "comments": notes]
    case .merge(let project, let number, let head):
      return ["project": project, "number": number, "head": head]
    case .runs(let project, let pages):
      return ["project": project, "pages": pages]
    case .jobs(let project, let run):
      return ["project": project, "run": run]
    case .log(let project, let job, let before):
      var fields: [String: Any] = ["project": project, "job": job]
      fields["before"] = before
      return fields
    case .rerun(let project, let run, let attempt, let job):
      var fields: [String: Any] = ["project": project, "run": run, "attempt": attempt]
      fields["job"] = job
      return fields
    }
  }
}

/// How a check, a run or a job stands, as the computer judges it.
public enum CheckState: String, Decodable, Sendable {
  case pending, passed, failed, incomplete

  /// A state added later is not taken for a success.
  public init(from decoder: any Decoder) throws {
    self = CheckState(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .incomplete
  }
}

/// Whether the service would merge a pull request at its current commit.
public enum MergeCheck: String, Decodable, Sendable {
  case ready, conflicts, blocked, behind, draft, unstable, unknown

  public init(from decoder: any Decoder) throws {
    self = MergeCheck(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
  }

  /// Whether merging is worth offering; the service still judges the request.
  public var mergeable: Bool { self == .ready || self == .unstable }

  public var words: String {
    switch self {
    case .ready: String(localized: "Ready to merge")
    case .conflicts: String(localized: "Has merge conflicts")
    case .blocked: String(localized: "Blocked by a rule of the repository")
    case .behind: String(localized: "The target branch has moved on")
    case .draft: String(localized: "Still a draft")
    case .unstable: String(localized: "Mergeable, but a check has not passed")
    case .unknown: String(localized: "The service has not said yet whether it can merge")
    }
  }
}

/// The open pull requests of a project's repository.
public struct PullList: Decodable, Equatable, Sendable {
  public struct Pull: Decodable, Hashable, Sendable, Identifiable {
    public let number: Int
    public let title: String
    public let author: String
    public let url: String
    public let draft: Bool
    public let source: String
    public let target: String
    public var id: Int { number }
  }

  public let repository: String
  /// Whether the service's pull requests can be reviewed here, and whether it has workflow runs.
  public let reviews: Bool
  public let runs: Bool
  public let pulls: [Pull]
  public let truncated: Bool
}

/// The branches a new pull request starts with.
public struct PullDraft: Decodable, Equatable, Sendable {
  public let source: String
  public let target: String
}

/// A pull request that was opened.
public struct OpenedPull: Decodable, Equatable, Sendable {
  public let number: Int
  public let url: String
}

/// Where a pull request stands at the commit `head`.
public struct PullStatus: Decodable, Equatable, Sendable {
  public struct Review: Decodable, Hashable, Sendable {
    public let author: String
    public let state: String
  }

  public struct Check: Decodable, Hashable, Sendable {
    public let name: String
    public let state: CheckState
    public let detail: String
    public let url: String?
  }

  public let head: String
  public let merge: MergeCheck
  public let reviews: [Review]
  public let checks: [Check]
  /// Not every check could be read.
  public let incomplete: Bool

  /// The checks in one line. A list that was cut short never reads as all passed.
  public var summary: String {
    let count = { (state: CheckState) in checks.filter { $0.state == state }.count }
    var parts = [(CheckState.failed, "failed"), (.pending, "pending"), (.incomplete, String(localized: "without a result")), (.passed, "passed")]
      .compactMap { state, word in count(state) > 0 ? "\(count(state)) \(word)" : nil }
    if incomplete { parts.append(String(localized: "some could not be read")) }
    return parts.isEmpty ? String(localized: "No checks") : parts.joined(separator: ", ")
  }
}

/// The changes of a pull request at the commit `head`.
public struct PullDiff: Decodable, Equatable, Sendable {
  public struct File: Decodable, Hashable, Sendable {
    public let path: String
    public let old: String
    public let status: String
    /// Nil for a binary file or one too large to send.
    public let patch: String?
  }

  public struct Comment: Decodable, Hashable, Sendable {
    public let author: String
    public let path: String
    /// Nil once the changes moved past the line.
    public let line: Int?
    public let originalLine: Int?
    public let body: String

    enum CodingKeys: String, CodingKey {
      case author, path, line, body
      case originalLine = "original_line"
    }

    public var outdated: Bool { line == nil }

    public var place: String {
      if let line { return String(localized: "\(path), line \(line)") }
      if let originalLine { return String(localized: "\(path), outdated (was line \(originalLine))") }
      return String(localized: "\(path), outdated")
    }
  }

  public let head: String
  public let files: [File]
  public let comments: [Comment]
  public let truncated: Bool
}

/// One line of a file's changes, with the numbers a comment on it names.
public struct DiffLine: Equatable, Sendable {
  public enum Kind: Sendable { case context, added, removed, header }

  public let kind: Kind
  public let old: Int?
  public let new: Int?
  public let text: String

  /// The comment this line takes: a removed line is named by its old number, every other by its new one.
  public func note(path: String, body: String) -> LineNote? {
    if kind == .removed { return old.map { LineNote(path: path, line: $0, old: true, body: body) } }
    return new.map { LineNote(path: path, line: $0, old: false, body: body) }
  }
}

/// Reads the hunks of one file.
public func diffLines(_ patch: String) -> [DiffLine] {
  var (old, new) = (0, 0)
  var lines = patch.split(separator: "\n", omittingEmptySubsequences: false)
  if lines.last?.isEmpty == true { lines.removeLast() }
  return lines.map { line in
    let text = String(line)
    switch line.first {
    case "@":
      let parts = line.split(separator: " ")
      let start = { (part: Substring) in Int(part.dropFirst().prefix { $0 != "," }) ?? 0 }
      if parts.count > 2 { (old, new) = (start(parts[1]), start(parts[2])) }
      return DiffLine(kind: .header, old: nil, new: nil, text: text)
    case "+":
      defer { new += 1 }
      return DiffLine(kind: .added, old: nil, new: new, text: text)
    case "-":
      defer { old += 1 }
      return DiffLine(kind: .removed, old: old, new: nil, text: text)
    case "\\":
      return DiffLine(kind: .header, old: nil, new: nil, text: text)
    default:
      defer { (old, new) = (old + 1, new + 1) }
      return DiffLine(kind: .context, old: old, new: new, text: text)
    }
  }
}

/// A review being written. Its line comments belong to the commit whose changes they were written on.
public struct ReviewDraft: Equatable, Sendable {
  public var body = ""
  public private(set) var head: String?
  public private(set) var comments: [LineNote] = []

  public init() {}

  /// Takes over the commit that is shown now. Says whether line comments of another commit had to be dropped.
  @discardableResult
  public mutating func adopt(head next: String) -> Bool {
    let dropped = head != nil && head != next && !comments.isEmpty
    if head != next { comments = [] }
    head = next
    return dropped
  }

  public mutating func add(_ note: LineNote) {
    comments.append(note)
  }

  public mutating func remove(_ note: LineNote) {
    comments.removeAll { $0 == note }
  }

  /// After the service took the review.
  public mutating func clear() {
    (body, comments) = ("", [])
  }
}

/// One workflow run.
public struct WorkflowRun: Decodable, Hashable, Sendable, Identifiable {
  public let id: Int
  public let name: String
  public let title: String
  public let branch: String
  public let event: String
  public let url: String
  public let attempt: Int
  public let state: CheckState
  public let detail: String

  /// Only a run that has ended can be started again.
  public var finished: Bool { state != .pending }
}

public struct RunList: Decodable, Equatable, Sendable {
  public let runs: [WorkflowRun]
  public let more: Bool
}

/// A run as it is now, with its jobs.
public struct RunJobs: Decodable, Equatable, Sendable {
  public struct Job: Decodable, Hashable, Sendable, Identifiable {
    public let id: Int
    public let name: String
    public let state: CheckState
    public let detail: String
    /// The names of the steps that failed.
    public let failed: [String]
  }

  public let run: WorkflowRun
  public let jobs: [Job]
}

/// A part of a job's log; `start` is 0 when nothing is before it.
public struct LogPage: Decodable, Equatable, Sendable {
  public let text: String
  public let start: Int
  public let end: Int
}
