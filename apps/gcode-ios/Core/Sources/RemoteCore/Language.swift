import Foundation

/// What can be asked of the computer's language server about a file. Lines and columns start at 0 and a column counts UTF-16
/// units, as the computer counts them.
public enum LanguageAction: Equatable, Sendable {
  case diagnostics
  case completion(TextPlace)
  case hover(TextPlace)
  /// The declarations of the project named like the query.
  case symbols(query: String)
  case definition(TextPlace)
  case references(TextPlace)
  /// A preview of giving the symbol there a new name.
  case rename(TextPlace, name: String)
  /// Previews of the fixes offered for the line.
  case fixes(TextPlace)
  /// A preview of the file as its server would format it.
  case format
  /// The declarations of the file.
  case outline

  /// The fields of a request that say what is asked.
  var fields: [String: Any] {
    switch self {
    case .diagnostics: ["action": "diagnostics"]
    case .format: ["action": "format"]
    case .outline: ["action": "outline"]
    case .symbols(let query): ["action": "symbols", "query": query]
    case .completion(let place): Self.at(place, "completion")
    case .hover(let place): Self.at(place, "hover")
    case .definition(let place): Self.at(place, "definition")
    case .references(let place): Self.at(place, "references")
    case .fixes(let place): Self.at(place, "fixes")
    case .rename(let place, let name): Self.at(place, "rename").merging(["name": name]) { $1 }
    }
  }

  private static func at(_ place: TextPlace, _ action: String) -> [String: Any] {
    ["action": action, "line": place.line, "column": place.column]
  }
}

/// A place in a text as a language server names it.
public struct TextPlace: Equatable, Hashable, Sendable {
  public let line: Int
  public let column: Int

  public init(line: Int, column: Int) {
    self.line = line
    self.column = column
  }

  /// The place of an offset counted in UTF-16 units, which is how a text view counts.
  public init(offset: Int, in text: String) {
    var (line, column) = (0, 0)
    for unit in text.utf16.prefix(max(0, offset)) {
      if unit == 10 {
        (line, column) = (line + 1, 0)
      } else {
        column += 1
      }
    }
    self.init(line: line, column: column)
  }

  /// The offset in UTF-16 units of this place; a place past a line's end is at its end.
  public func offset(in text: String) -> Int {
    var (offset, line, column) = (0, 0, 0)
    for unit in text.utf16 {
      if line == self.line && (column == self.column || unit == 10 || unit == 13) { break }
      offset += 1
      if unit == 10 {
        (line, column) = (line + 1, 0)
      } else {
        column += 1
      }
    }
    return offset
  }
}

/// The problems the server reports for one version of a file.
public struct Diagnostics: Decodable, Equatable, Sendable {
  public struct Problem: Decodable, Hashable, Sendable {
    public let line: Int
    public let column: Int
    /// `error`, `warning`, `info` or `hint`.
    public let severity: String
    public let message: String
    public let source: String?
    public var place: TextPlace { TextPlace(line: line, column: column) }
  }

  /// False while the server has not looked at this version yet, which is not the same as no problems.
  public let reported: Bool
  public let problems: [Problem]
}

/// The names a server suggests at a place.
public struct Completions: Decodable, Equatable, Sendable {
  public struct Item: Decodable, Hashable, Sendable {
    public let label: String
    public let detail: String?
  }

  public let items: [Item]
}

/// What the server says about the symbol at a place.
public struct HoverText: Decodable, Equatable, Sendable {
  public let text: String
}

/// The declarations found by name.
public struct SymbolList: Decodable, Equatable, Sendable {
  public struct Symbol: Decodable, Hashable, Sendable {
    public let name: String
    public let container: String?
    public let path: String
    public let line: Int
    public let column: Int
  }

  public let symbols: [Symbol]
}

/// Where a symbol is defined or used.
public struct PlaceList: Decodable, Equatable, Sendable {
  public struct Found: Decodable, Hashable, Sendable {
    public let path: String
    public let line: Int
    public let column: Int
    /// The line itself.
    public let text: String?
  }

  public let places: [Found]
  /// How many lie outside the project, which the phone cannot open.
  public let outside: Int
}

/// An edit of one or several files as it would be, which can be applied once.
public struct EditPreview: Decodable, Equatable, Sendable {
  public struct Hunk: Decodable, Hashable, Sendable {
    /// The number of the first line, from 1.
    public let line: Int
    public let before: String
    public let after: String
  }

  public struct File: Decodable, Hashable, Sendable {
    public let path: String
    public let edits: Int
    public let hunks: [Hunk]
  }

  /// What names this preview when it is applied.
  public let plan: String
  public let files: [File]
  /// The name of a Quick Fix.
  public let title: String?
}

/// The fixes offered for a line.
public struct FixList: Decodable, Equatable, Sendable {
  public let fixes: [EditPreview]
}

/// The declarations of a file, nested ones with a greater depth.
public struct Outline: Decodable, Equatable, Sendable {
  public struct Symbol: Decodable, Equatable, Sendable {
    public let name: String
    public let line: Int
    public let depth: Int
  }

  public let symbols: [Symbol]
}

/// What applying a preview wrote.
public struct Applied: Decodable, Equatable, Sendable {
  public let files: Int
}

/// The version an answer was made for.
private struct Versioned: Decodable {
  let version: String
}

/// An answer about a file together with the version of the file it is about.
public struct About<Value: Decodable & Sendable>: Decodable, Sendable {
  public let version: String
  public let value: Value

  public init(from decoder: Decoder) throws {
    version = try Versioned(from: decoder).version
    value = try Value(from: decoder)
  }
}

extension Session {
  /// Asks the language server about a file as it was read. It takes a connection of its own, which is closed when the task is
  /// cancelled: the computer then gives the work up. An answer about another version than the one asked about is dropped.
  public func ask<Value: Decodable & Sendable>(
    _ action: LanguageAction, about file: FileRef, version: String, as type: Value.Type
  ) async throws -> Value {
    let request = Request.language(file.place, path: file.path, version: version, action)
    let connection = await connection()
    let answer: Answer<About<Value>>
    do {
      answer = try await withTaskCancellationHandler {
        try await connection.call(request, as: About<Value>.self, known: nil)
      } onCancel: {
        Task { await connection.close() }
      }
      await connection.close()
    } catch {
      await connection.close()
      throw error
    }
    try Task.checkCancellation()
    guard case .value(let about, _) = answer, about.version == version else { throw CancellationError() }
    return about.value
  }
}
