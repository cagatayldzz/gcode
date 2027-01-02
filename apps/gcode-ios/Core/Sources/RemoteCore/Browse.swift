import Foundation

/// Whose folder a look at files or the repository means: a project's, or the one a conversation works in.
public enum Place: Codable, Hashable, Sendable {
  case project(String)
  case thread(String)

  /// The field of the request that names it.
  var key: String {
    switch self {
    case .project: "project"
    case .thread: "thread"
    }
  }

  var value: String {
    switch self {
    case .project(let path): path
    case .thread(let id): id
    }
  }
}

/// One file, by the folder it is read from and its path there.
public struct FileRef: Codable, Hashable, Sendable {
  public let place: Place
  public let path: String

  public init(place: Place, path: String) {
    self.place = place
    self.path = path
  }

  /// The last part of the path, as a title.
  public var name: String { path.split(separator: "/").last.map(String.init) ?? path }
}

/// One terminal of a project; an empty project is the home folder.
public struct TerminalRef: Codable, Hashable, Sendable {
  public let project: String
  public let id: String

  public init(project: String, id: String) {
    self.project = project
    self.id = id
  }
}

/// The entries of one folder, folders first.
public struct FolderListing: Decodable, Equatable, Sendable {
  public struct Entry: Decodable, Hashable, Sendable {
    public let name: String
    public let folder: Bool
  }

  public let entries: [Entry]
  /// Whether the folder holds more than was sent.
  public let truncated: Bool
}

/// The text of a file, or its start.
public struct FileText: Decodable, Equatable, Sendable {
  public let text: String
  public let truncated: Bool
}

/// The branch of a folder's repository and what changed below the folder.
public struct GitState: Decodable, Equatable, Sendable {
  public struct Change: Decodable, Hashable, Sendable, Identifiable {
    public let path: String
    /// One letter: A, M, D, R or ! for a conflict.
    public let kind: String
    public let staged: Bool
    public let added: Int
    public let removed: Int
    public var id: String { path }

    /// The letter in words, for VoiceOver.
    public var kindName: String {
      switch kind {
      case "A": String(localized: "Added")
      case "D": String(localized: "Deleted")
      case "R": String(localized: "Renamed")
      case "!": String(localized: "Conflicted")
      default: String(localized: "Modified")
      }
    }
  }

  public let branch: String
  /// Nil for a branch without a remote one.
  public let ahead: Int?
  public let behind: Int?
  public let changes: [Change]
  public let truncated: Bool
}

/// The open terminals of a project.
public struct TerminalList: Decodable, Equatable, Sendable {
  public struct Terminal: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let title: String
    /// What runs in it; nil while the shell waits.
    public let program: String?
  }

  public let terminals: [Terminal]
}

/// The end of what a terminal shows.
public struct TerminalScreen: Decodable, Equatable, Sendable {
  public let text: String
}

/// One row of a file or terminal as it is drawn. A very long line takes several, so that each stays small enough to draw.
public struct TextRow: Equatable, Sendable {
  /// The number of the line, only on its first row.
  public let number: Int?
  public let text: String
}

/// A text in rows.
public func rows(of text: String, limit: Int = 2_000) -> [TextRow] {
  var lines = text.split(separator: "\n", omittingEmptySubsequences: false)
  // The newline that ends a file is not a line of its own.
  if lines.count > 1 && lines.last?.isEmpty == true { lines.removeLast() }
  return lines.enumerated().flatMap { index, line in
    let parts = line.count > limit ? pieces(of: String(line), limit: limit) : [String(line)]
    return parts.enumerated().map { TextRow(number: $0.offset == 0 ? index + 1 : nil, text: $0.element) }
  }
}
