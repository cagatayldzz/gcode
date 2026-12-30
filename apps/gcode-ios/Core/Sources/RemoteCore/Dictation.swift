import Foundation

/// One dictation, from the first word to the text the user reviews. It holds no audio: only the words, in memory.
///
/// Every stretch of recording has a number. What the recogniser or a permission request reports for an earlier number is
/// dropped, so that a late answer never changes text that was paused, edited or cancelled since.
public struct Dictation: Equatable, Sendable {
  public enum Phase: Equatable, Sendable {
    /// Nothing was recorded, or it was cancelled.
    case idle
    /// Waiting for permission and the microphone.
    case starting
    case recording
    /// The microphone is off and the last words are still being recognised.
    case stopping
    case paused
    /// Why nothing more can be recorded; the words so far stay.
    case failed(String)
  }

  public private(set) var phase = Phase.idle
  /// The number of the current stretch.
  public private(set) var run = 0
  /// The words of earlier stretches, with the user's corrections.
  private var kept = ""
  /// Utterances of this stretch that the recogniser has started over from.
  private var done = ""
  /// The latest result of this stretch.
  private var latest = ""
  /// Whether that result closed an utterance, after which the recogniser may start over.
  private var ended = false

  public init() {}

  public var transcript: String { Self.join(Self.join(kept, done), latest) }

  /// Whether the words are still changing by themselves, when they cannot be edited or inserted.
  public var capturing: Bool {
    switch phase {
    case .starting, .recording, .stopping: true
    case .idle, .paused, .failed: false
    }
  }

  public func isCurrent(_ run: Int) -> Bool { run == self.run && capturing }

  /// Begins a stretch and returns its number; nil while one is under way.
  public mutating func start() -> Int? {
    guard !capturing else { return nil }
    run += 1
    phase = .starting
    return run
  }

  /// The microphone of that stretch is on.
  public mutating func started(_ run: Int) {
    if isCurrent(run) && phase == .starting { phase = .recording }
  }

  /// A result of the recogniser: all it has for this stretch, or for the utterance it is on.
  public mutating func heard(_ text: String, utteranceEnded: Bool, _ run: Int) {
    guard isCurrent(run), !text.isEmpty else { return }
    // Some versions of the recogniser start over after a silence instead of carrying the earlier words along.
    if ended && !Self.continues(text, latest) { done = Self.join(done, latest) }
    (latest, ended) = (text, utteranceEnded)
  }

  /// The user paused. A stretch that was not recording yet ends right away, any other waits for its last words.
  public mutating func pause() {
    switch phase {
    case .starting: settle(.paused)
    case .recording: phase = .stopping
    case .idle, .stopping, .paused, .failed: break
    }
  }

  /// That stretch has no more to say.
  public mutating func finished(_ run: Int) {
    if isCurrent(run) { settle(.paused) }
  }

  /// That stretch could not go on.
  public mutating func failed(_ reason: String, _ run: Int) {
    if isCurrent(run) { settle(.failed(reason)) }
  }

  /// Stops at once with the words there are, for when the microphone has to be given up now.
  public mutating func interrupt() {
    if capturing { settle(.paused) }
  }

  /// Takes a correction of the user, which only counts while the words are not changing by themselves.
  public mutating func edit(_ text: String) {
    if !capturing { (kept, done, latest, ended) = (text, "", "", false) }
  }

  public mutating func cancel() {
    run += 1
    phase = .idle
    (kept, done, latest, ended) = ("", "", "", false)
  }

  private mutating func settle(_ next: Phase) {
    (kept, done, latest, ended) = (transcript, "", "", false)
    // The number moves on, so that nothing more of this stretch is taken.
    run += 1
    phase = next
  }

  /// Whether a result still holds the utterance before it: it begins with the same word and has not shrunk to a new start.
  private static func continues(_ text: String, _ earlier: String) -> Bool {
    let word = { (value: String) in value.split(whereSeparator: \.isWhitespace).first?.lowercased().filter(\.isLetter) }
    return text.count * 2 >= earlier.count && word(text) == word(earlier)
  }

  private static func join(_ first: String, _ second: String) -> String {
    if first.isEmpty { return second }
    if second.isEmpty { return first }
    return first.last?.isWhitespace == true ? first + second : first + " " + second
  }
}

/// Where dictated words go: what was written and selected when the dictation began.
public struct DictationTarget: Equatable, Sendable {
  private let original: String
  /// The selection in UTF-16 offsets; nil when the field does not tell, which means the end.
  private let selection: Range<Int>?

  public init(text: String, selection: Range<Int>?) {
    original = text
    self.selection = selection
  }

  /// The draft with the words in it. The selection is only replaced while the draft is as it was: one that changed meanwhile
  /// loses nothing, and takes the words at the same place if what stands before it is unchanged, or else at its end.
  public func inserting(_ transcript: String, into current: String) -> String {
    let words = transcript.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !words.isEmpty else { return current }
    var range = current.endIndex..<current.endIndex
    if let selection {
      let lower = Self.index(selection.lowerBound, in: original)
      if current == original {
        range = lower..<Self.index(selection.upperBound, in: original)
      } else {
        let before = original[..<lower]
        if !before.isEmpty && current.hasPrefix(before) {
          let place = Self.index(before.utf16.count, in: current)
          range = place..<place
        }
      }
    }
    let head = current[..<range.lowerBound]
    let tail = current[range.upperBound...]
    // Words are set apart from their neighbours, but not from punctuation that follows.
    let lead = head.last.map { !$0.isWhitespace } ?? false ? " " : ""
    let trail = tail.first.map { !$0.isWhitespace && !$0.isPunctuation } ?? false ? " " : ""
    return "\(head)\(lead)\(words)\(trail)\(tail)"
  }

  /// The character boundary at or before a UTF-16 offset, so that no character is cut apart.
  private static func index(_ offset: Int, in text: String) -> String.Index {
    var index = text.startIndex
    while index < text.endIndex {
      let next = text.index(after: index)
      if text.utf16.distance(from: text.startIndex, to: next) > offset { break }
      index = next
    }
    return index
  }
}
