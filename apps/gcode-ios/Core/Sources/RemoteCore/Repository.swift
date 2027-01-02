import Foundation

/// Something about the history and the branches of a project's repository, or about an operation that stopped on conflicts.
public enum RepositoryRequest: Equatable, Sendable {
  case graph(project: String, offset: Int, bookmarked: Bool)
  case search(project: String, query: String, content: Bool)
  case commit(project: String, id: String)
  case bookmark(project: String, commit: String, bookmarked: Bool)
  case branches(project: String)
  case create(project: String, name: String, carry: Carry)
  /// `current` is the branch the screen showed. Without `carry` the computer refuses uncommitted changes.
  case switchBranch(project: String, name: String, current: String, carry: Carry?)
  case compare(project: String, branch: String, remote: String?)
  case merge(project: String, compared: Compared)
  case rebase(project: String, compared: Compared)
  /// Changes of history name the branch and commit the screen showed.
  case revert(project: String, commit: String, current: String, head: String)
  case cherryPick(project: String, commit: String, branch: String, current: String, head: String)
  case reset(project: String, commit: String, mode: ResetMode, current: String, head: String)
  /// Rewrites the message of the last commit.
  case amend(project: String, commit: String, summary: String, description: String)
  /// Takes back the last commit and keeps its changes.
  case undoCommit(project: String, commit: String)
  case deleteBranch(project: String, name: String)
  case renameBranch(project: String, name: String, to: String)
  case operation(project: String)
  case conflict(project: String, path: String)
  case resolve(project: String, path: String, token: String, revision: String, choice: Resolution)
  case step(project: String, token: String, step: OperationStep)
  /// Stashes, tags, patches, recovery, bisect and status.
  case maintenance(project: String, MaintenanceRequest)

  /// What happens to uncommitted changes when leaving a branch.
  public enum Carry: String, Sendable { case leave, bring }

  /// How a conflicted file is resolved.
  public enum Resolution: Equatable, Sendable {
    case text(String)
    case ours, theirs
  }

  public enum ResetMode: String, CaseIterable, Sendable { case soft, mixed, hard }

  public enum OperationStep: String, Sendable { case `continue`, skip, abort }

  /// The two sides as they were compared, so that the computer refuses one that moved.
  public struct Compared: Equatable, Sendable {
    public let branch: String
    public let remote: String?
    public let current: String
    public let head: String
    public let target: String

    public init(branch: String, remote: String?, current: String, head: String, target: String) {
      (self.branch, self.remote, self.current, self.head, self.target) = (branch, remote, current, head, target)
    }
  }

  public var project: String {
    switch self {
    case .graph(let project, _, _), .search(let project, _, _), .commit(let project, _), .bookmark(let project, _, _),
      .branches(let project), .create(let project, _, _), .switchBranch(let project, _, _, _), .compare(let project, _, _),
      .merge(let project, _), .rebase(let project, _), .operation(let project), .conflict(let project, _),
      .resolve(let project, _, _, _, _), .step(let project, _, _), .maintenance(let project, _), .revert(let project, _, _, _),
      .cherryPick(let project, _, _, _, _), .reset(let project, _, _, _, _), .undoCommit(let project, _), .amend(let project, _, _, _),
      .deleteBranch(let project, _), .renameBranch(let project, _, _):
      project
    }
  }

  /// An earlier computer serves `repository` without maintenance.
  var capability: Capability {
    switch self {
    case .maintenance: .maintenance
    case .revert, .cherryPick, .reset, .amend, .undoCommit, .deleteBranch, .renameBranch: .historyEdit
    default: .repository
    }
  }

  /// Reads may run beside each other; changes of one repository go one after another and are never done twice.
  var effect: Effect {
    switch self {
    case .graph, .search, .commit, .branches, .compare, .operation, .conflict: .read
    case .bookmark: .write(lane: "repository:\(project)", keeps: false)
    case .create, .switchBranch, .merge, .rebase, .resolve, .step, .revert, .cherryPick, .reset, .amend,
      .undoCommit, .deleteBranch, .renameBranch: .write(lane: "repository:\(project)", keeps: true)
    case .maintenance(_, let request): request.effect(project: project)
    }
  }

  var fields: [String: Any] {
    var object: [String: Any] = ["project": project]
    let compared = { (side: Compared) in
      object["branch"] = side.branch
      object["remote"] = side.remote
      object["current"] = side.current
      object["head"] = side.head
      object["target"] = side.target
    }
    switch self {
    case .graph(_, let offset, let bookmarked):
      (object["action"], object["offset"], object["bookmarked"]) = ("graph", offset, bookmarked)
    case .search(_, let query, let content):
      (object["action"], object["query"], object["content"]) = ("search", query, content)
    case .commit(_, let id):
      (object["action"], object["commit"]) = ("commit", id)
    case .bookmark(_, let commit, let bookmarked):
      (object["action"], object["commit"], object["bookmarked"]) = ("bookmark", commit, bookmarked)
    case .branches:
      object["action"] = "branches"
    case .create(_, let name, let carry):
      (object["action"], object["name"], object["carry"]) = ("create", name, carry.rawValue)
    case .switchBranch(_, let name, let current, let carry):
      (object["action"], object["name"], object["current"]) = ("switch", name, current)
      object["carry"] = carry?.rawValue
    case .compare(_, let branch, let remote):
      (object["action"], object["branch"]) = ("compare", branch)
      object["remote"] = remote
    case .merge(_, let side):
      object["action"] = "merge"
      compared(side)
    case .rebase(_, let side):
      object["action"] = "rebase"
      compared(side)
    case .revert(_, let commit, let current, let head):
      (object["action"], object["commit"], object["current"], object["head"]) = ("revert", commit, current, head)
    case .cherryPick(_, let commit, let branch, let current, let head):
      (object["action"], object["commit"], object["branch"]) = ("cherry_pick", commit, branch)
      (object["current"], object["head"]) = (current, head)
    case .reset(_, let commit, let mode, let current, let head):
      (object["action"], object["commit"], object["mode"]) = ("reset", commit, mode.rawValue)
      (object["current"], object["head"]) = (current, head)
    case .amend(_, let commit, let summary, let description):
      (object["action"], object["commit"], object["summary"], object["description"]) = ("amend", commit, summary, description)
    case .undoCommit(_, let commit):
      (object["action"], object["commit"]) = ("undo_commit", commit)
    case .deleteBranch(_, let name):
      (object["action"], object["name"]) = ("delete_branch", name)
    case .renameBranch(_, let name, let to):
      (object["action"], object["name"], object["to"]) = ("rename_branch", name, to)
    case .operation:
      object["action"] = "operation"
    case .conflict(_, let path):
      (object["action"], object["path"]) = ("conflict", path)
    case .resolve(_, let path, let token, let revision, let choice):
      (object["action"], object["path"], object["token"], object["revision"]) = ("resolve", path, token, revision)
      switch choice {
      case .text(let text): (object["choice"], object["text"]) = ("text", text)
      case .ours: object["choice"] = "ours"
      case .theirs: object["choice"] = "theirs"
      }
    case .step(_, let token, let step):
      (object["action"], object["token"], object["step"]) = ("step", token, step.rawValue)
    case .maintenance(_, let request):
      object["action"] = "maintenance"
      object.merge(request.fields) { current, _ in current }
    }
    return object
  }
}

/// A commit of the graph or of a list.
public struct CommitLine: Decodable, Equatable, Identifiable, Sendable {
  public let id: String
  public let summary: String
  public let author: String
  public let time: Int
  public let refs: [String]?
  public let lane: Int?
  /// Pieces of lines across the row, each as the lane at its start, the lane at its end and 1 for the upper half.
  public let edges: [[Int]]?
  public var bookmarked: Bool?

  public var short: String { String(id.prefix(7)) }

  /// The lanes the row needs to be drawn.
  public var lanes: Int {
    (edges ?? []).reduce((lane ?? 0) + 1) { wide, edge in max(wide, edge.prefix(2).max().map { $0 + 1 } ?? 0) }
  }
}

/// A page of the commit graph.
public struct GraphPage: Decodable, Equatable, Sendable {
  public let rows: [CommitLine]
  public let more: Bool
  /// Changes with the references; pages of different stamps do not belong together.
  public let stamp: String
}

/// Commits that matched a search.
public struct FoundCommits: Decodable, Equatable, Sendable {
  public let commits: [CommitLine]
}

public struct CommitDescription: Decodable, Equatable, Sendable {
  public struct File: Decodable, Equatable, Identifiable, Sendable {
    public let path: String
    public let kind: String
    public var id: String { path }
  }

  public let id: String
  public let summary: String
  public let body: String
  public let author: String
  public let time: Int
  public let parents: [String]
  public let additions: Int
  public let deletions: Int
  public let files: [File]
  public let truncated: Bool
  public let bookmarked: Bool
}

/// The branches of a repository.
public struct BranchList: Decodable, Equatable, Sendable {
  public struct Branch: Decodable, Hashable, Identifiable, Sendable {
    public let name: String
    /// The remote that has it while there is no local branch of the name.
    public let remote: String?
    public let time: Int?
    public let `default`: Bool
    public let gone: Bool
    public var id: String { name }
  }

  public let current: String?
  /// The commit the current branch is at; nil from an earlier computer.
  public let head: String?
  public let dirty: Bool
  public let branches: [Branch]
}

/// How the current branch and another differ.
public struct BranchComparison: Decodable, Equatable, Sendable {
  public let current: String?
  public let head: String
  public let target: String
  public let ahead: Int
  public let behind: Int
  public let aheadCommits: [CommitLine]
  public let behindCommits: [CommitLine]
  /// The files a merge would conflict in.
  public let conflicts: [String]

  enum CodingKeys: String, CodingKey {
    case current, head, target, ahead, behind, conflicts
    case aheadCommits = "ahead_commits"
    case behindCommits = "behind_commits"
  }
}

/// The operation under way, or none.
public struct RepositoryOperation: Decodable, Equatable, Sendable {
  public struct File: Decodable, Equatable, Identifiable, Sendable {
    public let path: String
    public let ours: Bool
    public let theirs: Bool
    public var id: String { path }
  }

  /// `none`, `merge`, `rebase`, `cherry-pick`, `revert`, `bisect` or `patch`.
  public let operation: String
  public let label: String
  public let branch: String
  public let token: String
  /// Whether it can be continued and aborted from here.
  public let resumable: Bool
  public let skippable: Bool
  public let files: [File]

  public var idle: Bool { operation == "none" }
  /// A rebase replays the branch onto the other one, so the two sides trade places.
  public var oursName: String { operation == "rebase" ? String(localized: "Target branch") : String(localized: "Current branch") }
  public var theirsName: String { operation == "rebase" ? String(localized: "Your commit") : String(localized: "Incoming") }
}

/// The versions of one conflicted file and what the working tree holds.
public struct ConflictedFile: Decodable, Equatable, Sendable {
  public let path: String
  public let kind: String
  public let oursExists: Bool
  public let theirsExists: Bool
  public let base: String?
  public let ours: String?
  public let theirs: String?
  /// The working copy, the text to edit into the result.
  public let result: String?
  public let editable: Bool
  public let token: String
  public let revision: String

  enum CodingKeys: String, CodingKey {
    case path, kind, base, ours, theirs, result, editable, token, revision
    case oursExists = "ours_exists"
    case theirsExists = "theirs_exists"
  }

  /// Whether a text still holds a conflict marker, which the computer refuses.
  public static func hasMarkers(_ text: String) -> Bool {
    text.split(separator: "\n", omittingEmptySubsequences: false).contains { $0.hasPrefix("<<<<<<<") || $0.hasPrefix(">>>>>>>") }
  }
}
