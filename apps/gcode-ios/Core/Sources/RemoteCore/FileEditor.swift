import Foundation
import Observation

/// One open file: what is shown, what the user changed and how that relates to the computer. Changes are kept as a draft on
/// the phone from the moment they are made. Nothing is saved on its own, and a save never replaces what the user has not seen.
@MainActor @Observable
public final class FileEditor {
  /// What the computer has where the draft expected something else. No `disk` means the file was deleted.
  public struct Conflict: Equatable, Sendable {
    public let disk: DiskText?
    public let desktop: DesktopText?
  }

  public let file: FileRef
  /// The last answer of the computer; nil while there is none, also offline with a draft.
  public private(set) var buffer: FileBuffer?
  /// The text of an editable file, as the user has it.
  public private(set) var text = ""
  /// Raised when the text is replaced by something other than typing, so that the editor on screen takes it over.
  public private(set) var replaced = 0
  public private(set) var conflict: Conflict?
  /// Why the computer could not be asked or did not save.
  public private(set) var problem: String?
  public private(set) var saving = false
  public private(set) var draft: Draft?
  /// The page of a large file that is shown.
  public private(set) var page = 0

  /// The text the computer had when last seen, which unchanged text equals.
  private var baseText = ""
  private var revision: String?
  private let session: Session
  private let drafts: DraftStore
  private var pending: Task<Void, Never>?

  public init(file: FileRef, session: Session, drafts: DraftStore) {
    self.file = file
    self.session = session
    self.drafts = drafts
    // What was written and not saved is there before the computer answers, and also when it does not.
    if let kept = drafts.draft(of: file) {
      draft = kept
      (text, baseText) = (kept.text, kept.baseText)
    }
  }

  /// Whether there are changes the computer does not have.
  public var isDirty: Bool { draft != nil }

  /// Whether the file can be typed into.
  public var isEditable: Bool { draft != nil || buffer?.editable == true }

  public var canSave: Bool {
    guard let draft, conflict == nil, !saving else { return false }
    return !draft.marked || !hasMergeMarkers(text)
  }

  public var indent: Indent { draft?.indent ?? buffer?.indent ?? Indent() }

  /// The computer's unsaved text while nothing here differs from the disk, which the user may take over.
  public var desktopOffer: DesktopText? {
    conflict == nil && draft == nil ? buffer?.unsaved : nil
  }

  /// Asks the computer for the file as it is now.
  public func load() async {
    do {
      let asked = page
      let answer = try await session.read(.buffer(file.place, path: file.path, page: asked), as: FileBuffer.self, known: revision)
      problem = nil
      guard asked == page, !saving, let answer else { return }
      revision = answer.revision
      take(answer.value)
    } catch {
      if !Task.isCancelled { problem = error.localizedDescription }
    }
  }

  /// Shows another page of a large file.
  public func turn(to page: Int) async {
    guard draft == nil else { return }
    self.page = max(0, page)
    revision = nil
    await load()
  }

  /// Takes over what the computer has, as far as that replaces nothing of the user's.
  private func take(_ fresh: FileBuffer) {
    buffer = fresh
    guard fresh.kind == .text, let remote = fresh.text else {
      // A file that stopped being text keeps the draft, which can still be read and copied.
      conflict = draft == nil ? nil : Conflict(disk: nil, desktop: nil)
      return
    }
    guard var kept = draft else {
      conflict = nil
      show(remote, base: remote)
      return
    }
    if fresh.editable != true {
      conflict = Conflict(disk: nil, desktop: fresh.unsaved)
    } else if remote == kept.text && fresh.unsaved == nil {
      // The computer has these changes already.
      discard(keeping: remote)
    } else if fresh.revision == kept.base && (fresh.unsaved == nil || fresh.unsaved?.revision == kept.seen) {
      conflict = nil
      kept.indent = fresh.indent ?? kept.indent
      draft = kept
    } else if let revision = fresh.revision, let encoding = fresh.encoding, let eol = fresh.eol {
      conflict = Conflict(disk: DiskText(text: remote, revision: revision, encoding: encoding, eol: eol), desktop: fresh.unsaved)
    }
  }

  /// Takes what the user typed.
  public func edit(_ new: String) {
    guard isEditable, new != text else { return }
    text = new
    // Text that is the computer's again needs no draft, unless there is something to decide or a choice to remember.
    if new == baseText && conflict == nil && draft?.seen == nil && draft?.base == buffer?.revision {
      discard(keeping: new)
      return
    }
    if draft == nil {
      draft = Draft(
        file: file, text: new, baseText: baseText, base: buffer?.revision, encoding: buffer?.encoding ?? "utf-8",
        eol: buffer?.eol ?? .lf, indent: indent)
    }
    draft?.text = new
    keepSoon()
  }

  /// Writes the draft after a short pause, so that typing does not wait for the disk.
  private func keepSoon() {
    pending?.cancel()
    pending = Task {
      try? await Task.sleep(for: .milliseconds(400))
      if !Task.isCancelled { keep() }
    }
  }

  /// Writes the draft now, as before the app is left.
  public func keep() {
    pending?.cancel()
    pending = nil
    guard let draft else { return }
    do {
      try drafts.save(draft)
    } catch {
      problem = String(localized: "Your changes could not be kept on this phone: \(error.localizedDescription)")
    }
  }

  /// Gives up the changes and shows what the computer had.
  public func revert() {
    let disk = conflict.map { $0.disk?.text } ?? buffer?.text
    discard(keeping: disk ?? baseText)
    if conflict != nil && disk == nil { buffer = nil }
    conflict = nil
    revision = nil
  }

  /// Sends the changes to the computer.
  public func save() async {
    keep()
    guard canSave, let sent = draft else { return }
    saving = true
    defer { saving = false }
    let edit = SaveEdit(base: sent.base, unsaved: sent.seen, encoding: sent.encoding, eol: sent.eol, text: sent.text)
    do {
      let answer = try await session.read(.save(file.place, path: file.path, edit: edit), as: SaveAnswer.self)
      problem = nil
      // The next look reads the file again, whatever the answer.
      revision = nil
      guard let answer = answer?.value else { return }
      if !answer.saved {
        conflict = Conflict(disk: answer.current, desktop: answer.unsaved)
        return
      }
      baseText = sent.text
      // What was typed while the save was under way is still a draft, now on top of what was saved.
      if text == sent.text {
        discard(keeping: text)
      } else {
        draft?.base = answer.revision
        draft?.baseText = sent.text
        keep()
      }
    } catch {
      if !Task.isCancelled { problem = String(localized: "\(error.localizedDescription) Your changes are kept on this phone.") }
    }
  }

  /// Keeps the phone's text; the next save replaces what the conflict showed, and nothing newer.
  public func keepMine() {
    guard let conflict else { return }
    rebase(on: conflict, text: text, marked: draft?.marked ?? false)
  }

  /// Takes the computer's unsaved text.
  public func useDesktop() {
    guard let desktop = conflict?.desktop ?? desktopOffer else { return }
    let theirs = conflict ?? buffer.flatMap(Conflict.init)
    guard let theirs else { return }
    rebase(on: theirs, text: desktop.text, marked: false)
  }

  /// Puts both sides' changes together, preferring the computer's unsaved text over its disk.
  public func mergeBoth() {
    guard let conflict, let theirs = conflict.desktop?.text ?? conflict.disk?.text else { return }
    let merged = merge(base: baseText, mine: text, theirs: theirs)
    rebase(on: conflict, text: merged.text, marked: merged.conflicts > 0)
  }

  /// Puts an earlier version into the file, as an edit like any other.
  public func restore(_ version: String) {
    guard isEditable else { return }
    edit(version)
    replaced += 1
  }

  /// The computer's earlier versions of this file.
  public func versions() async throws -> [FileVersions.Version] {
    let answer = try await session.read(.history(file.place, path: file.path), as: FileVersions.self)
    return answer?.value.versions ?? []
  }

  /// The text of one of them.
  public func version(_ saved: Int) async throws -> String {
    let answer = try await session.read(.version(file.place, path: file.path, saved: saved), as: VersionText.self)
    return answer?.value.text ?? ""
  }

  /// Makes `text` the draft on top of the state a conflict showed.
  private func rebase(on theirs: Conflict, text new: String, marked: Bool) {
    guard var kept = draft ?? buffer.map({ Draft(file: file, text: new, baseText: baseText, base: $0.revision) }) else { return }
    kept.text = new
    kept.baseText = theirs.disk?.text ?? ""
    kept.base = theirs.disk?.revision
    kept.seen = theirs.desktop?.revision
    kept.encoding = theirs.disk?.encoding ?? kept.encoding
    kept.eol = theirs.disk?.eol ?? kept.eol
    kept.marked = marked
    draft = kept
    (text, baseText) = (new, kept.baseText)
    replaced += 1
    conflict = nil
    revision = nil
    keep()
  }

  /// Shows a text that has no changes of its own.
  private func show(_ new: String, base: String) {
    baseText = base
    guard text != new else { return }
    text = new
    replaced += 1
  }

  /// Drops the draft.
  private func discard(keeping new: String) {
    pending?.cancel()
    pending = nil
    draft = nil
    conflict = nil
    drafts.remove(file)
    show(new, base: new)
  }
}

extension FileEditor.Conflict {
  /// The state of a buffer that can be edited, as a base to build on.
  init?(_ buffer: FileBuffer) {
    guard let text = buffer.text, let revision = buffer.revision, let encoding = buffer.encoding, let eol = buffer.eol else { return nil }
    self.init(disk: DiskText(text: text, revision: revision, encoding: encoding, eol: eol), desktop: buffer.unsaved)
  }
}
