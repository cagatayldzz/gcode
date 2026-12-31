import Foundation

/// What is asked about one conversation's work: what approving would publish and approving it, putting files back and
/// discarding. Every change names the revision of what was shown, so that the computer refuses it once that is gone. Merging is
/// `TaskRequest.merge`, a request of its own.
public enum WorkRequest: Sendable {
  /// What approving would commit, push and open, with the patch of `file` when one is named. `branch` names the branch to make
  /// for a conversation that has none.
  case review(thread: String, branch: String?, file: String?)
  /// Commits `files`, pushes the branch and opens its pull request. It never merges.
  case approve(thread: String, revision: String, branch: String?, files: [String])
  /// What putting the files back to how they were before the message at `at` would change.
  case restorePreview(thread: String, at: Int)
  case restore(thread: String, at: Int, revision: String)
  /// Gives back the files that a restore replaced.
  case recover(thread: String, recovery: String)
  case discardPreview(thread: String)
  /// The branch on the remote is deleted and the pull request closed only when they are named.
  case discard(thread: String, revision: String, deleteBranch: String?, closeRequest: UInt64?)

  var fields: [String: Any] {
    var fields: [String: Any] = [:]
    switch self {
    case .review(let thread, let branch, let file):
      fields = ["action": "review", "thread": thread]
      fields["branch"] = branch
      fields["file"] = file
    case .approve(let thread, let revision, let branch, let files):
      fields = ["action": "approve", "thread": thread, "revision": revision, "files": files]
      fields["branch"] = branch
    case .restorePreview(let thread, let at):
      fields = ["action": "restore_preview", "thread": thread, "at": at]
    case .restore(let thread, let at, let revision):
      fields = ["action": "restore", "thread": thread, "at": at, "revision": revision]
    case .recover(let thread, let recovery):
      fields = ["action": "recover", "thread": thread, "recovery": recovery]
    case .discardPreview(let thread):
      fields = ["action": "discard_preview", "thread": thread]
    case .discard(let thread, let revision, let deleteBranch, let closeRequest):
      fields = ["action": "discard", "thread": thread, "revision": revision]
      fields["delete_branch"] = deleteBranch
      fields["close_request"] = closeRequest
    }
    return fields
  }

  /// Previews only read. A change keeps its operation id, so that a lost answer never repeats it, and its place among the
  /// changes of the conversation.
  var effect: Effect {
    switch self {
    case .review, .restorePreview, .discardPreview: .read
    case .approve(let thread, _, _, _), .restore(let thread, _, _), .recover(let thread, _), .discard(let thread, _, _, _):
      .write(lane: "thread:\(thread)", keeps: true)
    }
  }
}

/// One file that approving would commit.
public struct WorkFile: Decodable, Equatable, Sendable, Identifiable {
  public let path: String
  public let added: Int
  public let removed: Int
  /// What the user should know before committing it.
  public let notes: [String]
  /// It may hold a key or password, so it is left out until the user picks it.
  public let secret: Bool
  public var id: String { path }
}

/// A message of the conversation that files can be put back to.
public struct RestorePoint: Decodable, Equatable, Sendable, Identifiable {
  public let at: Int
  public let text: String
  /// How many files changed since.
  public let files: Int
  public var id: Int { at }
}

/// What approving a conversation's work would do now.
public struct WorkReview: Decodable, Equatable, Sendable {
  public enum Step: String, Sendable {
    /// Nothing waits.
    case none
    /// Commit what is chosen, push and open the pull request.
    case publish
    /// The branch is pushed; only its pull request is missing.
    case openPullRequest = "open_pull_request"
    /// The pull request is open and waits for the separate merge.
    case merge
  }

  public let branch: String?
  public let base: String?
  public let needsBranch: Bool
  /// As the computer names it; one this app does not know offers nothing.
  private let step: String
  /// Why nothing can be changed from the phone now.
  public let blocked: String?
  public let files: [WorkFile]
  /// What the branch holds in commits.
  public let committed: [TaskFile]
  /// How many commits wait to be pushed.
  public let commits: Int
  public let patch: TaskPatch?
  /// Names what was read, which an approval has to name; nil while there is nothing to approve.
  public let revision: String?
  public let pushed: Bool
  public let pullRequest: UInt64?
  public let busy: Bool
  /// Why the latest work on the branch failed on the computer.
  public let problem: String?
  public let done: Bool
  public let points: [RestorePoint]

  public var next: Step { Step(rawValue: step) ?? .none }

  private enum CodingKeys: String, CodingKey {
    case branch, base, step, blocked, files, committed, commits, patch, revision, pushed, busy, problem, done, points
    case needsBranch = "needs_branch"
    case pullRequest = "pull_request"
  }

  /// The files that are committed unless the user says otherwise.
  public var proposed: Set<String> { Set(files.filter { !$0.secret }.map(\.path)) }

  /// The approval of `chosen`, when one may be asked. Commits that are on the branch already are pushed without choosing a
  /// file, so that a push that failed is finished without a second commit.
  public func approval(thread: String, branch name: String?, chosen: Set<String>) -> WorkRequest? {
    guard let revision, blocked == nil, !busy else { return nil }
    // Only files of this review, in one order, so that the same approval is the same request.
    let picked = files.map(\.path).filter(chosen.contains).sorted()
    switch next {
    case .publish:
      guard !picked.isEmpty || files.isEmpty || commits > 0 else { return nil }
      return .approve(thread: thread, revision: revision, branch: needsBranch ? name : nil, files: picked)
    case .openPullRequest:
      return .approve(thread: thread, revision: revision, branch: nil, files: [])
    case .none, .merge:
      return nil
    }
  }
}

/// One file a restore would change.
public struct RestoreFile: Decodable, Equatable, Sendable, Identifiable {
  public let path: String
  /// Another conversation changed it too, and would lose that.
  public let shared: Bool
  public let patch: TaskPatch
  public var id: String { path }
}

public struct RestorePreview: Decodable, Equatable, Sendable {
  public let files: [RestoreFile]
  public let total: Int
  /// The files the restore leaves as they are, because the checkpoint does not cover them.
  public let skipped: [String]?
  /// Nil when nothing would change, or when the change is too large to be read here and so agreed to.
  public let revision: String?
}

/// A file that a failed restore could not put back.
public struct LeftFile: Decodable, Equatable, Sendable, Identifiable {
  public let path: String
  public let why: String
  public var id: String { path }
}

/// How a restore, or giving back what it replaced, ended.
public struct RestoreOutcome: Decodable, Equatable, Sendable {
  public let ok: Bool
  public let changed: Int
  /// The files left as they are, because the checkpoint does not cover them; absent after a failure.
  public let skipped: [String]?
  /// Why it failed.
  public let message: String?
  /// What is left changed after a failure; empty when everything is as before.
  public let left: [LeftFile]
  /// Names the files as they were before, when any were written.
  public let recovery: String?
}

/// What discarding a conversation's work would remove.
public struct DiscardPreview: Decodable, Equatable, Sendable {
  public let files: [String]
  /// Left as they are, since their changes cannot be told apart from others.
  public let kept: [String]
  /// The commits that are deleted with the branch.
  public let commits: [String]
  public let deletedBranch: String?
  /// A branch that is taken back to where it was.
  public let rewoundBranch: String?
  /// Why commits of the work stay, when they do.
  public let staying: String?
  /// The branch on the remote that can be deleted as well.
  public let pushed: String?
  public let pullRequest: UInt64?
  public let revision: String?

  private enum CodingKeys: String, CodingKey {
    case files, kept, commits, staying, pushed, revision
    case deletedBranch = "deleted_branch"
    case rewoundBranch = "rewound_branch"
    case pullRequest = "pull_request"
  }

  /// The discard of exactly what was shown; the remote is left alone unless the user ticked it.
  public func discard(thread: String, deleteBranch: Bool, closeRequest: Bool) -> WorkRequest? {
    guard let revision else { return nil }
    return .discard(
      thread: thread, revision: revision, deleteBranch: deleteBranch ? pushed : nil, closeRequest: closeRequest ? pullRequest : nil)
  }
}
