import Foundation

/// The script a previewed page is given so that it reports its console, errors and requests.
public let diagnosticsScript: String = Bundle.module.url(forResource: "diagnostics", withExtension: "js")
  .flatMap { try? String(contentsOf: $0, encoding: .utf8) } ?? ""

/// One line a previewed page reported, with what looks like a secret already hidden.
public struct Diagnostic: Identifiable, Equatable, Sendable {
  public enum Kind: String, CaseIterable, Sendable {
    case console, network
  }

  public let id: Int
  public let kind: Kind
  public let isError: Bool
  public let text: String
}

/// The latest lines of a previewed page. Older ones are dropped, so that a page that writes without end costs no more.
public struct DiagnosticLog: Equatable, Sendable {
  public static let limit = 300

  public private(set) var entries: [Diagnostic] = []
  private var next = 0

  public init() {}

  /// Takes what the script posted; anything else is ignored, since a page can post what it likes.
  public mutating func add(_ message: Any) {
    guard let fields = message as? [String: Any], let kind = (fields["kind"] as? String).flatMap(Diagnostic.Kind.init),
      let text = fields["text"] as? String
    else { return }
    entries.append(Diagnostic(id: next, kind: kind, isError: fields["level"] as? String == "error", text: redacted(String(text.prefix(4000)))))
    next += 1
    if entries.count > Self.limit { entries.removeFirst(entries.count - Self.limit) }
  }

  public mutating func clear() {
    entries = []
  }
}

/// What is put in the place of a secret.
private let hidden = "[redacted]"

/// The names whose values are secrets: in an address, in a header-like line or in an object written to the console.
private let secretName =
  "[A-Za-z0-9_.-]*(?:token|secret|passw(?:or)?d|pwd|api[-_]?key|authorization|cookie|session|credential|signature|private[-_]?key)[A-Za-z0-9_.-]*"

/// What to hide, each with what stays of the match. The order matters: the whole of a scheme's value is taken before the name
/// in front of it.
private let rules: [(NSRegularExpression, String)] = [
  // The value of `Bearer …` and `Basic …`.
  (#"\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]+"#, "$1 \(hidden)"),
  // A signed web token on its own.
  (#"\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+"#, hidden),
  // Keys with a well-known beginning.
  (#"\b(?:sk-|ghp_|gho_|github_pat_|glpat-|xox[abp]-|AKIA)[A-Za-z0-9_-]{8,}"#, hidden),
  // The user and password of an address.
  (#"(://)[^/\s:@]+:[^/\s@]+@"#, "$1\(hidden)@"),
  // Parameters of an address, including the short names that only mean a secret there.
  ("([?&#](?:\(secretName)|key|code|auth|sig)=)[^&#\\s\"']+", "$1\(hidden)"),
  // `name: value`, `name=value` and `"name": "value"`.
  ("(\\b\(secretName)[\"']?\\s*[:=]\\s*[\"']?)(?!\\[redacted\\]|Bearer\\b|Basic\\b)[^\\s\"',;&}]+", "$1\(hidden)"),
].compactMap { pattern, template in
  (try? NSRegularExpression(pattern: pattern, options: .caseInsensitive)).map { ($0, template) }
}

/// `text` with what looks like a secret replaced. It cannot promise to find every one.
public func redacted(_ text: String) -> String {
  rules.reduce(text) { text, rule in
    rule.0.stringByReplacingMatches(in: text, range: NSRange(text.startIndex..., in: text), withTemplate: rule.1)
  }
}
