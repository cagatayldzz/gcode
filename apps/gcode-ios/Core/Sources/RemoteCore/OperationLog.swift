import Foundation

/// A change whose outcome is not known.
struct Unsettled: Codable, Equatable, Sendable {
  let operation: String
  /// The computer's record that can tell.
  let ledger: String
  let lane: String
  let capability: String?
  /// Until when the change may be settled. A date rather than an instant, so that it holds after the app was closed.
  let until: Date
}

/// Keeps the changes of unknown outcome for one computer on the phone. iOS ends apps without notice while their drafts stay,
/// so without this the next try of a message would be a second one. What was asked is kept as a digest, never as its text.
struct OperationLog: Sendable {
  /// How long past its time a change is still remembered, so that the user is told to look before it is done again.
  private static let remembered: TimeInterval = 24 * 60 * 60

  let file: URL
  /// The certificate pin of the computer, which what another one was asked does not concern.
  let computer: String

  private struct Kept: Codable {
    let computer: String
    let operations: [String: Unsettled]
  }

  /// What was open when the app last ran; nothing when the file is missing, unreadable or another computer's.
  func load(now: Date = .now) -> [String: Unsettled] {
    guard let data = try? Data(contentsOf: file), let kept = try? JSONDecoder().decode(Kept.self, from: data),
      kept.computer == computer
    else { return [:] }
    return kept.operations.filter { now.timeIntervalSince($0.value.until) < Self.remembered }
  }

  /// Writes what is open now. A failure leaves the record in memory, which still serves while the app runs.
  func save(_ operations: [String: Unsettled]) {
    guard let data = try? JSONEncoder().encode(Kept(computer: computer, operations: operations)) else { return }
    try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    try? data.write(to: file, options: .atomic)
  }
}
