import Foundation

/// Maintenance and recovery of a project's repository: stashes, tags, patches, lost commits, bisect and what its submodules,
/// LFS, signing and hooks are. Every change names the state that was on screen, so that the computer refuses one that moved.
public enum MaintenanceRequest: Equatable, Sendable {
  case stashes
  case stash(id: String)
  case applyStash(id: String, state: String)
  case dropStash(id: String)
  case tags
  /// An empty message makes a lightweight tag.
  case createTag(name: String, commit: String, message: String)
  /// `object` is what the tag's reference named when it was shown.
  case deleteTag(name: String, object: String)
  /// The uncommitted changes of tracked files, or one commit.
  case exportPatch(commit: String?)
  case previewPatch(upload: String)
  case applyPatch(upload: String, revision: String, state: String)
  case reflog
  case recovery(commit: String)
  /// Makes a branch and switches nowhere. `head` is what the preview was made against.
  case recover(commit: String, name: String, head: String)
  case bisect
  case bisectStart(bad: String, good: String, state: String)
  case bisectMark(Verdict, state: String)
  case bisectReset(state: String)
  case status
  case health
  /// These two can take long: the computer runs them as a task that is asked about like a fetch.
  case updateSubmodules(task: String, state: String)
  case lfsPull(task: String, state: String)

  public enum Verdict: String, Sendable { case good, bad, skip }

  /// Reads run beside each other. Changes go in order with the repository's other changes.
  func effect(project: String) -> Effect {
    switch self {
    case .stashes, .stash, .tags, .exportPatch, .previewPatch, .reflog, .recovery, .bisect, .status, .health: .read
    // Sending a task again finds the one that was started.
    case .updateSubmodules, .lfsPull: .write(lane: "repository:\(project)", keeps: false)
    case .applyStash, .dropStash, .createTag, .deleteTag, .applyPatch, .recover, .bisectStart, .bisectMark, .bisectReset:
      .write(lane: "repository:\(project)", keeps: true)
    }
  }

  var fields: [String: Any] {
    switch self {
    case .stashes: ["tool": "stashes"]
    case .stash(let id): ["tool": "stash", "stash": id]
    case .applyStash(let id, let state): ["tool": "apply_stash", "stash": id, "state": state]
    case .dropStash(let id): ["tool": "drop_stash", "stash": id]
    case .tags: ["tool": "tags"]
    case .createTag(let name, let commit, let message): ["tool": "create_tag", "name": name, "commit": commit, "message": message]
    case .deleteTag(let name, let object): ["tool": "delete_tag", "name": name, "object": object]
    case .exportPatch(let commit):
      commit.map { ["tool": "export_patch", "commit": $0] } ?? ["tool": "export_patch"]
    case .previewPatch(let upload): ["tool": "preview_patch", "upload": upload]
    case .applyPatch(let upload, let revision, let state):
      ["tool": "apply_patch", "upload": upload, "revision": revision, "state": state]
    case .reflog: ["tool": "reflog"]
    case .recovery(let commit): ["tool": "recovery", "commit": commit]
    case .recover(let commit, let name, let head): ["tool": "recover", "commit": commit, "name": name, "head": head]
    case .bisect: ["tool": "bisect"]
    case .bisectStart(let bad, let good, let state): ["tool": "bisect_start", "bad": bad, "good": good, "state": state]
    case .bisectMark(let verdict, let state): ["tool": "bisect_mark", "mark": verdict.rawValue, "state": state]
    case .bisectReset(let state): ["tool": "bisect_reset", "state": state]
    case .status: ["tool": "status"]
    case .health: ["tool": "health"]
    case .updateSubmodules(let task, let state): ["tool": "update_submodules", "task": task, "state": state]
    case .lfsPull(let task, let state): ["tool": "lfs_pull", "task": task, "state": state]
    }
  }
}

/// What a change answers, when it says something.
public struct MaintenanceMessage: Decodable, Equatable, Sendable {
  public let message: String?
}

public struct StashList: Decodable, Equatable, Sendable {
  public struct Entry: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let selector: String
    public let subject: String
    public let time: Int
  }

  public let entries: [Entry]
  public let state: String
}

public struct StashPatch: Decodable, Equatable, Sendable {
  public let id: String
  public let patch: String
}

public struct TagList: Decodable, Equatable, Sendable {
  public struct Tag: Decodable, Equatable, Identifiable, Sendable {
    public let name: String
    /// What the reference names, which a removal repeats.
    public let id: String
    public let target: String
    public let message: String?
  }

  public let tags: [Tag]
  /// The commit a new tag goes on.
  public let head: String
  public let truncated: Bool
}

/// One file of a patch.
public struct PatchedFile: Decodable, Equatable, Identifiable, Sendable {
  public let path: String
  public let added: Int
  public let removed: Int
  public let binary: Bool
  public var id: String { path }
}

/// A patch the computer made, for the phone to keep.
public struct PatchExport: Decodable, Equatable, Sendable {
  public let name: String
  /// The bytes in base64.
  public let data: Data
  public let files: [PatchedFile]
}

/// What a patch from the phone would change, without having changed anything.
public struct PatchCheck: Decodable, Equatable, Sendable {
  /// The largest patch the computer reads.
  public static let limit = 8 * 1024 * 1024

  public let files: [PatchedFile]
  public let text: String
  public let truncated: Bool
  /// Why it does not fit; nil when it does.
  public let problem: String?
  public let revision: String
  public let state: String
}

public struct Reflog: Decodable, Equatable, Sendable {
  public struct Entry: Decodable, Equatable, Sendable {
    public let id: String
    public let message: String
    public let time: Int
    /// Commits of that state the current branch no longer reaches.
    public let lost: Int
  }

  public let head: String
  public let branch: String?
  public let entries: [Entry]
}

public struct RecoveryPreview: Decodable, Equatable, Sendable {
  public let commit: String
  public let head: String
  public let commits: [CommitLine]
}

public struct BisectStatus: Decodable, Equatable, Sendable {
  public let running: Bool
  /// The first bad commit is known.
  public let found: Bool
  public let current: String?
  public let message: String?
  public let state: String
}

/// Submodules, LFS, signing and hooks, with why something cannot be done from the phone.
public struct MaintenanceStatus: Decodable, Equatable, Sendable {
  public struct Submodule: Decodable, Equatable, Identifiable, Sendable {
    public let name: String
    public let path: String
    public let url: String
    /// `missing`, `clean`, `moved` or `dirty`.
    public let state: String
    public var id: String { path }
  }

  public struct LFS: Decodable, Equatable, Sendable {
    public struct File: Decodable, Equatable, Identifiable, Sendable {
      public let path: String
      public let downloaded: Bool
      public var id: String { path }
    }

    public let patterns: [String]
    public let files: [File]
    public let missing: Int
  }

  public struct Signing: Decodable, Equatable, Sendable {
    public let enabled: Bool
    public let format: String
    /// Whether a key is set; the key stays on the computer.
    public let key: Bool
  }

  public struct Hook: Decodable, Equatable, Identifiable, Sendable {
    public let name: String
    public let runs: Bool
    public let executable: Bool
    public var id: String { name }
  }

  public let trusted: Bool
  public let state: String
  public let submodules: [Submodule]
  public let submodulesUnavailable: String?
  public let lfs: LFS
  public let lfsUnavailable: String?
  public let signing: Signing
  public let hooks: [Hook]
  /// What is only offered on the computer.
  public let onComputer: [String]

  enum CodingKeys: String, CodingKey {
    case trusted, state, submodules, lfs, signing, hooks
    case submodulesUnavailable = "submodules_unavailable"
    case lfsUnavailable = "lfs_unavailable"
    case onComputer = "on_computer"
  }
}

public struct RepositoryHealth: Decodable, Equatable, Sendable {
  public struct Finding: Decodable, Hashable, Sendable {
    public let healthy: Bool
    public let text: String
  }

  public let findings: [Finding]
}

extension Session {
  /// Asks about a repository's maintenance, or changes it.
  public func maintenance<Value: Decodable & Sendable>(
    _ request: MaintenanceRequest, of project: String, as type: Value.Type
  ) async throws -> Value {
    let request = Request.repository(.maintenance(project: project, request))
    guard let answer = try await read(request, as: type) else { throw RemoteError.garbled }
    return answer.value
  }

  /// Sends a patch of this phone to the computer in pieces and returns the name of the upload.
  public func uploadPatch(named name: String, _ data: Data) async throws -> String {
    let id = UUID().uuidString
    let begin = Request.upload(.begin(upload: id, name: name, size: data.count))
    guard let started = try await read(begin, as: UploadProgress.self)?.value else { throw RemoteError.garbled }
    let piece = max(1, min(started.chunk ?? AttachmentRules.piece, AttachmentRules.piece))
    var offset = 0
    while offset < data.count {
      let start = data.startIndex + offset
      let bytes = Data(data[start..<min(start + piece, data.endIndex)])
      let request = Request.upload(.chunk(upload: id, offset: offset, data: bytes))
      guard let now = try await read(request, as: UploadProgress.self)?.value, now.offset > offset else {
        throw RemoteError.garbled
      }
      offset = now.offset
    }
    return id
  }

  /// Starts a long maintenance task and asks about it until it ends.
  public func maintenanceTask(
    of project: String, every: Duration = .seconds(2), _ request: (String) -> MaintenanceRequest
  ) async throws -> GitOutcome {
    let task = UUID().uuidString
    var outcome = try await maintenance(request(task), of: project, as: GitOutcome.self)
    while outcome.state == "running" {
      try await Task.sleep(for: every)
      guard let now = try await read(.changes(.task(task)), as: GitOutcome.self)?.value else { throw RemoteError.garbled }
      outcome = now
    }
    return outcome
  }
}
