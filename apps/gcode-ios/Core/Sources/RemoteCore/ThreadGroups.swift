import Foundation

/// A stretch of the list of conversations, in the order the list shows them. It mirrors the thread list of the computer.
public enum ThreadGroup: Int, CaseIterable, Sendable {
  case pinned, recent, working, today, yesterday, lastWeek, older
}

extension ThreadSummary {
  /// When the conversation began; a computer that does not tell it leaves the last change to order by.
  public var began: UInt64 { started ?? updated }

  /// Whether the assistant is at a turn, which a question for permission only holds up.
  var running: Bool { status == .working || status == .approval }

  /// The group this conversation is listed in. What runs stands apart from what stopped, unfinished work stays together
  /// however old it is, and only finished work is parted by the day it began.
  public func group(now: Date, calendar: Calendar) -> ThreadGroup {
    if pinned { return .pinned }
    if running { return .working }
    if status != .done { return .recent }
    let began = Date(timeIntervalSince1970: TimeInterval(self.began))
    if calendar.isDate(began, inSameDayAs: now) { return .today }
    if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(began, inSameDayAs: yesterday) {
      return .yesterday
    }
    return now.timeIntervalSince(began) < 7 * 24 * 60 * 60 ? .lastWeek : .older
  }
}

/// The groups that hold something, each with the latest begun on top. The order is by the start and not by the last change,
/// so that rows do not trade places while their assistants work. Finished pinned ones stand below the other pinned ones.
public func threadGroups(
  _ threads: [ThreadSummary], now: Date = .now, calendar: Calendar = .current
) -> [(group: ThreadGroup, threads: [ThreadSummary])] {
  let grouped = Dictionary(grouping: threads) { $0.group(now: now, calendar: calendar) }
  return ThreadGroup.allCases.compactMap { group in
    guard let members = grouped[group] else { return nil }
    let sorted = members.sorted { first, second in
      let done = (first.pinned && first.status == .done, second.pinned && second.status == .done)
      if done.0 != done.1 { return done.1 }
      return first.began == second.began ? first.id < second.id : first.began > second.began
    }
    return (group, sorted)
  }
}
