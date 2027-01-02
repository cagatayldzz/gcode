import Foundation

/// A message of the user as it is shown: what is attached to it apart from its words, split as the computer splits it.
public struct SentMessage: Equatable, Sendable {
  /// One attached path, with the number its mark in the words names.
  public struct File: Identifiable, Equatable, Sendable {
    public let number: Int
    public let path: String
    public var id: Int { number }
    public var name: String { (path as NSString).lastPathComponent }
    public var isPicture: Bool { Self.pictures.contains((path as NSString).pathExtension.lowercased()) }

    static let pictures: Set<String> = ["png", "jpg", "jpeg", "gif", "webp", "bmp"]
    static let videos: Set<String> = ["mov", "mp4", "m4v", "webm", "mkv", "avi"]
  }

  /// The words without the mentions of the attachments.
  public let words: String
  public let files: [File]

  /// What the computer answers for an attached picture.
  public struct Picture: Decodable, Sendable {
    public let image: Data
  }

  /// Attachments are sent as a last paragraph of mentions, in the order of their marks. Pictures and videos mentioned anywhere
  /// else in a message without such a paragraph are taken out too, as earlier versions wrote them after the words.
  public init(_ text: String) {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    let break_ = trimmed.range(of: "\n\n", options: .backwards)
    let last = break_.map { String(trimmed[$0.upperBound...]) } ?? trimmed
    if let paths = Self.onlyMentions(last) {
      let head = break_.map { String(trimmed[..<$0.lowerBound]) } ?? ""
      words = head.trimmingCharacters(in: .whitespacesAndNewlines)
      files = Self.numbered(paths)
      return
    }
    var media: [String] = []
    var rest = trimmed
    for path in Self.mentions(trimmed) where !media.contains(path) {
      let kind = (path as NSString).pathExtension.lowercased()
      guard File.pictures.contains(kind) || File.videos.contains(kind) else { continue }
      rest = rest.replacingOccurrences(of: "@\"\(path)\"", with: "").replacingOccurrences(of: "@\(path)", with: "")
      media.append(path)
    }
    if media.isEmpty {
      words = trimmed
      files = []
      return
    }
    // Removing a mention leaves its spaces behind; lines are kept and the gaps inside them are closed.
    words = rest.split(separator: "\n", omittingEmptySubsequences: false)
      .map { $0.split(whereSeparator: \.isWhitespace).joined(separator: " ") }
      .joined(separator: "\n")
      .trimmingCharacters(in: .whitespacesAndNewlines)
    // Pictures come first, which keeps the marks of older messages right; each group keeps its order.
    let pictures = media.filter { File.pictures.contains(($0 as NSString).pathExtension.lowercased()) }
    files = Self.numbered(pictures + media.filter { !pictures.contains($0) })
  }

  private static func numbered(_ paths: [String]) -> [File] {
    paths.enumerated().map { File(number: $0.offset + 1, path: $0.element) }
  }

  /// The paths of a paragraph that holds nothing but mentions; nil for any other.
  private static func onlyMentions(_ paragraph: String) -> [String]? {
    var rest = Substring(paragraph.trimmingCharacters(in: .whitespacesAndNewlines))
    var found: [String] = []
    while !rest.isEmpty {
      guard rest.first == "@" else { return nil }
      rest = rest.dropFirst()
      let path: Substring
      if rest.first == "\"" {
        rest = rest.dropFirst()
        guard let quote = rest.firstIndex(of: "\"") else { return nil }
        path = rest[..<quote]
        rest = rest[rest.index(after: quote)...]
      } else {
        path = rest.prefix { !$0.isWhitespace }
        rest = rest.dropFirst(path.count)
      }
      guard !path.isEmpty, rest.first?.isWhitespace ?? true else { return nil }
      found.append(String(path))
      rest = rest.drop(while: \.isWhitespace)
    }
    return found.isEmpty ? nil : found
  }

  /// The paths mentioned anywhere in a text, each `@` at the start of a word.
  private static func mentions(_ text: String) -> [String] {
    var found: [String] = []
    var rest = Substring(text)
    var atWordStart = true
    while let first = rest.first {
      rest = rest.dropFirst()
      guard first == "@", atWordStart else {
        atWordStart = first.isWhitespace
        continue
      }
      atWordStart = false
      var path: Substring
      if rest.first == "\"" {
        rest = rest.dropFirst()
        path = rest.prefix { $0 != "\"" }
        rest = rest.dropFirst(path.count + 1)
      } else {
        path = rest.prefix { !$0.isWhitespace }
        rest = rest.dropFirst(path.count)
      }
      while let end = path.last, ",;:.)?!".contains(end) { path = path.dropLast() }
      if !path.isEmpty { found.append(String(path)) }
    }
    return found
  }
}
