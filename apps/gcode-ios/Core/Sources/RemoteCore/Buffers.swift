import Foundation

/// The line endings of a file as the computer found them.
public enum LineEnding: String, Codable, Sendable {
  case lf, crlf, mixed
}

/// The text of the desktop's editor that it has not saved.
public struct DesktopText: Codable, Equatable, Sendable {
  public let revision: String
  public let text: String

  public init(revision: String, text: String) {
    self.revision = revision
    self.text = text
  }
}

/// How one step of indentation is written in a file.
public struct Indent: Codable, Equatable, Sendable {
  public let size: Int
  public let tabs: Bool

  public init(size: Int = 2, tabs: Bool = false) {
    self.size = size
    self.tabs = tabs
  }

  public var unit: String { tabs ? "\t" : String(repeating: " ", count: max(1, size)) }
}

/// One file as the computer shows it: its whole text when it can be edited, a picture, or a page of something larger.
public struct FileBuffer: Decodable, Equatable, Sendable {
  public enum Kind: String, Decodable, Sendable {
    case text, image, binary
  }

  public let kind: Kind
  public let text: String?
  /// The bytes of a picture or of a page of a binary file, in base64.
  public let data: Data?
  public let revision: String?
  /// How the characters are written, which a save names again.
  public let encoding: String?
  public let eol: LineEnding?
  public let editable: Bool?
  public let indent: Indent?
  public let unsaved: DesktopText?
  public let size: Int
  public let page: Int?
  public let pages: Int?
  /// Where a binary page starts in the file.
  public let offset: Int?
}

/// What a save sends: the text and the states of the computer it was made from.
public struct SaveEdit: Equatable, Sendable {
  public let base: String?
  public let unsaved: String?
  public let encoding: String
  public let eol: LineEnding
  public let text: String

  public init(base: String?, unsaved: String?, encoding: String, eol: LineEnding, text: String) {
    self.base = base
    self.unsaved = unsaved
    self.encoding = encoding
    self.eol = eol
    self.text = text
  }
}

/// The file as it is on the computer's disk.
public struct DiskText: Codable, Equatable, Sendable {
  public let text: String
  public let revision: String
  public let encoding: String
  public let eol: LineEnding
}

/// The answer to a save: the new revision, or what is there instead. A conflict without `current` means the file is gone.
public struct SaveAnswer: Decodable, Equatable, Sendable {
  public let saved: Bool
  public let revision: String?
  public let current: DiskText?
  public let unsaved: DesktopText?
}

/// The earlier versions of a file that the computer keeps.
public struct FileVersions: Decodable, Equatable, Sendable {
  public struct Version: Decodable, Hashable, Sendable, Identifiable {
    /// When it was replaced, in milliseconds since 1970.
    public let saved: Int
    public let size: Int
    public var id: Int { saved }
    public var date: Date { Date(timeIntervalSince1970: Double(saved) / 1000) }
  }

  public let versions: [Version]
}

/// The text of one earlier version.
public struct VersionText: Decodable, Equatable, Sendable {
  public let text: String
}
