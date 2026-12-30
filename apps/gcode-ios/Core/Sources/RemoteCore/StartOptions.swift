import Foundation

/// What one conversation is started with. Every part the phone shows is sent, so that the computer fills nothing in.
public struct StartChoice: Decodable, Equatable, Sendable {
  public var assistant: String
  /// The id of an added account; empty is the assistant's own sign-in.
  public var account: String
  /// Names; nil leaves each to the assistant.
  public var model: String?
  public var effort: String?
  public var mode: String?

  public init(assistant: String, account: String = "", model: String? = nil, effort: String? = nil, mode: String? = nil) {
    (self.assistant, self.account, self.model, self.effort, self.mode) = (assistant, account, model, effort, mode)
  }

  /// The object of the request; a part left to the assistant is not named.
  var fields: [String: Any] {
    var fields: [String: Any] = ["assistant": assistant, "account": account]
    fields["model"] = model
    fields["effort"] = effort
    fields["mode"] = mode
    return fields
  }
}

/// One sign-in of an assistant.
public struct StartAccount: Decodable, Equatable, Identifiable, Sendable {
  public let id: String
  public let name: String
}

/// One model of an assistant.
public struct StartModel: Decodable, Equatable, Identifiable, Sendable {
  public let name: String
  public let title: String
  /// The reasoning levels it takes; empty takes all of the assistant's.
  public let levels: [String]
  public var id: String { name }
}

/// One permission mode of an assistant.
public struct StartMode: Decodable, Equatable, Identifiable, Sendable {
  public let name: String
  public let title: String
  public let description: String
  /// Why it cannot be picked from the phone.
  public let disabled: String?
  public var id: String { name }
}

/// One assistant with what it offers.
public struct StartAssistant: Decodable, Equatable, Identifiable, Sendable {
  public let id: String
  public let name: String
  /// Why no conversation can be started with it.
  public let disabled: String?
  public let accounts: [StartAccount]
  public let models: [StartModel]
  public let efforts: [String]
  public let modes: [StartMode]
  /// What the computer's settings would start it with.
  public let defaults: StartChoice

  /// The reasoning levels the named model takes; every level when no model is named.
  public func efforts(for model: String?) -> [String] {
    guard let levels = models.first(where: { $0.name == model })?.levels, !levels.isEmpty else { return efforts }
    return efforts.filter(levels.contains)
  }

  /// Whether every part of the choice is still listed.
  func lists(_ choice: StartChoice) -> Bool {
    accounts.contains { $0.id == choice.account }
      && (choice.model == nil || models.contains { $0.name == choice.model })
      && (choice.effort.map(efforts(for: choice.model).contains) ?? true)
      && (choice.mode == nil || modes.contains { $0.name == choice.mode })
  }
}

/// What a new conversation in a project can be started with, as the computer says it.
public struct StartOptions: Decodable, Equatable, Sendable {
  /// Why nothing can be started in the project.
  public let blocked: String?
  /// The assistant the computer's settings would use.
  public let assistant: String?
  public let assistants: [StartAssistant]

  public func assistant(_ id: String) -> StartAssistant? {
    assistants.first { $0.id == id }
  }

  /// What to show once the options are read: the earlier pick while the computer still offers all of it, else what its
  /// settings say. An earlier pick of an assistant that lost a part falls back to that assistant's own settings.
  public func choice(keeping previous: StartChoice?) -> StartChoice? {
    if let previous, let kept = assistant(previous.assistant) {
      return kept.lists(previous) ? previous : kept.defaults
    }
    // With nothing that can be started, the first one is shown so that its reason is.
    return (assistant.flatMap { assistant($0) } ?? assistants.first)?.defaults
  }

  /// Why the choice cannot be started, in the computer's words; nil when it can.
  public func problem(with choice: StartChoice) -> String? {
    if let blocked { return blocked }
    let picked = assistant(choice.assistant)
    return picked?.disabled ?? picked?.modes.first { $0.name == choice.mode }?.disabled
  }

  /// The choice with another model, without a reasoning level that model does not take.
  public func choice(_ choice: StartChoice, model: String?) -> StartChoice {
    var next = choice
    next.model = model
    if let effort = next.effort, !(assistant(next.assistant)?.efforts(for: model).contains(effort) ?? false) {
      next.effort = nil
    }
    return next
  }
}
