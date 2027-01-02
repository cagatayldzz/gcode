import Foundation
import Observation

/// Which side of a file's change: what a commit would record, or what is not staged yet.
public enum GitSide: String, Sendable, Hashable {
  case unstaged, staged
}

/// What can take long on the computer. Each one names what was previewed, so that the computer refuses it when that moved on.
public enum GitAction: Sendable, Equatable {
  case commit(summary: String, description: String, branch: String, head: String, index: String)
  case fetch(remote: String)
  case pull(branch: String, head: String, remote: String, remoteBranch: String)
  /// Sends exactly the commit `head`, never by force.
  case push(branch: String, head: String, remote: String, remoteBranch: String)
  /// Has the computer write a message for what is staged.
  case message(index: String, reviewed: Bool)

  var fields: [String: Any] {
    switch self {
    case .commit(let summary, let description, let branch, let head, let index):
      ["kind": "commit", "summary": summary, "description": description, "branch": branch, "head": head, "index": index]
    case .fetch(let remote): ["kind": "fetch", "remote": remote]
    case .pull(let branch, let head, let remote, let remoteBranch):
      ["kind": "pull", "branch": branch, "head": head, "remote": remote, "remote_branch": remoteBranch]
    case .push(let branch, let head, let remote, let remoteBranch):
      ["kind": "push", "branch": branch, "head": head, "remote": remote, "remote_branch": remoteBranch]
    case .message(let index, let reviewed): ["kind": "message", "index": index, "reviewed": reviewed]
    }
  }
}

/// Something about staging, committing and publishing.
public enum ChangesRequest: Sendable {
  case status(Place, remote: String?)
  case diff(Place, path: String, side: GitSide)
  /// Stages an unstaged change or unstages a staged one; no hunks is the whole file.
  case stage(Place, path: String, side: GitSide, revision: String, hunks: [Int])
  /// Starts a task under an id of the phone's own, so that sending it again starts nothing more.
  case run(Place, task: String, GitAction)
  case task(String)

  var capability: Capability {
    switch self {
    case .status: .gitStatus
    case .diff: .gitDiff
    case .stage: .gitStage
    case .run: .gitRun
    case .task: .gitTask
    }
  }

  var fields: [String: Any] {
    switch self {
    case .status(let place, let remote):
      var fields: [String: Any] = [place.key: place.value]
      fields["remote"] = remote
      return fields
    case .diff(let place, let path, let side): return [place.key: place.value, "path": path, "side": side.rawValue]
    case .stage(let place, let path, let side, let revision, let hunks):
      return [place.key: place.value, "path": path, "side": side.rawValue, "revision": revision, "hunks": hunks]
    case .run(let place, let task, let action):
      return action.fields.merging([place.key: place.value, "task": task]) { $1 }
    case .task(let task): return ["task": task]
    }
  }

  var effect: Effect {
    switch self {
    case .status, .diff, .task: .read
    // Doing either twice does no harm: the second one is refused as no longer what was seen, or finds the task it started.
    case .stage(let place, _, _, _, _), .run(let place, _, _): .write(lane: "git:\(place.value)", keeps: false)
    }
  }
}

/// What there is to review in a repository.
public struct GitStatus: Decodable, Equatable, Sendable {
  public struct File: Decodable, Hashable, Sendable {
    public let path: String
    /// One letter: A, M or D.
    public let kind: String
  }

  public struct Commit: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let summary: String
  }

  /// A branch of a remote and how the checked-out one stands against it.
  public struct Target: Decodable, Equatable, Sendable {
    public let remote: String
    public let branch: String
    public let url: String
    public let newBranch: Bool
    public let ahead: Int
    public let behind: Int
    public let outgoing: [Commit]
    public let incoming: [Commit]

    enum CodingKeys: String, CodingKey {
      case remote, branch, url, ahead, behind, outgoing, incoming
      case newBranch = "new_branch"
    }
  }

  /// Nil while HEAD is detached.
  public let branch: String?
  public let head: String
  public let staged: [File]
  public let unstaged: [File]
  public let conflicted: [String]
  /// Names what is staged.
  public let index: String
  /// The merge or rebase under way; empty when there is none.
  public let operation: String
  public let remotes: [String]
  public let push: Target?
  public let pull: Target?
  public let fetch: String?
  /// Staged files outside the folder, which keep it from being committed from here.
  public let outside: Int
  public let truncated: Bool

  /// Commits what is staged, as this status shows it.
  public func commit(summary: String, description: String) -> GitAction? {
    let summary = summary.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !summary.isEmpty, !staged.isEmpty, outside == 0, conflicted.isEmpty, operation.isEmpty else { return nil }
    return .commit(summary: summary, description: description, branch: branch ?? "", head: head, index: index)
  }

  /// Pushes what `push` previews.
  public var pushAction: GitAction? {
    guard let branch, let push, !head.isEmpty else { return nil }
    return .push(branch: branch, head: head, remote: push.remote, remoteBranch: push.branch)
  }

  /// Pulls the branch this one follows.
  public var pullAction: GitAction? {
    guard let branch, let pull, operation.isEmpty else { return nil }
    return .pull(branch: branch, head: head, remote: pull.remote, remoteBranch: pull.branch)
  }
}

/// The diff of one file on one side.
public struct GitDiff: Decodable, Equatable, Sendable {
  public struct Hunk: Decodable, Equatable, Sendable {
    public let header: String
    public let text: String
  }

  /// Names what was read; staging has to match it.
  public let revision: String
  /// Whether single hunks can be moved.
  public let partial: Bool
  public let note: String
  public let truncated: Bool
  public let hunks: [Hunk]
}

/// How a task or a staging stands.
public struct GitOutcome: Decodable, Equatable, Sendable {
  public struct Finding: Decodable, Hashable, Sendable {
    public let kind: String
    public let file: String?
    public let line: Int
  }

  /// `running`, `done`, `review` or `unknown`.
  public let state: String
  public let ok: Bool?
  /// Why it was refused, such as `stale` or `fetch_first`.
  public let code: String?
  public let message: String?
  public let summary: String?
  public let description: String?
  public let truncated: Bool?
  public let findings: [Finding]?

  public var stale: Bool { code == "stale" }
}

/// The staging, message and publishing of one repository as the phone works on it. It lasts as long as the pairing, so that the
/// message being written and a task under way are still there after the screen was left.
@MainActor @Observable
public final class ChangesPanel {
  public let place: Place
  public var summary = ""
  public var description = ""
  /// The remote a push is previewed for; nil leaves the choice to the branch.
  public var remote: String?
  public private(set) var status: GitStatus?
  /// Why the last look failed.
  public private(set) var problem: String?
  /// What the last action did or why it did not.
  public private(set) var notice: String?
  public private(set) var failed = false
  /// What looks like a credential in the staged changes, which the user has to see before they are sent for a message.
  public var findings: [GitOutcome.Finding]?
  /// The task under way, by its id.
  public private(set) var running: (id: String, action: GitAction)?

  /// The session keeps the panel, not the other way round: a task still under way after unpairing finds nobody to ask.
  private weak var session: Session?
  /// The words that were there when a message was asked for; a message never replaces what was typed since.
  private var draftBefore: (String, String) = ("", "")
  private var following = false

  init(session: Session, place: Place) {
    self.session = session
    self.place = place
  }

  public var busy: Bool { running != nil }

  /// Reads the status again.
  public func refresh() async {
    let remote = remote
    do {
      let read = try await session?.read(.changes(.status(place, remote: remote)), as: GitStatus.self)
      // Another remote may have been picked while this one was read.
      guard remote == self.remote, let read else { return }
      (status, problem) = (read.value, nil)
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  public func diff(_ path: String, _ side: GitSide) async throws -> GitDiff {
    guard let read = try await session?.read(.changes(.diff(place, path: path, side: side)), as: GitDiff.self) else {
      throw RemoteError.garbled
    }
    return read.value
  }

  /// Stages or unstages the reviewed diff, the whole file or the chosen hunks. False means nothing was moved and the diff has to
  /// be looked at again.
  public func stage(_ path: String, _ side: GitSide, of diff: GitDiff, hunks: Set<Int> = []) async -> Bool {
    let request = ChangesRequest.stage(place, path: path, side: side, revision: diff.revision, hunks: hunks.sorted())
    do {
      guard let outcome = try await session?.read(.changes(request), as: GitOutcome.self)?.value else { return false }
      tell(outcome.ok == true ? nil : outcome.message, failed: outcome.ok != true)
      await refresh()
      return outcome.ok == true
    } catch {
      tell(error.localizedDescription, failed: true)
      return false
    }
  }

  /// Starts a task and follows it to its end. Only one is under way at a time.
  public func run(_ action: GitAction) async {
    guard running == nil else { return }
    let id = UUID().uuidString
    running = (id, action)
    draftBefore = (summary, description)
    findings = nil
    tell(nil, failed: false)
    do {
      let started = try await session?.read(.changes(.run(place, task: id, action)), as: GitOutcome.self)
      if let outcome = started?.value, outcome.state != "running" {
        await finish(outcome)
        return
      }
    } catch RemoteError.refused(let reason) {
      running = nil
      tell(reason, failed: true)
      return
    } catch {
      // The computer may have started it all the same; asking about the task tells.
      tell(error.localizedDescription, failed: true)
    }
    await follow()
  }

  /// Asks about the task under way until it ends or the computer cannot be asked, which the screen does again when it appears.
  public func follow(every: Duration = .seconds(1)) async {
    guard !following else { return }
    following = true
    defer { following = false }
    while let task = running, !Task.isCancelled {
      do {
        guard let outcome = try await session?.read(.changes(.task(task.id)), as: GitOutcome.self)?.value else { return }
        if outcome.state != "running" {
          await finish(outcome)
          return
        }
      } catch {
        if !Task.isCancelled { tell(String(localized: "Not confirmed yet. \(error.localizedDescription)"), failed: true) }
        return
      }
      try? await Task.sleep(for: every)
    }
  }

  /// Takes over how the task ended.
  private func finish(_ outcome: GitOutcome) async {
    guard let task = running else { return }
    running = nil
    if outcome.state == "review" {
      findings = outcome.findings ?? []
    } else if outcome.state == "unknown" {
      tell(String(localized: "The computer no longer knows this task. Look at the repository before trying again."), failed: true)
    } else if outcome.ok == true {
      switch task.action {
      case .message:
        // Words typed while it was written stay.
        if (summary, description) == draftBefore {
          (summary, description) = (outcome.summary ?? "", outcome.description ?? "")
          tell(outcome.truncated == true ? String(localized: "Only part of the changes was read for this message.") : nil, failed: false)
        } else {
          tell(String(localized: "A message was written, but yours was kept."), failed: false)
        }
      case .commit:
        if (summary, description) == draftBefore { (summary, description) = ("", "") }
        tell(outcome.message, failed: false)
      default: tell(outcome.message, failed: false)
      }
    } else {
      tell(outcome.message ?? String(localized: "It did not work."), failed: true)
    }
    await refresh()
  }

  private func tell(_ words: String?, failed: Bool) {
    notice = words?.isEmpty == true ? nil : words
    self.failed = failed
  }
}

extension Session {
  /// The panel of this place, the same for as long as the pairing.
  public func changes(for place: Place) -> ChangesPanel {
    if let panel = changePanels[place] { return panel }
    let panel = ChangesPanel(session: self, place: place)
    changePanels[place] = panel
    return panel
  }
}
