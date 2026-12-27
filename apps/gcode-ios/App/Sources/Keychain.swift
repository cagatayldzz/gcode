import Foundation
import RemoteCore
import Security

/// Keeps the pairing, which holds the secret, in the Keychain of this device only.
enum Keychain {
  private static var query: [String: Any] {
    [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: Bundle.main.bundleIdentifier ?? "",
      kSecAttrAccount as String: "pairing",
    ]
  }

  static func load() -> Pairing? {
    var query = query
    query[kSecReturnData as String] = true
    var found: CFTypeRef?
    guard SecItemCopyMatching(query as CFDictionary, &found) == errSecSuccess, let data = found as? Data else { return nil }
    return try? JSONDecoder().decode(Pairing.self, from: data)
  }

  /// Replaces what is kept; nil removes it. Says whether it worked.
  @discardableResult
  static func save(_ pairing: Pairing?, inBackground: Bool = false) -> Bool {
    SecItemDelete(query as CFDictionary)
    guard let pairing else { return true }
    guard let data = try? JSONEncoder().encode(pairing) else { return false }
    var item = query
    item[kSecValueData as String] = data
    item[kSecAttrAccessible as String] = accessibility(inBackground)
    return SecItemAdd(item as CFDictionary, nil) == errSecSuccess
  }

  /// Changes when what is kept can be read, without writing it again.
  static func setBackgroundAccess(_ inBackground: Bool) {
    SecItemUpdate(query as CFDictionary, [kSecAttrAccessible as String: accessibility(inBackground)] as CFDictionary)
  }

  /// Readable only while unlocked, unless looks in the background need it: then from the first unlock after a restart.
  private static func accessibility(_ inBackground: Bool) -> CFString {
    inBackground ? kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly : kSecAttrAccessibleWhenUnlockedThisDeviceOnly
  }
}
