import CryptoKit
import Foundation

/// Changes to a file that the computer does not have yet, with what they were made from.
public struct Draft: Codable, Equatable, Sendable {
  public var file: FileRef
  public var text: String
  /// The text the changes started from, which a merge needs.
  public var baseText: String
  /// The revision of the file on the computer's disk the changes started from.
  public var base: String?
  /// The revision of the desktop's unsaved text that was taken into account.
  public var seen: String?
  public var encoding: String
  public var eol: LineEnding
  public var indent: Indent
  /// Whether a merge left places marked that still have to be decided.
  public var marked: Bool

  public init(
    file: FileRef, text: String, baseText: String, base: String?, seen: String? = nil, encoding: String = "utf-8",
    eol: LineEnding = .lf, indent: Indent = Indent(), marked: Bool = false
  ) {
    self.file = file
    self.text = text
    self.baseText = baseText
    self.base = base
    self.seen = seen
    self.encoding = encoding
    self.eol = eol
    self.indent = indent
    self.marked = marked
  }
}

/// The drafts of one pairing, a file each, so that they survive the app being closed and the computer being away.
public struct DraftStore: Sendable {
  private let folder: URL

  /// Drafts below `root`, apart from those of other computers.
  public init(root: URL, pin: String) {
    folder = root.appending(path: Self.name(pin), directoryHint: .isDirectory)
  }

  /// Drops the drafts of this computer only.
  public func removeAll() {
    try? FileManager.default.removeItem(at: folder)
  }

  /// Drops the drafts of every computer.
  public static func removeAll(in root: URL) {
    try? FileManager.default.removeItem(at: root)
  }

  public func draft(of file: FileRef) -> Draft? {
    guard let data = try? Data(contentsOf: url(of: file)) else { return nil }
    return try? JSONDecoder().decode(Draft.self, from: data)
  }

  /// Every draft, by path.
  public func all() -> [Draft] {
    let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
    let drafts = files.compactMap { try? JSONDecoder().decode(Draft.self, from: Data(contentsOf: $0)) }
    return drafts.sorted { $0.file.path < $1.file.path }
  }

  public func save(_ draft: Draft) throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try JSONEncoder().encode(draft).write(to: url(of: draft.file), options: .atomic)
  }

  public func remove(_ file: FileRef) {
    try? FileManager.default.removeItem(at: url(of: file))
  }

  private func url(of file: FileRef) -> URL {
    folder.appending(path: Self.name("\(file.place.key)\u{0}\(file.place.value)\u{0}\(file.path)"))
  }

  /// A file name that stands for any text without repeating it.
  private static func name(_ text: String) -> String {
    SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
  }
}
