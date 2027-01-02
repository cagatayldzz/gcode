import Foundation
import Testing

@testable import RemoteCore

private func link(_ text: String) -> DeepLink? {
  URL(string: text).flatMap(DeepLink.init)
}

private let projects = [Project(path: "/one", name: "One"), Project(path: "/two", name: "Two")]

private func summary(project: String) throws -> ThreadSummary {
  let line = """
    {"id":"t","title":"","project":"\(project)","assistant":"a","status":"approval","updated":1,"waiting":1,"unseen":false,"pinned":false}
    """
  return try JSONDecoder().decode(ThreadSummary.self, from: Data(line.utf8))
}

@Test func keepsTheSelectionsOfEachProject() {
  var navigation = Navigation()
  navigation.settle(on: projects)
  #expect(navigation.project == "/one")
  navigation.selections.folder = "src"
  navigation.project = "/two"
  #expect(navigation.selections == Selections())
  navigation.selections.folder = "docs"
  navigation.project = "/one"
  #expect(navigation.selections.folder == "src")
  // A project that left the list gives way to one that is there.
  navigation.settle(on: [projects[1]])
  #expect(navigation.selections.folder == "docs")
}

@Test func comesBackFromAnApprovalToTheSamePlace() throws {
  var navigation = Navigation()
  navigation.settle(on: projects)
  navigation.thread = "t"
  navigation.setDraft("Not yet", of: "t")

  navigation.show("src/main.rs", of: try summary(project: "Two"), among: projects)
  #expect(navigation.destination == .code)
  #expect(navigation.project == "/two")
  let file = try #require(navigation.selections.file)
  #expect(file == FileRef(place: .thread("t"), path: "src/main.rs"))
  navigation.setLine(40, of: file)

  navigation.destination = .terminal
  navigation.selections.terminal = TerminalRef(project: "/two", id: "7")
  navigation.destination = .activity

  #expect(navigation.thread == "t")
  #expect(navigation.draft(of: "t") == "Not yet")
  #expect(navigation.line(of: file) == 40)
  #expect(navigation.selections.terminal?.id == "7")
  // What is kept between launches is all of it.
  let kept = try JSONDecoder().decode(Navigation.self, from: JSONEncoder().encode(navigation))
  #expect(kept == navigation)
}

@Test func readsLinksToPlaces() {
  #expect(link("app://open/activity") == .activity)
  #expect(link("app://open/thread?id=t") == .thread("t"))
  #expect(link("app://open/code?project=%2Fone&file=src%2Fa%20b.rs") == .code(project: "/one", file: "src/a b.rs"))
  #expect(link("app://open/git?project=/one") == .git(project: "/one"))
  #expect(link("app://open/terminal?project=/one&id=3") == .terminal(project: "/one", id: "3"))
  // A pairing link is not one of these, and a part that is missing is not guessed.
  #expect(link("app://pair?host=a") == nil)
  #expect(link("app://open/thread") == nil)
  #expect(link("app://open/code") == nil)
  #expect(link("app://open/answer?id=t") == nil)

  var navigation = Navigation()
  navigation.open(.code(project: "/one", file: "a.rs"))
  #expect(navigation.destination == .code)
  #expect(navigation.selections.file == FileRef(place: .project("/one"), path: "a.rs"))
}

@Test func leavesAnAreaTheComputerCannotServe() {
  var navigation = Navigation()
  navigation.destination = .git
  navigation.hide { _ in true }
  #expect(navigation.destination == .git)
  navigation.hide { Capability.version1.contains($0) }
  #expect(navigation.destination == .activity)
}

@Test func numbersTheLinesOfAText() {
  #expect(rows(of: "a\n\nb\n").map(\.number) == [1, 2, 3])
  #expect(rows(of: "abcde\nf", limit: 2).map(\.number) == [1, nil, nil, 2])
  #expect(rows(of: "abcde", limit: 2).map(\.text) == ["ab", "cd", "e"])
  #expect(rows(of: "") == [TextRow(number: 1, text: "")])
}

@Test func pickingAProfileGivesUpWhatWasOpen() {
  var navigation = Navigation()
  (navigation.project, navigation.thread) = ("/work/app", "t1")
  navigation.pick(profile: "work")
  #expect(navigation.profile == "work")
  #expect(navigation.project == nil && navigation.thread == nil)
}
