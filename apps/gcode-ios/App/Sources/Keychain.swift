import Foundation
import RemoteCore
import Security

/// Keeps the saved computers, which hold their secrets, in the Keychain of this device only.
enum Keychain {
  /// The item of the catalog, and the one of an earlier app, which kept a single pairing.
  private static let catalogAccount = "hosts"
  private static let singleAccount = "pairing"

  private static func query(_ account: String) -> [String: Any] {
    [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: Bundle.main.bundleIdentifier ?? "",
      kSecAttrAccount as String: account,
    ]
  }

  /// What reading found. A locked phone is not an empty catalog: writing over it then would lose every pairing.
  enum Loaded {
    case catalog(HostCatalog)
    case unavailable
  }

  static func load(inBackground: Bool) -> Loaded {
    switch read(catalogAccount) {
    case .found(let data):
      // What cannot be understood is left where it is until the user pairs again.
      return .catalog((try? JSONDecoder().decode(HostCatalog.self, from: data)) ?? HostCatalog())
    case .locked: return .unavailable
    case .missing: break
    }
    switch read(singleAccount) {
    case .found(let data):
      guard let pairing = try? JSONDecoder().decode(Pairing.self, from: data) else { return .catalog(HostCatalog()) }
      let catalog = HostCatalog(single: pairing)
      // The old item goes only once the new one holds it.
      if save(catalog, inBackground: inBackground) { SecItemDelete(query(singleAccount) as CFDictionary) }
      return .catalog(catalog)
    case .locked: return .unavailable
    case .missing: return .catalog(HostCatalog())
    }
  }

  /// Replaces what is kept, in place, so that a failure leaves the earlier catalog. Says whether it worked.
  @discardableResult
  static func save(_ catalog: HostCatalog, inBackground: Bool) -> Bool {
    guard !catalog.hosts.isEmpty else {
      SecItemDelete(query(singleAccount) as CFDictionary)
      let status = SecItemDelete(query(catalogAccount) as CFDictionary)
      return status == errSecSuccess || status == errSecItemNotFound
    }
    guard let data = try? JSONEncoder().encode(catalog) else { return false }
    let values: [String: Any] = [kSecValueData as String: data, kSecAttrAccessible as String: accessibility(inBackground)]
    let status = SecItemUpdate(query(catalogAccount) as CFDictionary, values as CFDictionary)
    guard status == errSecItemNotFound else { return status == errSecSuccess }
    return SecItemAdd(query(catalogAccount).merging(values) { $1 } as CFDictionary, nil) == errSecSuccess
  }

  /// Changes when what is kept can be read, without writing it again.
  static func setBackgroundAccess(_ inBackground: Bool) {
    let values = [kSecAttrAccessible as String: accessibility(inBackground)]
    SecItemUpdate(query(catalogAccount) as CFDictionary, values as CFDictionary)
  }

  private enum Read {
    case found(Data)
    case missing
    case locked
  }

  private static func read(_ account: String) -> Read {
    var query = query(account)
    query[kSecReturnData as String] = true
    var found: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &found)
    if status == errSecSuccess, let data = found as? Data { return .found(data) }
    return status == errSecItemNotFound ? .missing : .locked
  }

  /// Readable only while unlocked, unless looks in the background need it: then from the first unlock after a restart.
  private static func accessibility(_ inBackground: Bool) -> CFString {
    inBackground ? kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly : kSecAttrAccessibleWhenUnlockedThisDeviceOnly
  }
}
