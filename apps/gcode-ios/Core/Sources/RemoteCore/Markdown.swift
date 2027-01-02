// The blocks of a reply in Markdown, which the system's attributed strings do not lay out. Inline styles are left in the words for
// the system to read.

import Foundation

/// One line of a list.
public struct ListLine: Equatable, Sendable {
  /// How deep it is nested, from 0.
  public let level: Int
  /// The number of an ordered line; nil for a bullet.
  public let number: String?
  /// Whether a task line is ticked; nil when it is not a task.
  public let done: Bool?
  public var words: String
}

/// One block of a reply.
public enum MarkdownBlock: Equatable, Sendable {
  case paragraph(String)
  case heading(level: Int, words: String)
  case code(language: String, text: String)
  case list([ListLine])
  case quote(String)
  case table(header: [String], rows: [[String]])
  case rule
}

/// Splits `text` into its blocks. A fence that has not closed yet, as in a reply that is arriving, is code up to the end.
public func markdownBlocks(_ text: String) -> [MarkdownBlock] {
  var blocks: [MarkdownBlock] = []
  var paragraph: [String] = []
  var list: [ListLine] = []
  var quote: [String] = []
  let lines = text.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")

  // Ends whatever is being gathered.
  func flush() {
    if !paragraph.isEmpty { blocks.append(.paragraph(paragraph.joined(separator: "\n"))) }
    if !list.isEmpty { blocks.append(.list(list)) }
    if !quote.isEmpty { blocks.append(.quote(quote.joined(separator: "\n"))) }
    (paragraph, list, quote) = ([], [], [])
  }

  var at = 0
  while at < lines.count {
    let line = lines[at]
    let trimmed = line.trimmingCharacters(in: .whitespaces)
    at += 1
    if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
      flush()
      let fence = String(trimmed.prefix { $0 == trimmed.first })
      let language = trimmed.dropFirst(fence.count).trimmingCharacters(in: .whitespaces)
      // The code loses the indentation its fence had, as inside a list.
      let indent = line.prefix { $0 == " " }.count
      var code: [String] = []
      while at < lines.count && !lines[at].trimmingCharacters(in: .whitespaces).hasPrefix(fence) {
        code.append(String(lines[at].dropFirst(min(indent, lines[at].prefix { $0 == " " }.count))))
        at += 1
      }
      at += 1
      blocks.append(.code(language: language, text: code.joined(separator: "\n")))
    } else if trimmed.isEmpty {
      flush()
    } else if let heading = heading(trimmed) {
      flush()
      blocks.append(heading)
    } else if ["---", "***", "___"].contains(trimmed) {
      flush()
      blocks.append(.rule)
    } else if trimmed.hasPrefix("|") && at < lines.count && isTableRule(lines[at]) {
      flush()
      let header = cells(trimmed)
      var rows: [[String]] = []
      at += 1
      while at < lines.count && lines[at].trimmingCharacters(in: .whitespaces).hasPrefix("|") {
        // Every row has as many cells as the header.
        let row = cells(lines[at].trimmingCharacters(in: .whitespaces))
        rows.append((0..<header.count).map { $0 < row.count ? row[$0] : "" })
        at += 1
      }
      blocks.append(.table(header: header, rows: rows))
    } else if trimmed.hasPrefix(">") {
      if quote.isEmpty { flush() }
      quote.append(String(trimmed.dropFirst()).trimmingCharacters(in: .whitespaces))
    } else if let item = listLine(line) {
      if list.isEmpty { flush() }
      list.append(item)
    } else if !list.isEmpty && line.hasPrefix(" ") {
      // An indented line goes on with the list's last one.
      list[list.count - 1].words += "\n" + trimmed
    } else {
      if !list.isEmpty || !quote.isEmpty { flush() }
      paragraph.append(line)
    }
  }
  flush()
  return blocks
}

/// A line of one to six `#` and a space; nil for anything else.
private func heading(_ line: String) -> MarkdownBlock? {
  let level = line.prefix { $0 == "#" }.count
  guard level > 0, level <= 6, line.dropFirst(level).first == " " else { return nil }
  return .heading(level: level, words: line.dropFirst(level).trimmingCharacters(in: .whitespaces))
}

/// A bullet, numbered or task line with how deep it is indented; nil for anything else.
private func listLine(_ line: String) -> ListLine? {
  let indent = line.prefix { $0 == " " || $0 == "\t" }
  var rest = line.dropFirst(indent.count)
  var number: String?
  if let first = rest.first, "-*+".contains(first), rest.dropFirst().first == " " {
    rest = rest.dropFirst(2)
  } else {
    let digits = rest.prefix { $0.isASCII && $0.isNumber }
    let after = rest.dropFirst(digits.count)
    guard !digits.isEmpty, digits.count < 10, after.first == "." || after.first == ")", after.dropFirst().first == " " else { return nil }
    number = String(digits)
    rest = after.dropFirst(2)
  }
  var done: Bool?
  if rest.hasPrefix("[ ] ") || rest.hasPrefix("[x] ") || rest.hasPrefix("[X] ") {
    done = !rest.hasPrefix("[ ] ")
    rest = rest.dropFirst(4)
  }
  // Two spaces or a tab are one level.
  let width = indent.reduce(0) { $0 + ($1 == "\t" ? 2 : 1) }
  return ListLine(level: min(width / 2, 4), number: number, done: done, words: String(rest))
}

/// The line under a table's header, which is what makes the lines around it a table.
private func isTableRule(_ line: String) -> Bool {
  let trimmed = line.trimmingCharacters(in: .whitespaces)
  return trimmed.hasPrefix("|") && trimmed.contains("-") && trimmed.allSatisfy { "|-: ".contains($0) }
}

/// The cells of a table line. A `\|` is a bar inside a cell.
private func cells(_ line: String) -> [String] {
  var inner = Substring(line.replacingOccurrences(of: "\\|", with: "\u{1}"))
  if inner.hasPrefix("|") { inner = inner.dropFirst() }
  if inner.hasSuffix("|") { inner = inner.dropLast() }
  return inner.components(separatedBy: "|").map { $0.replacingOccurrences(of: "\u{1}", with: "|").trimmingCharacters(in: .whitespaces) }
}
