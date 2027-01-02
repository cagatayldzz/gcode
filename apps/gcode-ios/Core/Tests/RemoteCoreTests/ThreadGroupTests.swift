import Foundation
import Testing

@testable import RemoteCore

/// A listed conversation with only what the grouping looks at.
private func thread(_ id: String, _ status: ThreadStatus, started: UInt64, pinned: Bool = false) -> ThreadSummary {
  ThreadSummary(
    id: id, title: id, project: "Sample", assistant: "assistant", status: status, updated: started, waiting: 0, pending: [],
    unseen: false, pinned: pinned, started: started)
}

@Test func groupsThreadsAsTheComputerDoes() {
  var calendar = Calendar(identifier: .gregorian)
  calendar.timeZone = TimeZone(identifier: "UTC")!
  // Noon of one day, so that an hour ago is still today.
  let now: UInt64 = 1_700_049_600
  let day: UInt64 = 24 * 60 * 60
  let groups = threadGroups(
    [
      thread("old", .done, started: now - 30 * day),
      thread("today", .done, started: now - 60),
      thread("asks", .approval, started: now - 20),
      thread("works", .working, started: now - 10),
      thread("review", .changed, started: now - 40 * day),
      thread("open", .open, started: now - 30),
      thread("pinned done", .done, started: now, pinned: true),
      thread("pinned open", .open, started: now - day, pinned: true),
    ], now: Date(timeIntervalSince1970: TimeInterval(now)), calendar: calendar)
  #expect(groups.map(\.group) == [.pinned, .recent, .working, .today, .older])
  #expect(groups.map { $0.threads.map(\.id) } == [["pinned open", "pinned done"], ["open", "review"], ["works", "asks"], ["today"], ["old"]])
}
