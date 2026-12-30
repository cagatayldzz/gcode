import Foundation
import Testing

@testable import RemoteCore

private func thread(_ number: Int, updated: Int, waiting: Int = 0) -> ThreadSummary {
  ThreadSummary(
    id: String(format: "t%04d", number), title: "T", project: "p", assistant: "x", status: waiting > 0 ? .approval : .done,
    updated: UInt64(updated), waiting: waiting, pending: [], unseen: false, pinned: false)
}

/// The overview as the computer makes it of all its conversations.
private func overview(_ all: [ThreadSummary]) -> Overview {
  let sorted = all.sorted { ThreadKey($0) < ThreadKey($1) }
  let first = Array(sorted.prefix(200))
  let older = sorted.count > 200 ? "\(first[199].updated):\(first[199].id)" : nil
  return Overview(projects: [], threads: first + sorted.dropFirst(200).filter { $0.waiting > 0 }, older: older, extensions: nil)
}

/// The page the computer answers a cursor with.
private func page(_ all: [ThreadSummary], before: String) throws -> ThreadPage {
  let after = try #require(ThreadKey(cursor: before))
  let rest = all.filter { ThreadKey($0) > after }.sorted { ThreadKey($0) < ThreadKey($1) }
  let some = Array(rest.prefix(100))
  return ThreadPage(threads: some, older: rest.count > some.count ? "\(some[99].updated):\(some[99].id)" : nil)
}

@Test func theOldestConversationIsReachedOnceWhileNewOnesArrive() throws {
  var all = (0..<201).map { thread($0, updated: 1_000 + $0) }
  var held = OlderThreads()
  var shown = overview(all)
  let before = try #require(held.next(after: shown))
  // New ones arrive between the look and the page.
  all += (201..<204).map { thread($0, updated: 2_000 + $0) }
  held.take(try page(all, before: before), before: before, overview: shown)
  let next = overview(all)
  held.follow(shown, next)
  shown = next

  let ids = held.list(with: shown).map(\.id)
  #expect(ids.count == 204)
  #expect(Set(ids).count == 204)
  #expect(ids.last == "t0000")
  #expect(held.next(after: shown) == nil)
}

@Test func conversationsPushedOutOfTheOverviewStayOnceTheyWereSeen() throws {
  var all = (0..<450).map { thread($0, updated: 1_000 + $0) }
  var held = OlderThreads()
  var shown = overview(all)
  let before = try #require(held.next(after: shown))
  held.take(try page(all, before: before), before: before, overview: shown)

  // New ones push some out, one old one is written in, and one of the overview is set aside.
  all += (450..<460).map { thread($0, updated: 5_000 + $0) }
  all[100] = thread(100, updated: 9_000)
  all.removeAll { $0.id == "t0440" }
  let next = overview(all)
  held.follow(shown, next)
  shown = next
  while let before = held.next(after: shown) {
    held.take(try page(all, before: before), before: before, overview: shown)
  }

  let ids = held.list(with: shown).map(\.id)
  #expect(ids.count == all.count)
  #expect(Set(ids) == Set(all.map(\.id)))
}

@Test func soMuchNewThatSomethingCouldBeMissedStartsOver() throws {
  var all = (0..<300).map { thread($0, updated: 1_000 + $0) }
  var held = OlderThreads()
  let shown = overview(all)
  let before = try #require(held.next(after: shown))
  held.take(try page(all, before: before), before: before, overview: shown)
  all += (300..<600).map { thread($0, updated: 5_000 + $0) }

  held.follow(shown, overview(all))

  #expect(held == OlderThreads())
}

@Test func anOlderConversationThatNoLongerWaitsIsNotShownAsWaiting() throws {
  var all = (1...250).map { thread($0, updated: 1_000 + $0) } + [thread(0, updated: 1, waiting: 1)]
  var held = OlderThreads()
  var shown = overview(all)
  #expect(held.list(with: shown).contains { $0.id == "t0000" })
  let before = try #require(held.next(after: shown))
  held.take(try page(all, before: before), before: before, overview: shown)
  all[250] = thread(0, updated: 1)
  let next = overview(all)
  held.follow(shown, next)
  shown = next

  let line = try #require(held.list(with: shown).first { $0.id == "t0000" })
  #expect(line.waiting == 0 && line.status == .open)
}

private func entry(_ position: Int, _ text: String? = nil) throws -> Item {
  let json = #"{"kind":"reply","position":\#(position),"text":"\#(text ?? "m\(position)")"}"#
  return try JSONDecoder().decode(Item.self, from: Data(json.utf8))
}

/// What a look at a transcript of `count` entries carries.
private func detail(_ count: Int, changed: [Int: String] = [:]) throws -> ThreadDetail {
  let first = max(count - 150, 0)
  return ThreadDetail(
    summary: thread(1, updated: 1), items: try (first..<count).map { try entry($0, changed[$0]) }, earlier: first, writing: "",
    queued: [], requests: [], working: true, branch: nil, changes: [])
}

/// The page the computer answers a request with, for a transcript whose entries are those of `detail(_:)`.
private func answer(_ request: PagingRequest) throws -> EntryPage {
  guard case .entries(_, _, _, let before, let limit) = request else { throw RemoteError.garbled }
  return EntryPage(items: try (max(before - limit, 0)..<before).map { try entry($0) }, reset: nil)
}

/// Every position of what is on screen.
private func shown(_ history: History, _ detail: ThreadDetail) -> [Int] {
  (history.items + detail.items).map(\.position)
}

@Test func theFirstEntryIsReachedOnceWhileNewOnesArrive() throws {
  var history = History()
  var current = try detail(151)
  let request = try #require(history.older(thread: "t", current))
  // More are written before the page arrives.
  let next = try detail(160)
  history.follow(current, next)
  current = next

  history.take(try answer(request), for: request, current)

  #expect(shown(history, current) == Array(0..<160))
  #expect(!history.hasOlder(than: current))
  #expect(!history.hasGap(before: current))
}

@Test func whatLeavesTheLatestEntriesStays() throws {
  var history = History()
  var current = try detail(150)
  for count in [151, 200, 340] {
    let next = try detail(count)
    history.follow(current, next)
    current = next
  }
  #expect(shown(history, current) == Array(0..<340))
}

@Test func aLongHistoryIsBoundedAndTheGapCanBeFilled() throws {
  var history = History()
  let current = try detail(3_000)
  while let request = history.older(thread: "t", current) {
    history.take(try answer(request), for: request, current)
  }
  #expect(history.items.count == History.limit)
  #expect(history.items.first?.position == 0)
  #expect(history.hasGap(before: current))

  while let request = history.newer(thread: "t", current) {
    history.take(try answer(request), for: request, current)
  }
  #expect(history.items.count == History.limit)
  #expect(!history.hasGap(before: current))
  #expect(shown(history, current) == Array(1_650..<3_000))
}

@Test func aRewrittenTranscriptForgetsItsPast() throws {
  var history = History()
  let current = try detail(300)
  let request = try #require(history.older(thread: "t", current))
  history.take(try answer(request), for: request, current)

  let rewritten = try detail(300, changed: [150: "another"])
  history.follow(current, rewritten)
  #expect(history == History())
  // A page asked for before the rewrite arrives late: its entry is not there any more.
  history.take(try answer(request), for: request, rewritten)
  #expect(history == History())

  // The computer notices a rewrite below what the phone was sent.
  history.take(try answer(request), for: request, current)
  history.take(EntryPage(items: nil, reset: true), for: request, current)
  #expect(history == History())
}

/// The marks the computer computes too; `tests/pages.rs` holds the same.
@Test func marksAreThoseTheComputerComputes() throws {
  let lines = [
    #"{"kind":"user","position":0,"text":"Look around","at":9}"#,
    #"{"kind":"tool","position":1,"id":"tool-1","name":"Bash","summary":"ls","output":null,"failed":false}"#,
    #"{"kind":"worked","position":2,"milliseconds":1200}"#,
  ]
  let marks = try lines.map { try JSONDecoder().decode(Item.self, from: Data($0.utf8)).mark }
  #expect(marks == ["236236dcb065ac59e5a9a172", "37cb60977597ce6f5995b8f2", "b6dd9a8af8440e065ef0140d"])
}
