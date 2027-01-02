import Foundation
import Observation

/// What the phone asks to attach files to a message. The bytes go in bounded pieces, each at a named offset, so that a lost
/// connection goes on where it stopped, and the message names the finished uploads and files of the project.
public enum UploadRequest: Sendable {
  /// Starts an upload, or asks how far an earlier try got.
  case begin(upload: String, name: String, size: Int)
  case chunk(upload: String, offset: Int, data: Data)
  case cancel(upload: String)
  /// A message with files: for a conversation, or a new one in a project, which may name what it is started with.
  case submit(Place, text: String, uploads: [String], references: [String], choice: StartChoice?)

  var capability: Capability {
    switch self {
    case .begin: .uploadBegin
    case .chunk: .uploadChunk
    case .cancel: .uploadCancel
    case .submit: .submit
    }
  }

  var fields: [String: Any] {
    switch self {
    case .begin(let upload, let name, let size): return ["upload": upload, "name": name, "size": size]
    case .chunk(let upload, let offset, let data): return ["upload": upload, "offset": offset, "data": data.base64EncodedString()]
    case .cancel(let upload): return ["upload": upload]
    case .submit(let place, let text, let uploads, let references, let choice):
      var fields: [String: Any] = ["text": text, "uploads": uploads, "references": references]
      fields[place.key] = place.value
      fields["choice"] = choice?.fields
      return fields
    }
  }

  /// The pieces of one upload keep their order and are not sent again by themselves: asking with `begin` tells what arrived.
  /// The message is a change like any other message.
  var effect: Effect {
    switch self {
    case .begin(let upload, _, _), .chunk(let upload, _, _), .cancel(let upload): .live(lane: "upload:\(upload)")
    case .submit(let place, _, _, _, _): .write(lane: "\(place.key == "thread" ? "thread" : "start"):\(place.value)", keeps: true)
    }
  }
}

/// How far an upload has arrived.
public struct UploadProgress: Decodable, Sendable {
  public let offset: Int
  /// The largest piece the computer takes, told when an upload begins.
  public let chunk: Int?
}

/// The answer to a submitted message; a new conversation is named.
public struct Submitted: Decodable, Sendable {
  public let thread: String?
}

/// One file of a message that is being written.
public struct Attachment: Identifiable, Equatable, Sendable {
  public enum Source: Equatable, Sendable {
    /// Bytes of this phone, which are uploaded.
    case data(Data)
    /// A file of the conversation's or project's folder on the computer, by its path there.
    case file(String)
  }

  public enum State: Equatable, Sendable {
    case waiting, uploading, ready
    case failed(String)
  }

  /// Also the name of the upload on the computer.
  public let id: String
  public let name: String
  public let source: Source
  /// Bytes that have arrived.
  public var sent: Int
  public var state: State

  public var size: Int {
    if case .data(let data) = source { data.count } else { 0 }
  }

  /// The part of the upload that arrived, from 0 to 1.
  public var progress: Double { size == 0 ? 1 : Double(sent) / Double(size) }
}

/// The limits of the computer, checked before anything is sent.
public enum AttachmentRules {
  public static let size = 20 * 1024 * 1024
  public static let count = 10
  /// The largest piece sent, whatever the computer allows.
  static let piece = 128 * 1024

  /// Whether the bytes are a picture the computer takes as it is. Other pictures have to be converted first.
  public static func isPicture(_ data: Data) -> Bool {
    let start = [UInt8](data.prefix(12))
    return start.starts(with: [0xFF, 0xD8, 0xFF]) || start.starts(with: Array("\u{89}PNG".unicodeScalars.map { UInt8($0.value) }))
      || start.starts(with: Array("GIF87a".utf8)) || start.starts(with: Array("GIF89a".utf8))
      || (start.count == 12 && start.starts(with: Array("RIFF".utf8)) && Array(start[8...]) == Array("WEBP".utf8))
  }

  /// Why the file cannot be attached; nil when it can.
  public static func problem(with data: Data) -> String? {
    if data.isEmpty { return String(localized: "The file is empty.") }
    if data.count > size { return String(localized: "The file is larger than \(size / 1024 / 1024) MB.") }
    if isPicture(data) || data.starts(with: Array("%PDF-".utf8)) { return nil }
    if !data.contains(0), String(data: data, encoding: .utf8) != nil { return nil }
    return String(localized: "Only pictures, PDF and text files can be attached.")
  }
}

/// The files of one message that is being written. It outlives its screen, so that going elsewhere stops no upload. Removing a
/// file also removes what of it reached the computer; the words of the message are not touched.
@MainActor @Observable
public final class AttachmentTray {
  public private(set) var items: [Attachment] = []
  /// Sends one upload after the other, so that the other changes keep their places on the connection.
  private var worker: Task<Void, Never>?

  public init() {}

  public var isEmpty: Bool { items.isEmpty }
  /// Whether every file is on the computer.
  public var ready: Bool { items.allSatisfy { $0.state == .ready } }

  /// Adds bytes of the phone and starts sending them. Returns why they cannot be attached.
  public func add(name: String, data: Data, session: Session) -> String? {
    if items.count >= AttachmentRules.count { return String(localized: "A message can carry at most \(AttachmentRules.count) files.") }
    if let problem = AttachmentRules.problem(with: data) { return problem }
    items.append(Attachment(id: UUID().uuidString, name: name, source: .data(data), sent: 0, state: .waiting))
    upload(through: session)
    return nil
  }

  /// Names a file of the folder on the computer; nothing is sent for it.
  public func add(file path: String) -> String? {
    if items.contains(where: { $0.source == .file(path) }) { return nil }
    if items.count >= AttachmentRules.count { return String(localized: "A message can carry at most \(AttachmentRules.count) files.") }
    let name = path.split(separator: "/").last.map(String.init) ?? path
    items.append(Attachment(id: UUID().uuidString, name: name, source: .file(path), sent: 0, state: .ready))
    return nil
  }

  /// Takes a file out of the message and gives up its upload.
  public func remove(_ id: String, session: Session) {
    guard let at = items.firstIndex(where: { $0.id == id }) else { return }
    let removed = items.remove(at: at)
    if case .data = removed.source {
      // A computer that cannot be reached removes what was left behind by itself.
      Task { _ = try? await session.read(.upload(.cancel(upload: id)), as: Nothing.self) }
    }
  }

  /// Tries a failed upload again, from where it stopped.
  public func retry(_ id: String, session: Session) {
    update(id) { $0.state = .waiting }
    upload(through: session)
  }

  /// Sends the words with the files and returns the answer. What was sent leaves the tray; on a failure everything stays and
  /// the reason is thrown.
  public func submit(to place: Place, text: String, choice: StartChoice? = nil, session: Session) async throws -> Submitted {
    let sent = items
    var uploads: [String] = []
    var references: [String] = []
    for item in sent {
      switch item.source {
      case .data: uploads.append(item.id)
      case .file(let path): references.append(path)
      }
    }
    let request = Request.upload(.submit(place, text: text, uploads: uploads, references: references, choice: choice))
    do {
      guard let answer = try await session.read(request, as: Submitted.self) else { throw RemoteError.garbled }
      items.removeAll { item in sent.contains { $0.id == item.id } }
      return answer.value
    } catch let error as RemoteError {
      // The computer may have dropped an upload meanwhile. Asking about each one again finds out and sends what is missing.
      if case .refused = error {
        for item in sent { if case .data = item.source { update(item.id) { $0.state = .waiting } } }
        upload(through: session)
      }
      throw error
    }
  }

  /// Sends the waiting uploads, unless that is under way.
  private func upload(through session: Session) {
    guard worker == nil else { return }
    worker = Task {
      while let next = items.first(where: { $0.state == .waiting }) {
        await send(next, through: session)
      }
      worker = nil
    }
  }

  /// Sends one upload. It stops when the file was taken out of the tray.
  private func send(_ item: Attachment, through session: Session) async {
    guard case .data(let data) = item.source else { return }
    update(item.id) { $0.state = .uploading }
    do {
      let begin = Request.upload(.begin(upload: item.id, name: item.name, size: data.count))
      guard let started = try await session.read(begin, as: UploadProgress.self)?.value else { throw RemoteError.garbled }
      let piece = max(1, min(started.chunk ?? AttachmentRules.piece, AttachmentRules.piece))
      var offset = min(max(started.offset, 0), data.count)
      update(item.id) { $0.sent = offset }
      while offset < data.count {
        guard items.contains(where: { $0.id == item.id }) else { return }
        let start = data.startIndex + offset
        let bytes = data[start..<min(start + piece, data.endIndex)]
        let request = Request.upload(.chunk(upload: item.id, offset: offset, data: Data(bytes)))
        guard let now = try await session.read(request, as: UploadProgress.self)?.value, now.offset > offset else {
          throw RemoteError.garbled
        }
        offset = min(now.offset, data.count)
        update(item.id) { $0.sent = offset }
      }
      update(item.id) { $0.state = .ready }
    } catch {
      update(item.id) { $0.state = .failed(error.localizedDescription) }
    }
  }

  /// Changes one file, if it is still there.
  private func update(_ id: String, _ change: (inout Attachment) -> Void) {
    guard let at = items.firstIndex(where: { $0.id == id }) else { return }
    change(&items[at])
  }
}
