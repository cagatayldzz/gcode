import Foundation

/// The computer's project list as `projects` answers it.
public struct ProjectBoard: Decodable, Equatable, Sendable {
  /// A listed project. Only the computer can trust one.
  public struct Entry: Decodable, Hashable, Sendable, Identifiable {
    public let path: String
    public let name: String
    public let favorite: Bool
    public let trusted: Bool
    public var id: String { path }
  }

  /// A folder of the computer: one approved for new projects, or a repository that can be imported.
  public struct Folder: Decodable, Hashable, Sendable, Identifiable {
    public let path: String
    public let name: String
    public var id: String { path }
  }

  /// The making of one project, which goes on whether or not the phone stays connected.
  public struct Work: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    /// `running`, `done`, `failed` or `cancelled`.
    public let state: String
    /// The last line of Git's progress.
    public let progress: String
    public let error: String?
    /// The new project's path, once it is done.
    public let project: String?
    public let cancellable: Bool
  }

  public let projects: [Entry]
  /// The paths switched to lately, newest first.
  public let recent: [String]
  public let destinations: [Folder]
  public let importable: [Folder]
  public let templates: [String]
  public let tasks: [Work]

  /// The board with only the projects at `paths`, which are those of the profile shown.
  public func narrowed(to paths: Set<String>) -> ProjectBoard {
    ProjectBoard(
      projects: projects.filter { paths.contains($0.path) }, recent: recent, destinations: destinations, importable: importable,
      templates: templates, tasks: tasks)
  }

  public var favorites: [Entry] { projects.filter(\.favorite) }

  /// The recent projects that are not already among the favorites.
  public var recentEntries: [Entry] {
    recent.compactMap { path in projects.first { $0.path == path && !$0.favorite } }
  }
}

/// The actions of one project.
public struct ProjectActions: Decodable, Equatable, Sendable {
  public struct Run: Decodable, Hashable, Sendable {
    /// `running`, `stopping`, `stopped` or `exited`.
    public let state: String
    public let code: Int?
    /// The end of what the action printed; nil once its terminal is closed.
    public let output: String?
  }

  public struct Action: Decodable, Hashable, Sendable, Identifiable {
    public let name: String
    public let command: String
    /// Nil before it was run.
    public let run: Run?
    public var id: String { name }
  }

  /// Whether the project is trusted on the computer; actions only run in one that is.
  public let trusted: Bool
  public let actions: [Action]
}

/// A request about the project list or a project's actions. Folders are only ever ones the computer offered.
public enum ProjectRequest: Sendable {
  case list
  case favorite(String, Bool)
  /// The phone switched to this project.
  case open(String)
  /// `task` is the phone's own id, so that sending the request again starts no second clone.
  case clone(destination: String, url: String, task: String, profile: String? = nil)
  case create(destination: String, name: String, template: String?, task: String, profile: String? = nil)
  /// `profile` is the one that lists the new project, here and in the two above.
  case importFolder(String, profile: String? = nil)
  case cancel(task: String)
  case actions(String)
  /// The command is the one that was on screen.
  case run(project: String, name: String, command: String)
  case stop(project: String, name: String)

  var capability: Capability {
    switch self {
    case .list: .projects
    case .favorite: .favorite
    case .open: .openProject
    case .clone: .cloneProject
    case .create: .createProject
    case .importFolder: .importProject
    case .cancel: .cancelTask
    case .actions: .actions
    case .run: .runAction
    case .stop: .stopAction
    }
  }

  /// The fields with the profile that is to list the project; none for a computer without profiles.
  private static func placed(_ fields: [String: Any], in profile: String?) -> [String: Any] {
    fields.merging(profile.map { ["profile": $0] } ?? [:]) { $1 }
  }

  var fields: [String: Any] {
    switch self {
    case .list: [:]
    case .favorite(let project, let favorite): ["project": project, "favorite": favorite]
    case .open(let project), .actions(let project): ["project": project]
    case .clone(let destination, let url, let task, let profile):
      Self.placed(["destination": destination, "url": url, "task": task], in: profile)
    case .create(let destination, let name, let template, let task, let profile):
      // A missing template is left out of the line.
      Self.placed(["destination": destination, "name": name, "task": task].merging(template.map { ["template": $0] } ?? [:]) { $1 }, in: profile)
    case .importFolder(let path, let profile): Self.placed(["path": path], in: profile)
    case .cancel(let task): ["task": task]
    case .run(let project, let name, let command): ["project": project, "name": name, "command": command]
    case .stop(let project, let name): ["project": project, "name": name]
    }
  }
}
