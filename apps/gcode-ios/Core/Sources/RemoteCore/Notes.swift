import Foundation

/// One note, by the project it belongs to and its id there. Every request about it names both, so that switching projects can
/// never send an edit to another project's note.
public struct NoteRef: Codable, Hashable, Sendable {
  public let project: String
  public let id: String

  public init(project: String, id: String) {
    self.project = project
    self.id = id
  }
}

/// The notes of a project that match a search, pinned ones first.
public struct NoteList: Decodable, Equatable, Sendable {
  public struct Row: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let title: String
    public let preview: String
    public let pinned: Bool
    /// Seconds since 1970.
    public let updated: UInt64
  }

  public let notes: [Row]
}

/// A note as the computer has it.
public struct Note: Decodable, Equatable, Sendable {
  public let id: String
  public let title: String
  public let text: String
  public let pinned: Bool
  /// The name of what it says now, which a change of it has to name.
  public let revision: String
}

/// The answer about one note. A change that was not made is a conflict, with the note as it is now unless it was deleted.
public struct NoteReply: Decodable, Equatable, Sendable {
  public let note: Note?
  public let conflict: Bool?

  public var isConflict: Bool { conflict == true }
}

/// What was written and is not on the computer yet.
public struct NoteDraft: Codable, Equatable, Sendable {
  public var title: String
  public var text: String
  /// The revision it was written over; nil for a note the computer does not have.
  public var base: String?

  public init(title: String = "", text: String = "", base: String? = nil) {
    self.title = title
    self.text = text
    self.base = base
  }

  /// The draft after the words of one field changed, starting from the note on screen when nothing was written yet.
  public static func writing(over note: Note?, _ draft: NoteDraft?, title: String? = nil, text: String? = nil) -> NoteDraft {
    var next = draft ?? NoteDraft(title: note?.title ?? "", text: note?.text ?? "", base: note?.revision)
    if let title { next.title = title }
    if let text { next.text = text }
    return next
  }

  /// The request that saves it. It never overwrites a note that changed since `base`.
  public func saving(_ ref: NoteRef) -> Request {
    if let base {
      .editNote(ref, revision: base, title: title, text: text)
    } else {
      .createNote(ref, title: title, text: text)
    }
  }

  /// Whether the note was changed or deleted on the computer since the draft was begun.
  public func conflicts(with note: Note?) -> Bool {
    guard base != nil else { return false }
    guard let note else { return true }
    return note.revision != base && (note.title != title || note.text != text)
  }

  /// What is left to save after `sent` was saved as `note`: nothing, unless more was written meanwhile.
  public func remaining(after sent: NoteDraft, saved note: Note) -> NoteDraft? {
    self == sent ? nil : NoteDraft(title: title, text: text, base: note.revision)
  }
}

/// An extension of the computer.
public struct ExtensionList: Decodable, Equatable, Sendable {
  public struct Entry: Decodable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let description: String
    public let enabled: Bool
    public let switchable: Bool
    public let recommended: Bool
    public let restartDue: Bool
    /// What the computer needs for it, in words.
    public let requirement: String?
  }

  public let extensions: [Entry]
}
