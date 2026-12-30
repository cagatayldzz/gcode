import Foundation

/// What parallel work on the computer is asked: who is at work where, what waits for review, and merging what was reviewed.
/// Starting, stopping and trying again are the requests of a conversation.
public enum TaskRequest: Sendable {
  /// A page of the conversations as parallel work; `before` is the cursor of the page above.
  case list(before: String?)
  /// The linked worktrees of a listed project.
  case worktrees(project: String)
  /// What a conversation's branch holds, with the patch of `file` when one is named.
  case review(thread: String, file: String?)
  /// Merges the pull request while the branch is still at the reviewed commit.
  case merge(thread: String, revision: String)

  var capability: Capability {
    switch self {
    case .list: .tasks
    case .worktrees: .worktrees
    case .review: .taskReview
    case .merge: .taskMerge
    }
  }

  var fields: [String: Any] {
    switch self {
    case .list(let before):
      var fields: [String: Any] = [:]
      fields["before"] = before
      return fields
    case .worktrees(let project): return ["project": project]
    case .review(let thread, let file):
      var fields: [String: Any] = ["thread": thread]
      fields["file"] = file
      return fields
    case .merge(let thread, let revision): return ["thread": thread, "revision": revision]
    }
  }

  /// A merge keeps its operation id and its place among the changes of the conversation; the rest only reads.
  var effect: Effect {
    switch self {
    case .list, .worktrees, .review: .read
    case .merge(let thread, _): .write(lane: "thread:\(thread)", keeps: true)
    }
  }
}

/// Where a conversation works.
public struct TaskWorkspace: Decodable, Hashable, Sendable {
  public enum Kind: String, Sendable {
    case project, worktree, folder, missing
  }

  /// As the computer names it; one this app does not know reads as another folder.
  let kind: String
  public let name: String?
  public var place: Kind { Kind(rawValue: kind) ?? .folder }
}

/// The branch of a conversation that is not merged yet.
public struct TaskBranch: Decodable, Hashable, Sendable {
  public let branch: String
  public let base: String
  public let pushed: Bool
  public let pullRequest: UInt64?

  private enum CodingKeys: String, CodingKey {
    case branch, base, pushed
    case pullRequest = "pull_request"
  }
}

/// One conversation as parallel work.
public struct TaskLine: Decodable, Hashable, Sendable, Identifiable {
  public let summary: ThreadSummary
  /// The conversation whose assistant opened this one.
  public let parent: String?
  public let model: String?
  /// Stopped by the app for its account's limit.
  public let held: Bool
  /// What the assistants reported, in US dollars; nil when they reported nothing.
  public let cost: Double?
  public let pushing: Bool
  public let changed: Bool
  public let review: TaskBranch?
  public let workspace: TaskWorkspace?
  /// How many other conversations are at work in the same folder.
  public let writers: Int?
  public var id: String { summary.id }

  private enum CodingKeys: String, CodingKey {
    case parent, model, held, cost, pushing, changed, review, workspace, writers
  }

  public init(from decoder: Decoder) throws {
    // The computer sends the line of the conversation list with more beside it.
    summary = try ThreadSummary(from: decoder)
    let fields = try decoder.container(keyedBy: CodingKeys.self)
    parent = try fields.decodeIfPresent(String.self, forKey: .parent)
    model = try fields.decodeIfPresent(String.self, forKey: .model)
    held = try fields.decodeIfPresent(Bool.self, forKey: .held) ?? false
    cost = try fields.decodeIfPresent(Double.self, forKey: .cost)
    pushing = try fields.decodeIfPresent(Bool.self, forKey: .pushing) ?? false
    changed = try fields.decodeIfPresent(Bool.self, forKey: .changed) ?? false
    review = try fields.decodeIfPresent(TaskBranch.self, forKey: .review)
    workspace = try fields.decodeIfPresent(TaskWorkspace.self, forKey: .workspace)
    writers = try fields.decodeIfPresent(Int.self, forKey: .writers)
  }
}

/// A page of parallel work.
public struct TaskPage: Decodable, Equatable, Sendable {
  public let threads: [TaskLine]
  public let older: String?
  /// How many conversations opened by one may be at work at once; nil where assistants open none.
  public let limit: Int?
  /// Whether this phone may have reviewed work merged.
  public let merge: Bool?
}

/// A conversation with the ones it opened.
public struct TaskGroup: Equatable, Sendable, Identifiable {
  public let root: TaskLine
  public let children: [TaskLine]
  public var id: String { root.id }

  /// The ones at work, which can be stopped.
  public var working: [TaskLine] { ([root] + children).filter { $0.summary.status == .working || $0.summary.status == .approval } }
  /// What the whole group was reported to cost; nil when nothing was.
  public var cost: Double? {
    let known = ([root] + children).compactMap(\.cost)
    return known.isEmpty ? nil : known.reduce(0, +)
  }
}

/// Puts each conversation under the one that opened it, in the order given. One whose opener is not among them stands by itself,
/// and a conversation is listed once however the pages overlap.
public func taskGroups(_ lines: [TaskLine]) -> [TaskGroup] {
  var seen: Set<String> = []
  let lines = lines.filter { seen.insert($0.id).inserted }
  var children: [String: [TaskLine]] = [:]
  var roots: [TaskLine] = []
  for line in lines {
    if let parent = line.parent, parent != line.id, seen.contains(parent) {
      children[parent, default: []].append(line)
    } else {
      roots.append(line)
    }
  }
  return roots.map { TaskGroup(root: $0, children: children[$0.id] ?? []) }
}

/// One linked worktree of a project.
public struct Worktree: Decodable, Equatable, Sendable {
  public let name: String?
  /// Its path when the computer lists it as a project, where a conversation can be started.
  public let project: String?
  public let branch: String?
  /// How many files have changes; nil when that could not be read.
  public let changed: Int?
  public let locked: Bool
  public let missing: Bool
}

public struct Worktrees: Decodable, Equatable, Sendable {
  public let worktrees: [Worktree]
  public let more: Bool
}

/// One file a branch changes.
public struct TaskFile: Decodable, Equatable, Sendable, Identifiable {
  public let path: String
  public let added: Int
  public let removed: Int
  public var id: String { path }
}

public struct TaskPatch: Decodable, Equatable, Sendable {
  public let file: String
  public let text: String
  public let truncated: Bool
}

/// What a conversation's branch holds, and whether it can be merged from here.
public struct TaskReview: Decodable, Equatable, Sendable {
  public let branch: String?
  public let base: String?
  /// The commit that was read, which a merge has to name.
  public let revision: String?
  public let commits: Int
  public let files: [TaskFile]
  public let more: Bool
  public let conflicts: [String]
  public let patch: TaskPatch?
  public let pullRequest: UInt64?
  public let uncommitted: Int
  public let merging: Bool
  /// Why the latest work on the branch failed on the computer.
  public let problem: String?
  public let done: Bool
  /// Why it cannot be merged from the phone; nil when it can.
  public let blocked: String?

  private enum CodingKeys: String, CodingKey {
    case branch, base, revision, commits, files, more, conflicts, patch, uncommitted, merging, problem, done, blocked
    case pullRequest = "pull_request"
  }

  /// The commit a merge would be asked for, when one may be.
  public var mergeable: String? { blocked == nil && !merging ? revision : nil }
}
