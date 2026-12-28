import Foundation

/// The rendered form a file has besides its source.
public enum Rendering: Sendable {
  case markdown, json, table(delimiter: Character), svg

  public init?(file: String) {
    switch file.lowercased().split(separator: ".").last {
    case "md", "markdown": self = .markdown
    case "json": self = .json
    case "csv": self = .table(delimiter: ",")
    case "tsv": self = .table(delimiter: "\t")
    case "svg": self = .svg
    default: return nil
    }
  }
}

/// The most rows of a table that are drawn.
public let tableLimit = 1_000

/// The cells of a comma or tab separated text, with quoted cells that may hold the delimiter and line breaks.
public func table(of text: String, delimiter: Character) -> [[String]] {
  var rows: [[String]] = []
  var row: [String] = []
  var cell = ""
  var quoted = false
  var characters = text.makeIterator()
  var next = characters.next()
  while let character = next, rows.count < tableLimit {
    next = characters.next()
    if quoted {
      if character != "\"" {
        cell.append(character)
      } else if next == "\"" {
        cell.append("\"")
        next = characters.next()
      } else {
        quoted = false
      }
    } else if character == "\"" && cell.isEmpty {
      quoted = true
    } else if character == delimiter {
      row.append(cell)
      cell = ""
    } else if character == "\n" || character == "\r\n" {
      rows.append(row + [cell])
      (row, cell) = ([], "")
    } else {
      cell.append(character)
    }
  }
  if (!row.isEmpty || !cell.isEmpty) && rows.count < tableLimit { rows.append(row + [cell]) }
  return rows
}

/// One value of a JSON file as a tree to open and close.
public struct JSONNode: Identifiable, Sendable {
  public let id: String
  public let label: String
  public let value: String
  public let children: [JSONNode]?

  /// The tree of a JSON text; nil when it is not one.
  public static func tree(of text: String) -> JSONNode? {
    guard let object = try? JSONSerialization.jsonObject(with: Data(text.utf8), options: .fragmentsAllowed) else { return nil }
    return JSONNode(object, label: "root", id: "")
  }

  private init(_ object: Any, label: String, id: String) {
    self.id = id
    self.label = label
    if let object = object as? [String: Any] {
      value = "{\(object.count)}"
      children = object.keys.sorted().map { JSONNode(object[$0]!, label: $0, id: "\(id)/\($0)") }
    } else if let array = object as? [Any] {
      value = "[\(array.count)]"
      children = array.enumerated().map { JSONNode($0.element, label: String($0.offset), id: "\(id)/\($0.offset)") }
    } else {
      let data = try? JSONSerialization.data(withJSONObject: object, options: [.fragmentsAllowed, .withoutEscapingSlashes])
      value = data.map { String(decoding: $0, as: UTF8.self) } ?? ""
      children = nil
    }
  }
}

/// Bytes as rows of an offset, sixteen values in hexadecimal and the same as characters.
public func hexRows(of data: Data, offset: Int) -> [String] {
  let bytes = [UInt8](data)
  return stride(from: 0, to: bytes.count, by: 16).map { start in
    let row = bytes[start..<min(start + 16, bytes.count)]
    let hex = row.map { String(format: "%02x", $0) }.joined(separator: " ")
    let text = String(row.map { (32..<127).contains($0) ? Character(UnicodeScalar($0)) : "." })
    return String(format: "%08x  ", offset + start) + hex.padding(toLength: 47, withPad: " ", startingAt: 0) + "  " + text
  }
}
