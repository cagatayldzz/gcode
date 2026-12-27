import Foundation
import Observation
import Testing

import RemoteCore

private let environment = ProcessInfo.processInfo.environment

/// The bytes the load computer's relay has passed on, in both directions together. The file trails the relay a little, so it is
/// read after a pause, or the bytes of the step before would be counted with the next one.
private func traffic() async throws -> Int {
  try await Task.sleep(for: .milliseconds(100))
  let text = try String(contentsOfFile: environment["LOAD_STATS"] ?? "", encoding: .utf8)
  return text.split(whereSeparator: \.isWhitespace).compactMap { Int($0) }.reduce(0, +)
}

/// The memory the system charges this process with, which is what it ends an app for.
private func footprint() -> Double {
  var info = task_vm_info_data_t()
  var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
  let result = withUnsafeMutablePointer(to: &info) {
    $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
      task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
    }
  }
  return result == KERN_SUCCESS ? Double(info.phys_footprint) / 1_048_576 : .nan
}

/// The processor time this process has used, in seconds.
private func processorTime() -> Double {
  var usage = rusage()
  getrusage(RUSAGE_SELF, &usage)
  let seconds = { (time: timeval) in Double(time.tv_sec) + Double(time.tv_usec) / 1_000_000 }
  return seconds(usage.ru_utime) + seconds(usage.ru_stime)
}

/// The median and the 95th percentile.
private func spread(_ values: [Double]) -> String {
  let sorted = values.sorted()
  guard !sorted.isEmpty else { return "none" }
  return String(format: "median %.1f ms, p95 %.1f ms (%d samples)", sorted[sorted.count / 2], sorted[sorted.count * 95 / 100], sorted.count)
}

private func milliseconds(_ duration: Duration) -> Double {
  Double(duration.components.seconds) * 1_000 + Double(duration.components.attoseconds) / 1e15
}

/// Takes the delay of every word as it reaches the feed, from the time the word names.
@MainActor private final class Delays {
  private(set) var values: [Double] = []
  private var newest = 0

  func observe(_ feed: ThreadFeed) {
    withObservationTracking {
      let words = (feed.detail?.writing ?? "").split(separator: " ").compactMap { Int($0.dropFirst()) }
      // The first state holds words written before the phone looked, which have no delay to tell.
      if newest != 0 {
        let now = Date().timeIntervalSince1970 * 1_000
        values += words.filter { $0 > newest }.map { now - Double($0) }
      }
      newest = max(newest, words.last ?? 0)
    } onChange: {
      Task { @MainActor in self.observe(feed) }
    }
  }
}

/// Follows one conversation for a while, leaves it as the app does when it goes to the back and checks that nothing goes on.
@MainActor private func follow(_ thread: String, session: Session, seconds: Int) async throws {
  let feed = ThreadFeed()
  let delays = Delays()
  let before = (bytes: try await traffic(), processor: processorTime())
  let started = ContinuousClock.now
  let task = Task { await session.follow(thread, into: feed) }
  while feed.detail == nil && started.duration(to: .now) < .seconds(10) { try await Task.sleep(for: .milliseconds(1)) }
  let first = milliseconds(started.duration(to: .now))
  try #require(feed.detail != nil)
  if thread == "stream" { delays.observe(feed) }
  try await Task.sleep(for: .seconds(seconds))
  let bytes = (try await traffic()) - before.bytes
  let processor = (processorTime() - before.processor) / Double(seconds) * 100
  print(String(format: "%@: first content %.0f ms, %d bytes in %d s, CPU %.1f%%, memory %.1f MB", thread, first, bytes, seconds, processor, footprint()))
  if thread == "stream" { print("stream: delay of a word, \(spread(delays.values))") }

  let left = ContinuousClock.now
  task.cancel()
  await task.value
  print(String(format: "%@: stopped %.1f ms after leaving", thread, milliseconds(left.duration(to: .now))))
  // The closing of the connection may still be on its way; after that, longer than a ping's pause has to stay silent.
  try await Task.sleep(for: .seconds(1))
  let quiet = try await traffic()
  try await Task.sleep(for: .seconds(17))
  let after = try await traffic()
  #expect(after == quiet, "Something is still sent after leaving \(thread).")
}

/// Follows a reply while the network is cut every ten seconds. The words written meanwhile arrive late, by as long as it takes to
/// be back.
@MainActor @Test(.enabled(if: environment["LOAD_CUT"] != nil)) func reconnectBaseline() async throws {
  let pairing = try #require(Pairing(link: environment["LOAD_LINK"] ?? ""))
  let session = Session(pairing: pairing, client: Client(pairing: pairing))
  let feed = ThreadFeed()
  let delays = Delays()
  let before = try await traffic()
  let task = Task { await session.follow("stream", into: feed) }
  while feed.detail == nil { try await Task.sleep(for: .milliseconds(1)) }
  delays.observe(feed)
  try await Task.sleep(for: .seconds(35))
  task.cancel()
  await task.value
  session.close()
  let bytes = (try await traffic()) - before
  print(String(format: "reconnect: longest delay of a word %.0f ms, %d bytes in 35 s", delays.values.max() ?? .nan, bytes))
  print("reconnect: delay of a word, \(spread(delays.values))")
}

/// The baseline of `docs/mobile-performance.md`, which `scripts/dev/measure-mobile.sh` runs against the load computer.
@MainActor @Test(.enabled(if: environment["LOAD_LINK"] != nil && environment["LOAD_CUT"] == nil)) func loadBaseline() async throws {
  let pairing = try #require(Pairing(link: environment["LOAD_LINK"] ?? ""))
  print(String(format: "start: memory %.1f MB", footprint()))

  // What a launch waits for: a new connection, the greeting and the list.
  var launches: [Double] = []
  for _ in 0..<30 {
    let session = Session(pairing: pairing, client: Client(pairing: pairing))
    let started = ContinuousClock.now
    await session.refresh()
    launches.append(milliseconds(started.duration(to: .now)))
    try #require(session.overview != nil)
    session.close()
  }
  print("launch: connect and list, \(spread(launches))")

  let client = Client(pairing: pairing)
  let session = Session(pairing: pairing, client: client)
  await session.refresh()
  var before = try await traffic()
  for _ in 0..<10 {
    try await Task.sleep(for: .seconds(3))
    await session.refresh()
  }
  print("idle list: \(((try await traffic()) - before) / 10) bytes for each look, one every 3 s")

  var looks: [Double] = []
  before = try await traffic()
  for _ in 0..<30 {
    let started = ContinuousClock.now
    let answer = await session.look(at: "long", known: nil)
    looks.append(milliseconds(started.duration(to: .now)))
    try #require(answer != nil)
  }
  print("long transcript: \(((try await traffic()) - before) / 30) bytes, \(spread(looks))")

  for thread in ["long", "stream", "output"] {
    try await follow(thread, session: session, seconds: 30)
  }
  session.close()
  try await Task.sleep(for: .seconds(2))
  print(String(format: "end: memory %.1f MB", footprint()))
}
