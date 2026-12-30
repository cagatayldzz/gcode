import Foundation
import Observation

/// A browser tab the computer's user shares with the phone.
public struct SharedTab: Decodable, Equatable, Identifiable, Sendable {
  public let id: String
  public let title: String
  /// Without a login, a query or a fragment, which often carry secrets.
  public let url: String
  public let loading: Bool
  /// Whether it is on the computer's screen, which is where its pictures are taken.
  public let shown: Bool
}

/// The shared tabs.
public struct SharedTabs: Decodable, Equatable, Sendable {
  public let tabs: [SharedTab]
}

/// Why the computer gives no picture of a tab or did not do what was asked. A reason this app does not know reads as `other`.
public enum BrowserBlock: String, Sendable {
  /// The tab is not shared any more.
  case revoked
  /// The tab is not on the computer's screen.
  case hidden
  /// The page asks for a password, a code or a card.
  case sensitive
  /// The page is not the one of the picture that was touched.
  case stale
  case changing, busy, other

  /// Whether the next picture is likely to be fine, so that the last one stays on screen meanwhile.
  public var passes: Bool { [.changing, .busy].contains(self) }
}

/// One picture of a page, or the reason there is none.
public struct BrowserFrame: Decodable, Equatable, Sendable {
  public let blocked: String?
  /// The name of what the picture shows, which a touch gives back.
  public let view: String?
  public let width: Int?
  public let height: Int?
  /// A JPEG.
  public let image: Data?

  public var block: BrowserBlock? { blocked.map { BrowserBlock(rawValue: $0) ?? .other } }
}

/// What is done with a shared tab besides touching its page.
public enum BrowserAction: Equatable, Sendable {
  /// Puts the tab on the computer's screen.
  case select
  case back, forward, reload, close
  case open(String)

  /// The fields it adds to the request.
  var fields: [String: Any] {
    switch self {
    case .select: ["action": "select"]
    case .back: ["action": "back"]
    case .forward: ["action": "forward"]
    case .reload: ["action": "reload"]
    case .close: ["action": "close"]
    case .open(let url): ["action": "open", "url": url]
    }
  }
}

/// A touch or key on the page. Places and distances are ten-thousandths of the picture.
public enum BrowserInput: Equatable, Sendable {
  case tap(TouchPlace)
  case scroll(TouchPlace, dx: Int, dy: Int)
  case text(String)
  /// `enter`, `backspace` or `escape`.
  case key(String)

  /// The fields it adds to the request.
  var fields: [String: Any] {
    switch self {
    case .tap(let place): ["kind": "tap", "x": place.x, "y": place.y]
    case .scroll(let place, let dx, let dy): ["kind": "scroll", "x": place.x, "y": place.y, "dx": dx, "dy": dy]
    case .text(let text): ["kind": "text", "text": text]
    case .key(let key): ["kind": "key", "key": key]
    }
  }
}

/// The requests about shared browser tabs.
public enum BrowserRequest: Equatable, Sendable {
  case tabs
  case act(tab: String, BrowserAction)
  /// The picture of a tab's page, its longer side at most `max` pixels.
  case frame(tab: String, max: Int, quality: Int)
  /// A touch or key on the picture named `view`.
  case input(tab: String, view: String, BrowserInput)

  var capability: Capability {
    switch self {
    case .tabs: .browserTabs
    case .act: .browser
    case .frame: .browserFrame
    case .input: .browserInput
    }
  }

  var effect: Effect {
    switch self {
    case .tabs, .frame: .read
    case .act(let tab, _): .write(lane: "browser:\(tab)", keeps: false)
    // Sent as it happens and never a second time.
    case .input(let tab, _, _): .live(lane: "browser:\(tab)")
    }
  }

  /// The request's own fields.
  var fields: [String: Any] {
    switch self {
    case .tabs: return ["method": "browser_tabs"]
    case .act(let tab, let action):
      return action.fields.merging(["method": "browser", "tab": tab]) { $1 }
    case .frame(let tab, let max, let quality):
      return ["method": "browser_frame", "tab": tab, "max": max, "quality": quality]
    case .input(let tab, let view, let input):
      return input.fields.merging(["method": "browser_input", "tab": tab, "view": view]) { $1 }
    }
  }
}

/// The page of one shared tab while it is looked at. It never names another tab, so nothing it sends can reach another one.
/// Pictures are asked for one at a time, so that a slow link gets fewer of them instead of a queue, and only while `run` is under
/// way, which the view ends when it is left or the app goes to the back. Inputs that wait are dropped then, and whenever the
/// computer refuses one, rather than sent late.
@MainActor @Observable
public final class BrowserViewer {
  /// The most inputs that wait to be sent; more are dropped.
  private static let queued = 20

  private struct Waiting {
    var input: BrowserInput
    let view: String
  }

  public let tab: String
  /// The last picture that was sent.
  public private(set) var frame: BrowserFrame?
  /// Why there is no current picture.
  public private(set) var block: BrowserBlock?
  public private(set) var problem: String?

  private let connect: @Sendable () async -> any RemoteCalling
  private var input: (any RemoteCalling)?
  private var waiting: [Waiting] = []
  /// The picture the computer need not send again.
  @ObservationIgnored private var revision: String?
  private var sending: Task<Void, Never>?

  public init(tab: String, connect: @escaping @Sendable () async -> any RemoteCalling) {
    self.tab = tab
    self.connect = connect
  }

  /// Whether the picture on screen may be touched.
  public var live: Bool { block == nil && frame?.view != nil && input != nil }

  /// Reads the page until the task is cancelled. `pause` is waited after a picture that changed; a page that stands still is
  /// asked for less often, which spares both batteries.
  public func run(pause: Duration = .milliseconds(150)) async {
    let frames = await connect()
    let input = await connect()
    self.input = input
    var quality = FrameQuality()
    var still = 0
    revision = nil
    while !Task.isCancelled {
      var wait = pause
      do {
        let asked = ContinuousClock.now
        let answer = try await frames.call(
          .browser(.frame(tab: tab, max: quality.max, quality: quality.quality)), as: BrowserFrame.self, known: revision)
        if Task.isCancelled { break }
        problem = nil
        switch answer {
        case .unchanged:
          still += 1
          wait = pause * min(2 + still, 7)
        case .value(let picture, let next):
          (revision, still) = (next, 0)
          block = picture.block
          if let block {
            waiting = []
            // What may not be shown any more is taken off the screen at once.
            if !block.passes { frame = nil }
            wait = pause * 6
          } else {
            frame = picture
            quality.took(asked.duration(to: .now))
          }
        }
      } catch {
        if Task.isCancelled { break }
        problem = error.localizedDescription
        (frame, revision, waiting) = (nil, nil, [])
        wait = pause * 7
      }
      try? await Task.sleep(for: wait)
    }
    (waiting, self.input, frame, block) = ([], nil, nil, nil)
    await frames.close()
    await input.close()
  }

  /// Sends a touch or key for the picture on screen, without waiting for the computer. Nothing is sent without a current one.
  public func send(_ made: BrowserInput) {
    guard live, let view = frame?.view else { return }
    // Scrolls that wait become one, so that the page does not trail behind the finger.
    if case .scroll(let place, let dx, let dy) = made, let last = waiting.last, last.view == view,
      case .scroll(_, let before, let down) = last.input
    {
      waiting[waiting.count - 1].input = .scroll(place, dx: before + dx, dy: down + dy)
    } else {
      guard waiting.count < Self.queued else { return }
      waiting.append(Waiting(input: made, view: view))
    }
    guard sending == nil, let input else { return }
    sending = Task {
      while !waiting.isEmpty {
        let next = waiting.removeFirst()
        do {
          let answer = try await input.call(
            .browser(.input(tab: tab, view: next.view, next.input)), as: BrowserFrame.self, known: nil)
          if case .value(let done, _) = answer, let refused = done.block {
            waiting = []
            // A page that moved on is simply shown anew.
            if refused != .stale {
              block = refused
              if !refused.passes { frame = nil }
              // The next picture is asked for whole, so that an unchanged page does not leave the reason standing.
              revision = nil
            }
          }
        } catch {
          waiting = []
          problem = error.localizedDescription
        }
      }
      sending = nil
    }
  }

  /// Waits until what was sent has been answered; for tests.
  func settle() async {
    await sending?.value
  }
}
