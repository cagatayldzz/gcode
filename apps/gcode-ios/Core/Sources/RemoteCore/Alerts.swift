import Foundation

/// Something worth telling a user who is not looking at the app. It names no conversation title and no text of a transcript: a
/// title is taken from the first message, and a notification is shown on a locked phone.
public struct Alert: Equatable, Sendable {
  public enum Kind: Equatable, Sendable {
    /// The assistant waits for an answer; the id of its request, when the computer lists them.
    case waiting(request: String?)
    case finished
  }

  public let kind: Kind
  public let thread: String
  /// The name of the project's folder, empty for a conversation without one.
  public let project: String
  /// The certificate pin of the computer, which tells pairings apart and is not a secret.
  public let computer: String
  /// When the conversation last changed, which tells two ends of its work apart.
  public let updated: UInt64

  public init(kind: Kind, thread: String, project: String, computer: String, updated: UInt64 = 0) {
    self.updated = updated
    self.kind = kind
    self.thread = thread
    self.project = project
    self.computer = computer
  }

  /// The same event has the same name, so that the system replaces a second delivery instead of showing it twice.
  public var id: String {
    switch kind {
    case .waiting(let request): Self.id(computer: computer, thread: thread, request: request ?? "")
    case .finished: "\(computer)/\(thread)/finished"
    }
  }

  static func id(computer: String, thread: String, request: String) -> String {
    "\(computer)/\(thread)/waiting/\(request)"
  }

  public var title: String {
    switch kind {
    case .waiting: String(localized: "Waiting for your answer")
    case .finished: String(localized: "Work finished")
    }
  }

  public var body: String {
    project.isEmpty ? String(localized: "Open the app to see the conversation.") : String(localized: "In \(project). Open the app to see the conversation.")
  }

  /// What the notification carries, for opening it.
  public var route: AlertRoute {
    var request: String?
    var waits = false
    if case .waiting(let id) = kind { (request, waits) = (id, true) }
    return AlertRoute(computer: computer, thread: thread, request: request, waits: waits)
  }
}

/// Where a notification leads. It only says what to show: nothing in it can answer a request.
public struct AlertRoute: Equatable, Sendable {
  public let computer: String
  public let thread: String
  public let request: String?
  /// Whether it told of a waiting request.
  public let waits: Bool

  public init(computer: String, thread: String, request: String?, waits: Bool) {
    self.computer = computer
    self.thread = thread
    self.request = request
    self.waits = waits
  }

  public init?(values: [AnyHashable: Any]) {
    guard let computer = values["computer"] as? String, let thread = values["thread"] as? String else { return nil }
    self.init(computer: computer, thread: thread, request: values["request"] as? String, waits: values["waits"] as? Bool ?? false)
  }

  public var values: [String: Any] {
    var values: [String: Any] = ["computer": computer, "thread": thread, "waits": waits]
    values["request"] = request
    return values
  }

  /// Whether what the notification asked about is gone by now, judged by a conversation that was just read.
  public func isAnswered(in detail: ThreadDetail) -> Bool {
    guard waits, detail.summary.id == thread else { return false }
    guard let request else { return detail.requests.isEmpty }
    return !detail.requests.contains { $0.id == request }
  }
}

/// What was already told or seen, so that an event is reported once however often it is looked at.
public struct AlertLedger: Codable, Equatable, Sendable {
  /// What is known of one conversation.
  struct Record: Codable, Equatable, Sendable {
    /// The waiting requests that were reported.
    var requests: Set<String> = []
    /// Whether the end of its work was reported, or there was nothing to report.
    var finished = false
  }

  let computer: String
  private(set) var records: [String: Record] = [:]

  /// The name that stands for the waiting requests of a computer that does not list them.
  private static let unnamed = ""

  public init(computer: String) {
    self.computer = computer
  }

  /// Takes in the list of conversations and returns what is new, with the names of notifications that no longer hold.
  public mutating func take(_ overview: Overview) -> (new: [Alert], gone: [String]) {
    var new: [Alert] = []
    var gone: [String] = []
    var next: [String: Record] = [:]
    for thread in overview.threads {
      let before = records[thread.id] ?? Record()
      let waiting = Set(thread.pending ?? (thread.waiting > 0 ? [Self.unnamed] : []))
      // A turn that ended and was not looked at yet, on the computer or here.
      let finished = thread.unseen && thread.status != .working && waiting.isEmpty
      for request in waiting.subtracting(before.requests).sorted() {
        let id = request == Self.unnamed ? nil : request
        new.append(Alert(kind: .waiting(request: id), thread: thread.id, project: thread.project, computer: computer))
      }
      gone += before.requests.subtracting(waiting).map { Alert.id(computer: computer, thread: thread.id, request: $0) }
      let end = Alert(kind: .finished, thread: thread.id, project: thread.project, computer: computer, updated: thread.updated)
      if finished && !before.finished { new.append(end) }
      if before.finished && !finished { gone.append(end.id) }
      // Only what still holds is kept: a request id that is used again later is a new request.
      next[thread.id] = Record(requests: waiting, finished: finished)
    }
    // A conversation that left the list was removed or set aside.
    for (thread, record) in records where next[thread] == nil {
      gone += record.requests.map { Alert.id(computer: computer, thread: thread, request: $0) }
      if record.finished { gone.append("\(computer)/\(thread)/finished") }
    }
    records = next
    return (new, gone)
  }

  /// Takes back that an alert was told, after showing it failed, so that the next look tries again.
  public mutating func forget(_ alert: Alert) {
    switch alert.kind {
    case .waiting(let request): records[alert.thread]?.requests.remove(request ?? Self.unnamed)
    case .finished: records[alert.thread]?.finished = false
    }
  }
}
