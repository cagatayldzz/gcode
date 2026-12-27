import Foundation
import Testing

@testable import RemoteCore

private let ref = NoteRef(project: "/one", id: "n1")

private func note(_ text: String, revision: String) -> Note {
  Note(id: "n1", title: "Plan", text: text, pinned: false, revision: revision)
}

@Test func aDraftIsSavedOverTheRevisionItWasBegunFrom() throws {
  let draft = NoteDraft.writing(over: note("old", revision: "r1"), nil, text: "mine")
  #expect(draft == NoteDraft(title: "Plan", text: "mine", base: "r1"))
  // More typing keeps the revision, also when the computer has moved on.
  let more = NoteDraft.writing(over: note("theirs", revision: "r2"), draft, title: "New")
  #expect(more.base == "r1")
  #expect(more.conflicts(with: note("theirs", revision: "r2")))
  #expect(more.conflicts(with: nil))
  #expect(!draft.conflicts(with: note("old", revision: "r1")))
  #expect(draft.saving(ref).capability == .editnote)
  #expect(NoteDraft().saving(ref).capability == .createnote)
}

@Test func whatIsWrittenWhileSavingIsKept() {
  let sent = NoteDraft(title: "Plan", text: "a", base: "r1")
  #expect(sent.remaining(after: sent, saved: note("a", revision: "r2")) == nil)
  let more = NoteDraft(title: "Plan", text: "ab", base: "r1")
  #expect(more.remaining(after: sent, saved: note("a", revision: "r2"))?.base == "r2")
}

@Test func draftsOfTwoProjectsWithTheSameNoteStayApart() throws {
  var navigation = Navigation()
  navigation.setNoteDraft(NoteDraft(text: "one"), of: ref)
  let other = NoteRef(project: "/two", id: "n1")
  #expect(navigation.noteDraft(of: other) == nil)
  let kept = try JSONDecoder().decode(Navigation.self, from: JSONEncoder().encode(navigation))
  #expect(kept.noteDraft(of: ref)?.text == "one")
}
