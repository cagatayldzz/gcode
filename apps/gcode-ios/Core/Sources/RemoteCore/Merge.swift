import Foundation

/// The outcome of putting two sets of changes to one text together.
public struct Merged: Equatable, Sendable {
  public let text: String
  /// How many places both sides changed differently; each is marked in the text with both.
  public let conflicts: Int
}

/// Lines of `base` from `start` to `end` that one side replaced.
private struct Hunk {
  var start: Int
  var end: Int
  var lines: [String]
}

/// The places where `other` differs from `base`.
private func hunks(from base: [String], to other: [String]) -> [Hunk] {
  var removed = Set<Int>()
  var inserted = Set<Int>()
  for change in other.difference(from: base) {
    switch change {
    case .remove(let offset, _, _): removed.insert(offset)
    case .insert(let offset, _, _): inserted.insert(offset)
    }
  }
  var found: [Hunk] = []
  var (old, new) = (0, 0)
  while old < base.count || new < other.count {
    if !removed.contains(old) && !inserted.contains(new) {
      (old, new) = (old + 1, new + 1)
      continue
    }
    var hunk = Hunk(start: old, end: old, lines: [])
    while removed.contains(old) || inserted.contains(new) {
      if removed.contains(old) {
        old += 1
      } else {
        hunk.lines.append(other[new])
        new += 1
      }
    }
    hunk.end = old
    found.append(hunk)
  }
  return found
}

/// One side's version of the lines `start` to `end` of `base`, given the hunks it has inside them.
private func version(of base: [String], _ start: Int, _ end: Int, with hunks: [Hunk]) -> [String] {
  var lines: [String] = []
  var at = start
  for hunk in hunks {
    lines += base[at..<hunk.start]
    lines += hunk.lines
    at = hunk.end
  }
  return lines + base[at..<end]
}

/// A text in lines that keep their breaks, so that joining them gives the text back.
func brokenLines(_ text: String) -> [String] {
  var lines: [String] = []
  var line = String.UnicodeScalarView()
  for scalar in text.unicodeScalars {
    line.append(scalar)
    if scalar == "\n" {
      lines.append(String(line))
      line = String.UnicodeScalarView()
    }
  }
  if !line.isEmpty { lines.append(String(line)) }
  return lines
}

/// Puts the changes of `mine` and `theirs` since `base` together, line by line. What only one side changed is taken; what both
/// changed differently is kept twice between markers, for the user to decide.
public func merge(base: String, mine: String, theirs: String) -> Merged {
  if mine == theirs || theirs == base { return Merged(text: mine, conflicts: 0) }
  if mine == base { return Merged(text: theirs, conflicts: 0) }
  let original = brokenLines(base)
  var left = hunks(from: original, to: brokenLines(mine))[...]
  var right = hunks(from: original, to: brokenLines(theirs))[...]
  var result: [String] = []
  var conflicts = 0
  var at = 0
  // A marker starts its own line, also after a last line without a break.
  func ended(_ lines: [String]) -> [String] {
    guard let last = lines.last, !last.hasSuffix("\n") else { return lines }
    return lines.dropLast() + [last + "\n"]
  }
  while !left.isEmpty || !right.isEmpty {
    let start = min(left.first?.start ?? .max, right.first?.start ?? .max)
    var end = start
    var ours: [Hunk] = []
    var others: [Hunk] = []
    // Changes that touch each other are one place, however the two sides split it.
    var grew = true
    while grew {
      grew = false
      while let hunk = left.first, hunk.start <= end {
        ours.append(left.removeFirst())
        end = max(end, hunk.end)
        grew = true
      }
      while let hunk = right.first, hunk.start <= end {
        others.append(right.removeFirst())
        end = max(end, hunk.end)
        grew = true
      }
    }
    result += original[at..<start]
    let a = version(of: original, start, end, with: ours)
    let b = version(of: original, start, end, with: others)
    if others.isEmpty || a == b {
      result += a
    } else if ours.isEmpty {
      result += b
    } else {
      conflicts += 1
      result = ended(result)
      result += ["<<<<<<< phone\n"] + ended(a) + ["=======\n"] + ended(b) + [">>>>>>> computer\n"]
    }
    at = end
  }
  result += original[at...]
  return Merged(text: result.joined(), conflicts: conflicts)
}

/// Whether a text still has the markers of an undecided merge.
public func hasMergeMarkers(_ text: String) -> Bool {
  brokenLines(text).contains { $0.hasPrefix("<<<<<<< phone") || $0.hasPrefix(">>>>>>> computer") }
}
