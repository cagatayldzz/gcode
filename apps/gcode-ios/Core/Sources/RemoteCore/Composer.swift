import Foundation

/// One of the two limit windows of the account a conversation uses.
public struct ComposerWindow: Decodable, Equatable, Sendable {
  /// `five_hours` or `week`.
  public let window: String
  /// The share used, where 1 is all of it.
  public let used: Double

  /// The short name under the message box, as the computer writes it.
  public var title: String { window == "week" ? String(localized: "1w") : String(localized: "5h") }

  public var percent: Int { Int((used * 100).rounded()) }
}

/// What the message box of a conversation offers, as the computer says it: what its own card of the model offers, and what the
/// next message goes with.
public struct ComposerOptions: Decodable, Equatable, Sendable {
  public let assistant: String
  public let models: [StartModel]
  public let efforts: [String]
  public let modes: [StartMode]
  /// Names; nil leaves each to the assistant.
  public let model: String?
  public let effort: String?
  public let mode: String?
  /// The model the assistant says it answers with, shown while none is picked.
  public let reported: String
  public let windows: [ComposerWindow]

  /// What the model is called on the button; empty when neither a pick nor an answer names one.
  public var modelTitle: String {
    guard let model else { return reported }
    return models.first { $0.name == model }?.title ?? model
  }

  public var modeTitle: String? {
    modes.first { $0.name == mode }?.title ?? mode
  }

  /// The reasoning levels the picked model takes.
  public var levels: [String] {
    guard let taken = models.first(where: { $0.name == model })?.levels, !taken.isEmpty else { return efforts }
    return efforts.filter(taken.contains)
  }

  /// The request for another model, without a reasoning level that model does not take.
  public func choose(model: String?, thread: String) -> Request {
    let taken = models.first { $0.name == model }?.levels ?? []
    let kept = effort.flatMap { taken.isEmpty || taken.contains($0) ? $0 : nil }
    return .choose(thread: thread, model: model, effort: kept, mode: mode)
  }
}
