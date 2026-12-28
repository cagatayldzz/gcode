import Foundation

/// What a run of source text is, which the editor turns into a color.
public enum TokenKind: Sendable {
  case comment, string, number, keyword, name, heading
}

/// A stretch of a text, counted in UTF-16 units as the text views do.
public struct Token: Equatable, Sendable {
  public let range: NSRange
  public let kind: TokenKind
}

/// The longest text that is colored.
public let highlightLimit = 200_000

/// The words a language reserves, the common ones of the C family and the scripting languages together.
private let keywords: Set<String> = [
  "actor", "and", "as", "async", "await", "bool", "break", "case", "catch", "char", "class", "const", "continue", "crate", "def",
  "default", "defer", "del", "do", "double", "dyn", "elif", "else", "enum", "esac", "except", "export", "extends", "extension",
  "false", "fi", "final", "finally", "float", "fn", "for", "from", "func", "function", "go", "guard", "if", "impl", "implements",
  "import", "in", "init", "int", "interface", "is", "lambda", "let", "loop", "match", "mod", "mut", "new", "nil", "none",
  "not", "null", "or", "override", "package", "pass", "private", "protocol", "pub", "public", "raise", "ref", "return", "self",
  "static", "struct", "super", "switch", "then", "this", "throw", "throws", "trait", "true", "try", "type", "typeof", "use",
  "var", "void", "weak", "where", "while", "with", "yield", "None", "True", "False", "Self",
]

/// The colored runs of a file, told from its name. A file of an unknown kind has strings and numbers only.
public func highlights(of text: String, file: String) -> [Token] {
  guard text.utf16.count <= highlightLimit else { return [] }
  let name = file.lowercased()
  let kind = name.split(separator: ".").last.map(String.init) ?? ""
  if ["md", "markdown"].contains(kind) {
    return matches(#"(?m)(^#{1,6}[^\n]*)|(```[\s\S]*?```|`[^`\n]*`)"#, in: text) { match, _ in
      match.range(at: 1).location != NSNotFound ? .heading : .string
    }
  }
  let hashes = ["py", "sh", "bash", "zsh", "toml", "yaml", "yml", "rb", "conf", "env", "gitignore"].contains(kind) || name.hasSuffix("dockerfile")
  let data = ["json", "toml", "yaml", "yml"].contains(kind)
  var comment = hashes ? #"#[^\n]*"# : #"//[^\n]*|/\*[\s\S]*?\*/"#
  if ["html", "xml", "svg"].contains(kind) { comment = #"<!--[\s\S]*?-->"# }
  if ["sql", "lua"].contains(kind) { comment = #"--[^\n]*"# }
  // A single quote starts a lifetime or a label in some languages, so only a closed character is a string there.
  let single = ["rs", "swift"].contains(kind) ? #"'(?:\\.|[^'\\\n])'"# : #"'(?:\\.|[^'\\\n])*'"#
  let pattern = "(\(comment))|(\"(?:\\\\.|[^\"\\\\\\n])*\"|`(?:\\\\.|[^`\\\\])*`|\(single))|\\b(\\d[\\w.]*)\\b|\\b([A-Za-z_]\\w*)\\b"
  return matches(pattern, in: text) { match, string in
    if match.range(at: 1).location != NSNotFound { return .comment }
    if match.range(at: 2).location != NSNotFound {
      // A string before a colon is a key in a data file.
      let after = NSMaxRange(match.range)
      let rest = string.substring(with: NSRange(location: after, length: min(8, string.length - after)))
      return data && rest.trimmingCharacters(in: .whitespaces).hasPrefix(":") ? .name : .string
    }
    if match.range(at: 3).location != NSNotFound { return .number }
    return keywords.contains(string.substring(with: match.range(at: 4))) ? .keyword : nil
  }
}

/// The runs a pattern finds, each given its kind.
private func matches(_ pattern: String, in text: String, kind: (NSTextCheckingResult, NSString) -> TokenKind?) -> [Token] {
  guard let expression = try? NSRegularExpression(pattern: pattern) else { return [] }
  let string = text as NSString
  return expression.matches(in: text, range: NSRange(location: 0, length: string.length)).compactMap { match in
    kind(match, string).map { Token(range: match.range, kind: $0) }
  }
}

/// What a new line starts with after `line`: its indentation, and one step more after what opens a block.
public func indentation(after line: String, unit: String) -> String {
  let leading = String(line.prefix { $0 == " " || $0 == "\t" })
  let opens = line.trimmingCharacters(in: .whitespaces).last.map { "{[(:".contains($0) } ?? false
  return opens ? leading + unit : leading
}

/// Whole lines moved one step in, or out.
public func shifted(_ lines: String, unit: String, outward: Bool) -> String {
  let moved = brokenLines(lines).map { line -> String in
    if !outward { return line == "\n" ? line : unit + line }
    if line.hasPrefix("\t") { return String(line.dropFirst()) }
    let spaces = line.prefix { $0 == " " }.count
    return String(line.dropFirst(min(spaces, unit == "\t" ? 2 : unit.count)))
  }
  return moved.joined()
}

/// A block that can be folded: its first line stays, the lines after it up to `last` hide. Lines count from 0.
public struct Fold: Equatable, Sendable {
  public let first: Int
  public let last: Int
}

/// The blocks of a text by indentation, which works for every language: a line followed by deeper ones starts a block.
public func folds(of text: String) -> [Fold] {
  // The depth of each line; nil for an empty one, which belongs to the block around it.
  let depths: [Int?] = brokenLines(text).map { line in
    var depth = 0
    for character in line.unicodeScalars {
      if character == " " { depth += 1 } else if character == "\t" { depth += 4 } else { return character == "\n" || character == "\r" ? nil : depth }
    }
    return nil
  }
  var found: [Fold] = []
  var open: [(line: Int, depth: Int)] = []
  var previous: (line: Int, depth: Int)?
  func close(to depth: Int) {
    while let block = open.last, block.depth >= depth, let previous {
      found.append(Fold(first: block.line, last: previous.line))
      open.removeLast()
    }
  }
  for (line, depth) in depths.enumerated() {
    guard let depth else { continue }
    close(to: depth)
    if let previous, depth > previous.depth { open.append(previous) }
    previous = (line, depth)
  }
  close(to: 0)
  return found.sorted { $0.first < $1.first }
}
