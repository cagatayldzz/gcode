import Foundation

/// What the pairing link of the computer holds: where it is, the secret and the certificate to expect.
public struct Pairing: Codable, Equatable, Sendable {
  /// Names and addresses to try, the most stable first.
  public let hosts: [String]
  public let port: UInt16
  public let token: String
  /// The SHA-256 of the computer's certificate, as lower-case hex.
  public let pin: String

  public init(hosts: [String], port: UInt16, token: String, pin: String) {
    self.hosts = hosts
    self.port = port
    self.token = token
    self.pin = pin
  }

  /// Reads a `<scheme>://pair?…` link; nil when it is not one or misses a part.
  public init?(link: String) {
    guard let parts = URLComponents(string: link.trimmingCharacters(in: .whitespacesAndNewlines)), parts.host == "pair" else { return nil }
    let value = { (name: String) in parts.queryItems?.first { $0.name == name }?.value ?? "" }
    let hosts = value("host").split(separator: ",").map(String.init)
    let pin = value("pin").lowercased()
    guard !hosts.isEmpty, let port = UInt16(value("port")), port > 0, !value("token").isEmpty, pin.count == 64, pin.allSatisfy(\.isHexDigit)
    else { return nil }
    self.init(hosts: hosts, port: port, token: value("token"), pin: pin)
  }
}
