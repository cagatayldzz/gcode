import CryptoKit
import Foundation
import Network
import Security

/// What a session needs of the connection to a computer, so that tests can stand in for it.
public protocol RemoteCalling: Sendable {
  /// Sends a request and reads its answer.
  func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value>
  /// Ends the connection for good: what waits fails and nothing is sent afterwards.
  func close() async
}

/// The connection to the paired computer. Requests go one at a time; a broken connection is opened again by the next request.
public actor Client: RemoteCalling {
  /// The longest a host is tried before the next one.
  private static let connectPatience: Duration = .seconds(5)
  /// The longest an answer is waited for, a little more than the computer takes to give up.
  private static let answerPatience: Duration = .seconds(25)
  /// The longest answer that is read.
  private static let answerLimit = 16 * 1024 * 1024

  private let pairing: Pairing
  private let queue = DispatchQueue(label: "remote-client")
  private var connection: NWConnection?
  private var buffer = Data()
  private var number = 0
  /// The request in flight, which the next one waits for.
  private var last: Task<Void, Never>?
  /// The host that answered last, tried first.
  private var preferred: String?
  /// What the computer said of itself when it was last greeted; kept while the connection is closed.
  public private(set) var host: HostInfo?
  /// Set once the pairing is given up, so that a waiting request cannot open the connection again.
  private var closed = false

  public init(pairing: Pairing) {
    self.pairing = pairing
  }

  /// Sends a request and reads its answer.
  public func call<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String? = nil) async throws -> Answer<Value> {
    let previous = last
    let task = Task { () async throws -> Answer<Value> in
      await previous?.value
      return try await self.perform(request, as: type, known: known)
    }
    last = Task { _ = try? await task.value }
    return try await task.value
  }

  /// Closes the connection and refuses every later request.
  public func close() {
    closed = true
    disconnect()
  }

  /// Drops the connection; the next request opens a new one.
  private func disconnect() {
    connection?.cancel()
    connection = nil
    buffer.removeAll()
  }

  /// One exchange over the open connection, opening it first when needed.
  private func perform<Value: Decodable & Sendable>(_ request: Request, as type: Value.Type, known: String?) async throws -> Answer<Value> {
    let connection = try await open()
    // Checked after the greeting and before anything is written. The connection stays usable.
    if let needed = request.capability, host?.capabilities.contains(needed) != true { throw RemoteError.unsupported }
    do {
      return try decodeAnswer(await exchange(request, over: connection, known: known), as: type)
    } catch let error as RemoteError {
      // A refusal leaves the connection usable.
      if case .refused = error { throw error }
      disconnect()
      throw error
    } catch {
      disconnect()
      throw RemoteError.unreachable
    }
  }

  /// The open connection, or a new one to the first host that answers and accepts the secret.
  private func open() async throws -> NWConnection {
    if let connection, connection.state == .ready { return connection }
    disconnect()
    var hosts = pairing.hosts
    if let preferred, let at = hosts.firstIndex(of: preferred) {
      hosts.remove(at: at)
      hosts.insert(preferred, at: 0)
    }
    for host in hosts {
      // Closing may happen while an earlier host is tried.
      guard !closed else { break }
      guard let connection = try? await connect(to: host) else { continue }
      // Or while this one was connecting, when there was nothing to cancel yet.
      guard !closed else {
        connection.cancel()
        break
      }
      self.connection = connection
      do {
        let line = try await exchange(.hello(token: pairing.token), over: connection, known: nil)
        _ = try decodeAnswer(line, as: Nothing.self)
      } catch let error as RemoteError {
        disconnect()
        throw error
      } catch {
        disconnect()
        continue
      }
      preferred = host
      return connection
    }
    throw RemoteError.unreachable
  }

  /// A TLS connection that accepts the paired computer's certificate and no other.
  private func connect(to host: String) async throws -> NWConnection {
    let tls = NWProtocolTLS.Options()
    let pin = pairing.pin
    sec_protocol_options_set_verify_block(
      tls.securityProtocolOptions,
      { _, trust, complete in
        let trust = sec_trust_copy_ref(trust).takeRetainedValue()
        guard let leaf = (SecTrustCopyCertificateChain(trust) as? [SecCertificate])?.first else { return complete(false) }
        let digest = SHA256.hash(data: SecCertificateCopyData(leaf) as Data)
        complete(digest.map { String(format: "%02x", $0) }.joined() == pin)
      }, queue)
    guard let port = NWEndpoint.Port(rawValue: pairing.port) else { throw RemoteError.unreachable }
    let connection = NWConnection(host: NWEndpoint.Host(host), port: port, using: NWParameters(tls: tls))
    let (states, report) = AsyncStream.makeStream(of: Bool.self)
    connection.stateUpdateHandler = { state in
      switch state {
      case .ready: report.yield(true)
      // Waiting means refused or no route; another host may do better.
      case .failed, .cancelled, .waiting: report.yield(false)
      default: break
      }
    }
    connection.start(queue: queue)
    let timeout = Task {
      try await Task.sleep(for: Self.connectPatience)
      report.yield(false)
    }
    defer { timeout.cancel() }
    for await ready in states {
      if ready { return connection }
      break
    }
    connection.cancel()
    throw RemoteError.unreachable
  }

  /// Writes one request line and reads one answer line.
  private func exchange(_ request: Request, over connection: NWConnection, known: String?) async throws -> Data {
    number += 1
    let line = try request.line(id: number, known: known)
    // Cancelling the connection ends a send or receive that would otherwise wait for ever.
    let timeout = Task {
      try await Task.sleep(for: Self.answerPatience)
      connection.cancel()
    }
    defer { timeout.cancel() }
    try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
      connection.send(
        content: line,
        completion: .contentProcessed { error in
          if let error { done.resume(throwing: error) } else { done.resume() }
        })
    }
    while true {
      if let end = buffer.firstIndex(of: 0x0A) {
        let answer = Data(buffer[buffer.startIndex..<end])
        buffer = Data(buffer[buffer.index(after: end)...])
        return answer
      }
      guard buffer.count < Self.answerLimit else { throw RemoteError.garbled }
      buffer.append(try await receive(from: connection))
    }
  }

  /// The next bytes that arrive.
  private func receive(from connection: NWConnection) async throws -> Data {
    try await withCheckedThrowingContinuation { done in
      connection.receive(minimumIncompleteLength: 1, maximumLength: 256 * 1024) { data, _, _, error in
        if let data, !data.isEmpty {
          done.resume(returning: data)
        } else {
          done.resume(throwing: error ?? NWError.posix(.ECONNRESET))
        }
      }
    }
  }
}
