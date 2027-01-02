import Foundation

/// What to look for across a place, as the desktop's Search panel takes it.
public struct SearchQuery: Equatable, Sendable {
  public var query: String
  public var caseSensitive: Bool
  public var wholeWord: Bool
  public var regex: Bool
  /// Comma-separated path patterns; empty lets every path through.
  public var include: String
  public var exclude: String

  public init(
    query: String = "", caseSensitive: Bool = false, wholeWord: Bool = false, regex: Bool = false, include: String = "",
    exclude: String = ""
  ) {
    self.query = query
    self.caseSensitive = caseSensitive
    self.wholeWord = wholeWord
    self.regex = regex
    self.include = include
    self.exclude = exclude
  }

  var fields: [String: Any] {
    [
      "query": query, "case_sensitive": caseSensitive, "whole_word": wholeWord, "regex": regex, "include": include,
      "exclude": exclude,
    ]
  }
}

/// A change to the entries of a folder, with paths relative to the place.
public enum FileChange: Equatable, Sendable {
  case file(String)
  case folder(String)
  /// A new name or place; `to` is the whole new path.
  case move(String, to: String)
  /// To the Trash of the computer.
  case delete(String)

  /// The path the change is about.
  public var path: String {
    switch self {
    case .file(let path), .folder(let path), .move(let path, _), .delete(let path): path
    }
  }

  /// Where something comes to be; nil for a deletion.
  public var destination: String? {
    switch self {
    case .file(let path), .folder(let path): path
    case .move(_, let to): to
    case .delete: nil
    }
  }

  public var object: [String: String] {
    switch self {
    case .file(let path): ["kind": "file", "path": path]
    case .folder(let path): ["kind": "folder", "path": path]
    case .move(let path, let to): ["kind": "move", "path": path, "to": to]
    case .delete(let path): ["kind": "delete", "path": path]
    }
  }

  /// The same change under the name the computer suggested instead of a taken one.
  public func renamed(to path: String) -> FileChange {
    switch self {
    case .file: .file(path)
    case .folder: .folder(path)
    case .move(let from, _): .move(from, to: path)
    case .delete: self
    }
  }
}

/// A previewed file to be replaced, named with the revision that was reviewed.
public struct ReviewedFile: Equatable, Sendable {
  public let path: String
  public let revision: String

  public init(path: String, revision: String) {
    self.path = path
    self.revision = revision
  }
}

/// Searching, replacing and changing the entries of a place.
public enum FindRequest: Sendable {
  /// Streamed on a connection of its own, which closing cancels.
  case search(Place, SearchQuery)
  case preview(Place, SearchQuery, replacement: String, preserveCase: Bool)
  case replace(Place, SearchQuery, replacement: String, preserveCase: Bool, files: [ReviewedFile])
  case plan(Place, FileChange)
  /// Does a planned change; `revision` is the plan's.
  case change(Place, FileChange, revision: String)

  public var capability: Capability {
    switch self {
    case .search: .search
    case .preview: .replacePreview
    case .replace: .replace
    case .plan: .planChange
    case .change: .changeFile
    }
  }

  var fields: [String: Any] {
    switch self {
    case .search(let place, let query):
      return query.fields.merging([place.key: place.value]) { $1 }
    case .preview(let place, let query, let replacement, let preserveCase):
      return query.fields.merging([place.key: place.value, "replacement": replacement, "preserve_case": preserveCase]) { $1 }
    case .replace(let place, let query, let replacement, let preserveCase, let files):
      let named = files.map { ["path": $0.path, "revision": $0.revision] }
      return query.fields.merging(
        [place.key: place.value, "replacement": replacement, "preserve_case": preserveCase, "files": named]) { $1 }
    case .plan(let place, let change):
      return [place.key: place.value, "change": change.object]
    case .change(let place, let change, let revision):
      return [place.key: place.value, "change": change.object, "revision": revision]
    }
  }
}

/// One match, with the text of its line around it.
public struct SearchMatch: Decodable, Hashable, Sendable {
  public let path: String
  /// Counted from one.
  public let line: Int
  public let column: Int
  public let before: String
  public let match: String
  public let after: String
}

/// How a search ended.
public struct SearchSummary: Decodable, Equatable, Sendable {
  public let files: Int
  public let occurrences: Int
  /// Whether there are more matches than were sent.
  public let truncated: Bool
}

/// One line of a search.
public enum SearchLine: Equatable, Sendable {
  case matches([SearchMatch])
  /// The computer is still looking.
  case ping
  case done(SearchSummary)
}

/// Reads one line of a search; a refusal is thrown.
public func decodeSearchLine(_ line: Data) throws -> SearchLine {
  struct Fields: Decodable {
    let matches: [SearchMatch]?
    let done: SearchSummary?
    let ping: Bool?
    let error: String?
  }
  guard let fields = try? JSONDecoder().decode(Fields.self, from: line) else { throw RemoteError.garbled }
  if let error = fields.error { throw RemoteError.refused(error) }
  if let matches = fields.matches { return .matches(matches) }
  if let done = fields.done { return .done(done) }
  if fields.ping == true { return .ping }
  throw RemoteError.garbled
}

/// The lines of one search. Closing it cancels the search on the computer.
public protocol SearchStream: Sendable {
  func nextSearch() async throws -> SearchLine
  func close() async
}

/// What a replacement would change.
public struct ReplacementPreview: Decodable, Equatable, Sendable {
  public struct Line: Decodable, Hashable, Sendable {
    public let line: Int
    public let before: String
    public let after: String
  }

  public struct File: Decodable, Hashable, Sendable, Identifiable {
    public let path: String
    public let revision: String
    public let lines: [Line]
    /// How many more lines change than are shown.
    public let more: Int
    public var id: String { path }
  }

  public let files: [File]
  /// Whether more files would change than are listed.
  public let truncated: Bool
}

/// What a replacement wrote, and what it left alone.
public struct ReplacementResult: Decodable, Equatable, Sendable {
  public struct Failure: Decodable, Hashable, Sendable {
    public let path: String
    public let reason: String

    /// The reason in words.
    public var words: String {
      switch reason {
      case "changed": String(localized: "changed since the preview")
      case "unsaved": String(localized: "has unsaved changes on the computer")
      default: String(localized: "could not be written")
      }
    }
  }

  public let written: [String]
  public let failed: [Failure]
}

/// What a change would meet.
public struct ChangePlan: Decodable, Equatable, Sendable {
  /// `exists` or `inside`; nil when nothing is in the way.
  public let conflict: String?
  /// A free path to use instead of a taken one.
  public let suggestion: String?
  public let folder: Bool
  /// How many entries a folder holds, at all depths.
  public let entries: Int
  /// Whether there are more than were counted.
  public let more: Bool
  public let revision: String
}
