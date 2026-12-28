import Foundation
import Testing

@testable import RemoteCore

/// A computer with one text file, which the test changes and takes away.
private actor FileHost: RemoteCalling {
  var text = "one\ntwo\nthree\n"
  var unsaved: String?
  var away = false
  private(set) var saves = 0

  func set(text: String? = nil, unsaved: String?? = nil, away: Bool? = nil) {
    if let text { self.text = text }
    if let unsaved { self.unsaved = unsaved }
    if let away { self.away = away }
  }

  func close() {}

  private func revision(_ text: String) -> String { "r\(text)" }

  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    guard !away else { throw RemoteError.unreachable }
    var desktop: [String: Any]?
    if let unsaved, unsaved != text { desktop = ["revision": revision(unsaved), "text": unsaved] }
    var object: [String: Any] = [:]
    switch request {
    case .buffer:
      object = [
        "kind": "text", "text": text, "revision": revision(text), "encoding": "utf-8", "eol": "lf", "editable": true, "size": text.utf8.count,
      ]
      object["unsaved"] = desktop
    case .save(_, _, let edit):
      let unseen = desktop.map { $0["revision"] as? String != edit.unsaved } ?? false
      if text == edit.text || (edit.base == revision(text) && !unseen) {
        text = edit.text
        saves += 1
        object = ["saved": true, "revision": revision(text)]
      } else {
        object = ["saved": false, "current": ["text": text, "revision": revision(text), "encoding": "utf-8", "eol": "lf"]]
        object["unsaved"] = desktop
      }
    default: throw RemoteError.unsupported
    }
    let line = try JSONSerialization.data(withJSONObject: ["revision": "\(text)\(unsaved ?? "")", "ok": object])
    return try decodeAnswer(line, as: type)
  }
}

private let file = FileRef(place: .project("/p"), path: "a.txt")

/// A folder of drafts that no other test uses.
private func store() -> DraftStore {
  DraftStore(root: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString), pin: "pin")
}

/// A file open on a phone that is paired with `host`.
@MainActor private func open(_ host: FileHost, _ drafts: DraftStore) -> FileEditor {
  let session = Session(pairing: Pairing(hosts: ["h"], port: 1, token: "secret", pin: "pin"), client: host)
  return FileEditor(file: file, session: session, drafts: drafts)
}

@MainActor @Test func editsOnBothSidesWhileAwayAreMergedAndStaySaved() async {
  let host = FileHost()
  let drafts = store()
  let editor = open(host, drafts)
  await editor.load()
  await host.set(away: true)

  editor.edit("ONE\ntwo\nthree\n")
  await editor.save()
  #expect(editor.problem != nil && editor.isDirty)

  // The app is closed and opened again while the computer is still away.
  let again = open(host, drafts)
  await again.load()
  #expect(again.text == "ONE\ntwo\nthree\n" && again.isDirty)

  await host.set(text: "one\ntwo\nTHREE\n", away: false)
  await again.save()
  #expect(again.conflict?.disk?.text == "one\ntwo\nTHREE\n")
  #expect(await host.text == "one\ntwo\nTHREE\n")
  #expect(!again.canSave)

  again.mergeBoth()
  #expect(again.text == "ONE\ntwo\nTHREE\n")
  await again.save()
  #expect(!again.isDirty && again.conflict == nil)
  #expect(await host.text == "ONE\ntwo\nTHREE\n")

  let relaunched = open(host, drafts)
  await relaunched.load()
  #expect(relaunched.text == "ONE\ntwo\nTHREE\n" && !relaunched.isDirty)
}

@MainActor @Test func theDesktopsUnsavedTextIsNeverPassedOver() async {
  let host = FileHost()
  let editor = open(host, store())
  await editor.load()
  editor.edit("mine\n")
  await host.set(unsaved: .some("theirs\n"))
  await editor.save()
  #expect(editor.conflict?.desktop?.text == "theirs\n")
  #expect(await host.saves == 0)

  editor.keepMine()
  // A newer unsaved text than the one that was decided about asks again.
  await host.set(unsaved: .some("newer\n"))
  await editor.save()
  #expect(editor.conflict?.desktop?.text == "newer\n")
  editor.useDesktop()
  await editor.save()
  #expect(await host.text == "newer\n")
}

@MainActor @Test func takesTheComputersChangesWhileNothingIsEdited() async {
  let host = FileHost()
  let drafts = store()
  let editor = open(host, drafts)
  await editor.load()
  await host.set(text: "changed\n")
  await editor.load()
  #expect(editor.text == "changed\n" && !editor.isDirty)

  editor.edit("changed\nmore\n")
  editor.edit("changed\n")
  editor.keep()
  #expect(!editor.isDirty && drafts.all().isEmpty)

  editor.edit("local\n")
  editor.keep()
  #expect(drafts.all().map(\.file) == [file])
  editor.revert()
  #expect(editor.text == "changed\n" && drafts.all().isEmpty)
}

@Test func mergesSeparatePlacesAndMarksSharedOnes() {
  let base = "a\nb\nc\nd\ne\n"
  #expect(merge(base: base, mine: "A\nb\nc\nd\ne\n", theirs: "a\nb\nc\nd\nE\n") == Merged(text: "A\nb\nc\nd\nE\n", conflicts: 0))
  #expect(merge(base: base, mine: "a\nb\nc\nd\ne\nf\n", theirs: base).text == "a\nb\nc\nd\ne\nf\n")
  let both = merge(base: base, mine: "a\nX\nc\nd\ne\n", theirs: "a\nY\nc\nd\ne\n")
  #expect(both.conflicts == 1)
  #expect(both.text == "a\n<<<<<<< phone\nX\n=======\nY\n>>>>>>> computer\nc\nd\ne\n")
  #expect(hasMergeMarkers(both.text) && !hasMergeMarkers(base))
  // The same change on both sides is one change.
  #expect(merge(base: base, mine: "a\nX\nc\nd\ne\n", theirs: "a\nX\nc\nd\ne\n").conflicts == 0)
}

@Test func worksOnSourceText() {
  #expect(folds(of: "fn a() {\n  if b {\n    c\n  }\n\n}\nd\n") == [Fold(first: 0, last: 3), Fold(first: 1, last: 2)])
  #expect(indentation(after: "  if x {", unit: "  ") == "    ")
  #expect(shifted("a\n\n  b\n", unit: "  ", outward: false) == "  a\n\n    b\n")
  #expect(shifted("  a\n\tb\nc\n", unit: "  ", outward: true) == "a\nb\nc\n")
  let kinds = highlights(of: "let a = \"x\" // 1", file: "a.swift").map(\.kind)
  #expect(kinds == [.keyword, .string, .comment])
}

@Test func readsTablesTreesAndBytes() {
  #expect(table(of: "a,\"b,\"\"c\"\"\"\r\n1,2\n", delimiter: ",") == [["a", "b,\"c\""], ["1", "2"]])
  #expect(JSONNode.tree(of: #"{"b":[1],"a":"x"}"#)?.children?.map(\.label) == ["a", "b"])
  #expect(JSONNode.tree(of: "{") == nil)
  #expect(hexRows(of: Data([0x41, 0]), offset: 16) == ["00000010  41 00" + String(repeating: " ", count: 42) + "  A."])
}
