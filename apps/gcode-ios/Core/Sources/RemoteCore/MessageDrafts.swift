import CryptoKit
import Foundation
import Observation

/// The messages written and not sent, a file for each conversation of each paired computer, so that they survive the app being
/// ended and never show up in another computer's conversation.
public struct MessageDraftStore: Sendable {
  private let root: URL

  public init(root: URL) {
    self.root = root
  }

  public func text(of thread: String, pin: String) -> String {
    (try? String(contentsOf: url(thread, pin), encoding: .utf8)) ?? ""
  }

  /// Keeps what is written; an empty one leaves no file.
  public func save(_ text: String, of thread: String, pin: String) {
    let file = url(thread, pin)
    guard !text.isEmpty else {
      try? FileManager.default.removeItem(at: file)
      return
    }
    try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    try? Data(text.utf8).write(to: file, options: .atomic)
  }

  /// Drops the messages of one computer.
  public func removeAll(pin: String) {
    try? FileManager.default.removeItem(at: root.appending(path: Self.name(pin), directoryHint: .isDirectory))
  }

  private func url(_ thread: String, _ pin: String) -> URL {
    root.appending(path: Self.name(pin), directoryHint: .isDirectory).appending(path: Self.name(thread))
  }

  /// A file name that stands for any text without repeating it.
  private static func name(_ text: String) -> String {
    SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
  }
}

/// The message being written for one conversation. There is one for each, so that a send that ends after its screen was left
/// still sees what was typed since.
@MainActor @Observable
public final class ComposerDraft {
  public var text: String
  private let thread: String
  private let pin: String
  private let store: MessageDraftStore
  /// Set when the pairing was given up, after which a screen that is still closing writes nothing back.
  fileprivate var closed = false

  init(thread: String, pin: String, store: MessageDraftStore) {
    (self.thread, self.pin, self.store) = (thread, pin, store)
    text = store.text(of: thread, pin: pin)
  }

  /// Writes what is there to the phone's storage.
  public func keep() {
    guard !closed else { return }
    store.save(text, of: thread, pin: pin)
  }

  /// Takes out what the computer has accepted and leaves what was typed meanwhile. A text that was rewritten stays whole.
  public func sent(_ message: String) {
    if text.hasPrefix(message) {
      text = String(text.dropFirst(message.count).drop { $0.isWhitespace })
    }
    keep()
  }
}

/// The drafts that are open, by computer and conversation.
@MainActor
public final class ComposerDrafts {
  private let store: MessageDraftStore
  private var open: [[String]: ComposerDraft] = [:]

  public init(root: URL) {
    store = MessageDraftStore(root: root)
  }

  public func draft(of thread: String, pin: String) -> ComposerDraft {
    if let draft = open[[pin, thread]] { return draft }
    let draft = ComposerDraft(thread: thread, pin: pin, store: store)
    open[[pin, thread]] = draft
    return draft
  }

  /// Removes the messages of one computer that is forgotten; those of the others stay.
  public func remove(pin: String) {
    for (key, draft) in open where key.first == pin {
      draft.closed = true
      open[key] = nil
    }
    store.removeAll(pin: pin)
  }

  /// Forgets what is held in memory, when the pairing is given up and its files are removed.
  public func close() {
    for draft in open.values { draft.closed = true }
    open = [:]
  }
}
