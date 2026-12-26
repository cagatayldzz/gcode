import Foundation

/// One request. Every line sent is one of these as a JSON object.
public enum Request: Sendable {
  case hello(token: String)
  case overview
  case thread(String)
  case send(thread: String, text: String)
  case start(project: String, text: String)
  case answer(thread: String, request: String, decision: Decision)
  /// The answers to questions, each as the question and the answer.
  case reply(thread: String, request: String, answers: [(question: String, answer: String)])
  case stop(thread: String)

  /// The line to send, with its newline. `known` is the revision the phone already has.
  public func line(id: Int, known: String? = nil) throws -> Data {
    var object: [String: Any] = ["id": id]
    switch self {
    case .hello(let token):
      object["method"] = "hello"
      object["token"] = token
    case .overview:
      object["method"] = "overview"
    case .thread(let thread):
      object["method"] = "thread"
      object["thread"] = thread
    case .send(let thread, let text):
      object["method"] = "send"
      object["thread"] = thread
      object["text"] = text
    case .start(let project, let text):
      object["method"] = "start"
      object["project"] = project
      object["text"] = text
    case .answer(let thread, let request, let decision):
      object["method"] = "answer"
      object["thread"] = thread
      object["request"] = request
      object["decision"] = decision.rawValue
    case .reply(let thread, let request, let answers):
      object["method"] = "reply"
      object["thread"] = thread
      object["request"] = request
      object["answers"] = answers.map { [$0.question, $0.answer] }
    case .stop(let thread):
      object["method"] = "stop"
      object["thread"] = thread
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
  case unreachable
  case garbled

  public var errorDescription: String? {
    switch self {
    case .refused(let reason): reason
    case .unpaired: "This phone is no longer paired. Scan the code on your computer again."
    case .unreachable: "The computer cannot be reached. Check that the app is open there and both are on the same network."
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
    throw failure.code == "unpaired" ? RemoteError.unpaired : RemoteError.refused(error)
  }
  guard let envelope = try? JSONDecoder().decode(Envelope<Value>.self, from: line) else { throw RemoteError.garbled }
  if envelope.unchanged == true { return .unchanged }
  guard let value = envelope.ok else { throw RemoteError.garbled }
  return .value(value, revision: envelope.revision ?? "")
}
