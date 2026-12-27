import Foundation

/// What the computer can be asked to do, named as in the request. A name this app does not know is ignored.
public enum Capability: String, CaseIterable, Sendable {
  case overview, thread, watch, send, start, input, answer, reply, stop, folder, file, git, terminals, screen

  /// What a computer of protocol 1 does without listing it.
  public static let version1: Set<Capability> = [.overview, .thread, .send, .start, .answer, .reply, .stop]
}

/// What the computer says of itself in the answer to `hello`.
public struct HostInfo: Equatable, Sendable {
  /// The protocol version this app sends.
  public static let version = 1
  /// The versions of computers this app can talk to.
  public static let supported = 1...1

  public let name: String
  public let version: Int
  public let capabilities: Set<Capability>
}

/// The version alone, read before the rest, which another version may shape differently.
private struct Versioned: Decodable, Sendable {
  let version: Int?
}

/// The other fields of the answer to `hello`.
private struct Hello: Decodable, Sendable {
  let name: String?
  let capabilities: [String]?
}

/// Reads the answer to `hello` and refuses a computer this app cannot talk to.
public func decodeHello(_ line: Data) throws -> HostInfo {
  guard case .value(let versioned, _) = try decodeAnswer(line, as: Versioned.self) else { throw RemoteError.garbled }
  let version = versioned.version ?? 1
  guard HostInfo.supported.contains(version) else {
    let older = version < HostInfo.supported.lowerBound
    throw RemoteError.incompatible("Update the app on your \(older ? "computer" : "phone"): the two versions do not work together.")
  }
  guard case .value(let hello, _) = try decodeAnswer(line, as: Hello.self) else { throw RemoteError.garbled }
  // A missing list is an earlier computer; an empty one is taken at its word.
  let capabilities = hello.capabilities.map { Set($0.compactMap(Capability.init)) } ?? Capability.version1
  return HostInfo(name: hello.name ?? "", version: version, capabilities: capabilities)
}

/// One request. Every line sent is one of these as a JSON object.
public enum Request: Sendable {
  case hello(token: String)
  case overview
  case thread(String)
  /// A conversation followed by its changes, on a connection that carries nothing else afterwards.
  case watch(String)
  case send(thread: String, text: String)
  case start(project: String, text: String)
  /// The whole input of a waiting request.
  case input(thread: String, request: String)
  /// Agreeing names the revision of the request that was reviewed.
  case answer(thread: String, request: String, decision: Decision, revision: String?)
  /// The answers to questions, each as the question and the answer.
  case reply(thread: String, request: String, answers: [(question: String, answer: String)])
  case stop(thread: String)
  /// The entries of a folder; `path` is relative to the place, empty for the place itself.
  case folder(Place, path: String)
  case file(Place, path: String)
  case git(Place)
  /// The terminals of a project; an empty one means those of the home folder.
  case terminals(project: String)
  case screen(project: String, terminal: String)

  /// What the computer has to be able to do for this request; nil for the greeting, which every computer takes.
  public var capability: Capability? {
    switch self {
    case .hello: nil
    case .overview: .overview
    case .thread: .thread
    case .watch: .watch
    case .send: .send
    case .start: .start
    case .input: .input
    case .answer: .answer
    case .reply: .reply
    case .stop: .stop
    case .folder: .folder
    case .file: .file
    case .git: .git
    case .terminals: .terminals
    case .screen: .screen
    }
  }

  /// The line to send, with its newline. `known` is the revision the phone already has.
  public func line(id: Int, known: String? = nil) throws -> Data {
    var object: [String: Any] = ["id": id]
    switch self {
    case .hello(let token):
      object["method"] = "hello"
      object["token"] = token
      object["version"] = HostInfo.version
    case .overview:
      object["method"] = "overview"
    case .thread(let thread):
      object["method"] = "thread"
      object["thread"] = thread
    case .watch(let thread):
      object["method"] = "watch"
      object["thread"] = thread
    case .send(let thread, let text):
      object["method"] = "send"
      object["thread"] = thread
      object["text"] = text
    case .start(let project, let text):
      object["method"] = "start"
      object["project"] = project
      object["text"] = text
    case .input(let thread, let request):
      object["method"] = "input"
      object["thread"] = thread
      object["request"] = request
    case .answer(let thread, let request, let decision, let revision):
      object["method"] = "answer"
      object["thread"] = thread
      object["request"] = request
      object["decision"] = decision.rawValue
      object["revision"] = revision
    case .reply(let thread, let request, let answers):
      object["method"] = "reply"
      object["thread"] = thread
      object["request"] = request
      object["answers"] = answers.map { [$0.question, $0.answer] }
    case .stop(let thread):
      object["method"] = "stop"
      object["thread"] = thread
    case .folder(let place, let path):
      object["method"] = "folder"
      object[place.key] = place.value
      object["path"] = path
    case .file(let place, let path):
      object["method"] = "file"
      object[place.key] = place.value
      object["path"] = path
    case .git(let place):
      object["method"] = "git"
      object[place.key] = place.value
    case .terminals(let project):
      object["method"] = "terminals"
      object["project"] = project
    case .screen(let project, let terminal):
      object["method"] = "screen"
      object["project"] = project
      object["terminal"] = terminal
    }
    object["known"] = known
    var data = try JSONSerialization.data(withJSONObject: object)
    data.append(0x0A)
    return data
  }
}

/// What the computer can answer.
public enum Answer<Value: Decodable & Sendable>: Sendable {
  case value(Value, revision: String)
  /// The same as the revision the phone named.
  case unchanged
}

/// Why a request failed, in words for the user.
public enum RemoteError: LocalizedError, Equatable {
  /// The computer refused the request and says why.
  case refused(String)
  /// The secret is no longer accepted: the phone has to pair again.
  case unpaired
  /// The two apps speak versions that do not fit; the sentence says which one to update.
  case incompatible(String)
  /// The computer does not list what the request needs, so it was not sent.
  case unsupported
  case unreachable
  case garbled

  public var errorDescription: String? {
    switch self {
    case .refused(let reason): reason
    case .unpaired: "This phone is no longer paired. Scan the code on your computer again."
    case .incompatible(let reason): reason
    case .unsupported: "The app on your computer cannot do this. Update it there."
    case .unreachable:
      "The computer cannot be reached. It may be asleep or offline, or mobile access is off there. Your pairing is kept."
    case .garbled: "The answer of the computer is not understood. Update both apps."
    }
  }
}

/// Stands for an answer whose content does not matter.
public struct Nothing: Decodable, Sendable {}

/// The answer to starting a conversation.
public struct Started: Decodable, Sendable {
  public let thread: String
}

/// The fields of an answer that carries a value.
private struct Envelope<Value: Decodable>: Decodable {
  let ok: Value?
  let unchanged: Bool?
  let revision: String?
}

/// The fields of a refusal.
private struct Failure: Decodable {
  let error: String?
  let code: String?
}

/// Reads one answer line.
public func decodeAnswer<Value: Decodable & Sendable>(_ line: Data, as type: Value.Type) throws -> Answer<Value> {
  // The error is read first: an answer that fails to decode as a value still says why it was refused.
  if let failure = try? JSONDecoder().decode(Failure.self, from: line), let error = failure.error {
    switch failure.code {
    case "unpaired": throw RemoteError.unpaired
    case "incompatible": throw RemoteError.incompatible(error)
    default: throw RemoteError.refused(error)
    }
  }
  guard let envelope = try? JSONDecoder().decode(Envelope<Value>.self, from: line) else { throw RemoteError.garbled }
  if envelope.unchanged == true { return .unchanged }
  guard let value = envelope.ok else { throw RemoteError.garbled }
  return .value(value, revision: envelope.revision ?? "")
}
