import Foundation
import Observation

/// What a finger does on a device's screen.
public enum TouchStroke: String, Sendable {
  case down, move, up
}

/// A place on a picture, in ten-thousandths across and down, so that it means the same at every size the picture is shown.
public struct TouchPlace: Equatable, Sendable {
  public let x: Int
  public let y: Int

  public init(x: Int, y: Int) {
    (self.x, self.y) = (x, y)
  }

  /// The place a point of a picture shown `width` by `height` is; a point outside it is taken to its edge.
  public init(at point: (x: Double, y: Double), width: Double, height: Double) {
    let along = { (at: Double, length: Double) in Int((min(max(at / max(length, 1), 0), 1) * 10_000).rounded()) }
    self.init(x: along(point.x, width), y: along(point.y, height))
  }
}

/// What can be done with one device.
public enum DeviceAction: Equatable, Sendable {
  /// Starts the device, or connects to one that runs already.
  case start
  case stop
  /// Gives up the connection to the screen; the device goes on running.
  case release
  case home, back, recents, rotate
  case link(String)
  case logs, screenshot, record, finish, video
  /// The apps a project has built for this kind of device.
  case builds(project: String)
  case install(project: String, build: String)

  /// The fields it adds to the request.
  var fields: [String: Any] {
    switch self {
    case .start: ["action": "start"]
    case .stop: ["action": "stop"]
    case .release: ["action": "release"]
    case .home: ["action": "home"]
    case .back: ["action": "back"]
    case .recents: ["action": "recents"]
    case .rotate: ["action": "rotate"]
    case .link(let url): ["action": "link", "url": url]
    case .logs: ["action": "logs"]
    case .screenshot: ["action": "screenshot"]
    case .record: ["action": "record"]
    case .finish: ["action": "finish"]
    case .video: ["action": "video"]
    case .builds(let project): ["action": "builds", "project": project]
    case .install(let project, let build): ["action": "install", "project": project, "build": build]
    }
  }
}

/// A simulator or emulator of the computer.
public struct DeviceInfo: Decodable, Equatable, Identifiable, Sendable {
  public let id: String
  public let name: String
  public let detail: String
  /// `ios` or `android`.
  public let platform: String
  /// `off`, `starting`, `on` or `stopping`.
  public let state: String
  /// What is being done with it now.
  public let step: String?
  /// Whether the computer is connected to its screen.
  public let attached: Bool
  public let touch: Bool
  public let recording: Bool
  /// Whether a recorded video can be asked for.
  public let video: Bool
  /// How the last long work ended.
  public let message: String?
  public let failed: Bool
}

/// The devices, and what the computer lacks for them.
public struct DeviceList: Decodable, Equatable, Sendable {
  public let devices: [DeviceInfo]
  public let problems: [String]
}

/// One picture of a screen, or word that the computer is not connected to it.
public struct DeviceFrame: Decodable, Equatable, Sendable {
  public let detached: Bool?
  /// The size of the device's screen, which the picture may be smaller than.
  public let width: Int?
  public let height: Int?
  /// A JPEG.
  public let image: Data?
}

/// The last lines of a device's log.
public struct DeviceLog: Decodable, Sendable {
  public let text: String
}

/// A screenshot or a video.
public struct DeviceFile: Decodable, Sendable {
  public let name: String
  public let data: Data
}

/// The apps of a project that can be installed.
public struct DeviceBuilds: Decodable, Sendable {
  public struct Build: Decodable, Identifiable, Sendable {
    public let path: String
    public var id: String { path }
  }
  public let builds: [Build]
}

/// How large and fine the pictures are asked for, by how long they take to arrive.
public struct FrameQuality: Equatable, Sendable {
  private static let levels = [(max: 1280, quality: 70), (max: 960, quality: 55), (max: 640, quality: 45)]
  /// A picture that takes longer asks for smaller ones.
  private static let slow: Duration = .milliseconds(350)
  /// Only several quick pictures in a row ask for larger ones, so that the size does not swing.
  private static let quick: Duration = .milliseconds(120)
  private static let steady = 8

  private var level = 0
  private var run = 0

  public init() {}

  public var max: Int { Self.levels[level].max }
  public var quality: Int { Self.levels[level].quality }

  /// Takes how long the last picture took from asking to arriving.
  public mutating func took(_ time: Duration) {
    if time > Self.slow {
      (level, run) = (min(level + 1, Self.levels.count - 1), 0)
    } else if time < Self.quick {
      run += 1
      if run >= Self.steady { (level, run) = (Swift.max(level - 1, 0), 0) }
    } else {
      run = 0
    }
  }
}

/// The screen of one device while it is looked at. It never names another device, so nothing it sends can reach another one: a
/// different device gets a viewer of its own. Pictures and touches each have a connection, so that neither waits behind the
/// other or behind the conversations.
@MainActor @Observable
public final class DeviceViewer {
  private struct Stroke {
    let stroke: TouchStroke
    let place: TouchPlace
    let width: Int
    let height: Int
  }

  public let device: String
  /// The last picture, while the computer is connected to the screen.
  public private(set) var frame: DeviceFrame?
  /// What the computer lists of the device; nil before it was read or when it is gone.
  public private(set) var info: DeviceInfo?
  public private(set) var problem: String?

  private let connect: @Sendable () async -> any RemoteCalling
  private var input: (any RemoteCalling)?
  private var waiting: [Stroke] = []
  private var sending: Task<Void, Never>?
  /// The finger while it is down, where it was last.
  private var finger: Stroke?

  public init(device: String, connect: @escaping @Sendable () async -> any RemoteCalling) {
    self.device = device
    self.connect = connect
  }

  /// Reads the screen until the task is cancelled, which the view does when it is left or the app goes to the back. The
  /// connection to the screen is then given up.
  public func run(pause: Duration = .seconds(1)) async {
    let frames = await connect()
    let input = await connect()
    self.input = input
    var quality = FrameQuality()
    var revision: String?
    var listed = ContinuousClock.now - .seconds(60)
    // A device that cannot be connected to is not tried for ever; the user can ask again.
    var attempts = 0
    while !Task.isCancelled {
      do {
        // The state, a recording and how long work ended are read now and then, and at once while there is no picture.
        if frame == nil || listed.duration(to: .now) >= .seconds(3) {
          try await list(over: frames)
          listed = .now
        }
        let asked = ContinuousClock.now
        let answer = try await frames.call(
          .frame(device: device, max: quality.max, quality: quality.quality), as: DeviceFrame.self, known: revision)
        if Task.isCancelled { break }
        problem = nil
        switch answer {
        case .unchanged:
          try? await Task.sleep(for: .milliseconds(100))
        case .value(let picture, let next) where picture.detached != true:
          (frame, revision) = (picture, next)
          attempts = 0
          quality.took(asked.duration(to: .now))
        case .value:
          (frame, revision) = (nil, nil)
          // A device that runs is connected to; one that is off waits for the user to start it.
          if info?.state == "on" && info?.attached == false && info?.step == nil && attempts < 3 {
            attempts += 1
            _ = try await frames.call(.device(device, .start), as: Nothing.self, known: nil)
          }
          try? await Task.sleep(for: pause)
        }
      } catch {
        if Task.isCancelled { break }
        problem = error.localizedDescription
        (frame, revision) = (nil, nil)
        try? await Task.sleep(for: pause)
      }
    }
    lift()
    await sending?.value
    _ = try? await input.call(.device(device, .release), as: Nothing.self, known: nil)
    await frames.close()
    await input.close()
    (frame, self.input) = (nil, nil)
  }

  private func list(over connection: any RemoteCalling) async throws {
    if case .value(let list, _) = try await connection.call(.devices, as: DeviceList.self, known: nil) {
      info = list.devices.first { $0.id == device }
    }
  }

  /// Puts the finger down, moves it or lifts it on the picture on screen, without waiting for the computer.
  public func touch(_ stroke: TouchStroke, at place: TouchPlace) {
    guard let width = frame?.width, let height = frame?.height, info?.touch != false else { return }
    // A move or lift without a press before it belongs to a finger that is up already.
    guard stroke == .down || finger != nil else { return }
    let made = Stroke(stroke: stroke, place: place, width: width, height: height)
    finger = stroke == .up ? nil : made
    send(made)
  }

  /// Follows a pointer that is held on the picture: the first place presses, the later ones move.
  public func drag(to place: TouchPlace) {
    touch(finger == nil ? .down : .move, at: place)
  }

  /// Lifts a finger that is still down, where it was last.
  public func lift() {
    guard let held = finger else { return }
    finger = nil
    send(Stroke(stroke: .up, place: held.place, width: held.width, height: held.height))
  }

  private func send(_ stroke: Stroke) {
    // Of the moves that wait only the newest is kept, so that the device does not trail behind.
    if stroke.stroke == .move && waiting.last?.stroke == .move { waiting.removeLast() }
    waiting.append(stroke)
    guard sending == nil, let input else { return }
    sending = Task {
      while !waiting.isEmpty {
        let next = waiting.removeFirst()
        do {
          _ = try await input.call(
            .touch(device: device, stroke: next.stroke, place: next.place, width: next.width, height: next.height),
            as: Nothing.self, known: nil)
        } catch {
          problem = error.localizedDescription
        }
      }
      sending = nil
    }
  }
}
