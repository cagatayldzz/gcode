import Foundation
import Network

/// A development server the computer shares.
public struct PreviewServer: Decodable, Hashable, Sendable, Identifiable {
  public let port: Int
  public let name: String

  public var id: Int { port }
}

/// The answer to `previews`.
public struct PreviewList: Decodable, Equatable, Sendable {
  public let previews: [PreviewServer]
}

/// An open pipe to a shared server, with what already arrived through it.
public struct Tunnel: Sendable {
  public let connection: NWConnection
  public let early: Data
}

/// Listens on the phone itself and passes each connection through a tunnel to one shared server of the computer, so that the
/// web view reaches it as `localhost`: pages, reloading and WebSockets work as on the computer.
///
/// Other apps on the phone can connect to such a port too. A connection is therefore passed on only when its first request
/// carries the cookie the web view of this preview was given.
public actor PreviewForwarder {
  /// The cookie that admits a connection.
  public static let cookie = "preview_gate"
  /// The longest head of a request that is read.
  private static let headLimit = 64 * 1024
  /// The most tunnels being opened at once; the computer takes few connections that have not said what they are for.
  private static let openingLimit = 3

  private let port: Int
  private let secret: String
  private let computer: any RemoteCalling
  private let queue = DispatchQueue(label: "preview-forwarder")
  private var listener: NWListener?
  /// Both ends of what is open, ended together by `stop`.
  private var open: [ObjectIdentifier: NWConnection] = [:]
  private var opening = 0
  private var waiting: [CheckedContinuation<Void, Never>] = []
  /// Why the last connection could not be passed on.
  public private(set) var failure: String?

  public init(port: Int, secret: String, computer: any RemoteCalling) {
    self.port = port
    self.secret = secret
    self.computer = computer
  }

  /// Starts listening and returns the port: the computer's own when it is free here, so that addresses the page knows stay
  /// true, else any.
  public func start() async throws -> UInt16 {
    stop()
    for wanted in [NWEndpoint.Port(rawValue: UInt16(exactly: port) ?? 0) ?? .any, .any] {
      if let taken = try? await listen(on: wanted) { return taken }
    }
    throw RemoteError.unreachable
  }

  /// Stops listening and closes every connection.
  public func stop() {
    listener?.cancel()
    listener = nil
    for connection in open.values { connection.cancel() }
    open = [:]
  }

  private func listen(on wanted: NWEndpoint.Port) async throws -> UInt16 {
    let parameters = NWParameters.tcp
    // Only this device can reach it.
    parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: wanted)
    let listener = try NWListener(using: parameters)
    listener.newConnectionHandler = { [weak self] connection in
      Task { await self?.serve(connection) }
    }
    let (states, report) = AsyncStream.makeStream(of: Bool.self)
    listener.stateUpdateHandler = { state in
      switch state {
      case .ready: report.yield(true)
      case .failed, .cancelled, .waiting: report.yield(false)
      default: break
      }
    }
    listener.start(queue: queue)
    for await ready in states {
      guard ready, let taken = listener.port else { break }
      self.listener = listener
      return taken.rawValue
    }
    listener.cancel()
    throw RemoteError.unreachable
  }

  /// Admits one connection of the web view and pipes it until either side ends.
  private func serve(_ local: NWConnection) async {
    guard listener != nil else { return local.cancel() }
    keep(local)
    defer { drop(local) }
    local.start(queue: queue)
    var head = Data()
    while head.range(of: Data("\r\n\r\n".utf8)) == nil {
      guard head.count < Self.headLimit, let (more, ended) = try? await receive(from: local), !more.isEmpty || !ended else { return }
      head.append(more)
    }
    guard admits(head) else { return await answer(local, status: "403 Forbidden", "This preview belongs to the app.") }
    let tunnel: Tunnel
    do {
      tunnel = try await dial()
    } catch {
      failure = error.localizedDescription
      return await answer(local, status: "502 Bad Gateway", error.localizedDescription)
    }
    failure = nil
    let remote = tunnel.connection
    // The preview may have been left while the computer answered.
    guard listener != nil else { return remote.cancel() }
    keep(remote)
    defer { drop(remote) }
    do {
      try await send(head, to: remote)
      if !tunnel.early.isEmpty { try await send(tunnel.early, to: local) }
    } catch {
      return
    }
    await withTaskGroup(of: Void.self) { group in
      group.addTask { await self.pass(local, to: remote) }
      group.addTask { await self.pass(remote, to: local) }
      // The end of one side ends the other.
      await group.next()
      local.cancel()
      remote.cancel()
    }
  }

  /// Opens a tunnel, a few at a time.
  private func dial() async throws -> Tunnel {
    while opening >= Self.openingLimit {
      await withCheckedContinuation { waiting.append($0) }
    }
    opening += 1
    defer {
      opening -= 1
      if !waiting.isEmpty { waiting.removeFirst().resume() }
    }
    return try await computer.openTunnel(port: port)
  }

  /// Whether the request carries the cookie.
  private func admits(_ head: Data) -> Bool {
    let wanted = "\(Self.cookie)=\(secret)"
    return String(decoding: head, as: UTF8.self).components(separatedBy: "\r\n").prefix { !$0.isEmpty }.contains { line in
      guard line.lowercased().hasPrefix("cookie:") else { return false }
      return line.dropFirst("cookie:".count).split(separator: ";").contains { $0.trimmingCharacters(in: .whitespaces) == wanted }
    }
  }

  private func keep(_ connection: NWConnection) {
    open[ObjectIdentifier(connection)] = connection
  }

  private func drop(_ connection: NWConnection) {
    connection.cancel()
    open[ObjectIdentifier(connection)] = nil
  }

  /// A short page that says why there is no page.
  private func answer(_ connection: NWConnection, status: String, _ text: String) async {
    let body = Data(text.utf8)
    let head = "HTTP/1.1 \(status)\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: \(body.count)\r\nConnection: close\r\n\r\n"
    try? await send(Data(head.utf8) + body, to: connection)
  }

  /// Copies one direction, waiting for each piece to be taken before reading the next.
  private nonisolated func pass(_ from: NWConnection, to: NWConnection) async {
    while let (data, ended) = try? await receive(from: from) {
      if !data.isEmpty, (try? await send(data, to: to)) == nil { return }
      if ended { return }
    }
  }

  private nonisolated func receive(from connection: NWConnection) async throws -> (Data, Bool) {
    try await withCheckedThrowingContinuation { done in
      connection.receive(minimumIncompleteLength: 1, maximumLength: 64 * 1024) { data, _, ended, error in
        if let error, data?.isEmpty != false {
          done.resume(throwing: error)
        } else {
          done.resume(returning: (data ?? Data(), ended))
        }
      }
    }
  }

  private nonisolated func send(_ data: Data, to connection: NWConnection) async throws {
    try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
      connection.send(
        content: data,
        completion: .contentProcessed { error in
          if let error { done.resume(throwing: error) } else { done.resume() }
        })
    }
  }
}
