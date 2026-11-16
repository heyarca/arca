import Foundation
import Security

/// Owner tokens of the cards this device created in ARCA (contract §4).
///
/// One Keychain item per relay owner in the app's own group: this device
/// only, never synchronized, never logged. On iPhone the newest card is also
/// offered to ARCA Connect through the shared group item `connect-owner`
/// (JSON `{ownerId, token, handle}`), so Connect can adopt it and pull the
/// inbox. The Mac has no shared group (see `SharedAccountBridge`).
public enum ConnectOwnerStore {
    static let sharedService = "app.heyarca.shared"
    static let sharedAccount = "connect-owner"

    static func localAccount(_ ownerId: String) -> String { "connect-owner.\(ownerId)" }

    /// Keeps `credentials`; false when this device's own item could not be
    /// written. The shared item is written for a card new to this device and
    /// rewritten when it already describes the same owner (a rename here), so
    /// renaming an older card never replaces the one Connect holds.
    @discardableResult
    public static func save(_ credentials: ConnectOwnerCredentials) -> Bool {
        guard let data = try? JSONEncoder().encode(credentials) else { return false }
        let isNew = load(ownerId: credentials.ownerId) == nil
        let kept = write(data, query: localQuery(credentials.ownerId)) == errSecSuccess
        #if os(iOS)
        if isNew || readShared()?.ownerId == credentials.ownerId {
            // An unsigned build has no shared-group entitlement
            // (errSecMissingEntitlement); the card still works from this app.
            _ = write(data, query: sharedQuery())
        }
        #else
        _ = isNew
        #endif
        return kept
    }

    public static func load(ownerId: String) -> ConnectOwnerCredentials? {
        read(localQuery(ownerId))
    }

    /// The item offered to ARCA Connect. iOS only.
    public static func readShared() -> ConnectOwnerCredentials? {
        #if os(iOS)
        read(sharedQuery())
        #else
        nil
        #endif
    }

    private static func write(_ data: Data, query: [String: Any]) -> OSStatus {
        let update: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        var status = SecItemUpdate(query as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var add = query
            add.merge(update) { $1 }
            status = SecItemAdd(add as CFDictionary, nil)
        }
        return status
    }

    private static func read(_ query: [String: Any]) -> ConnectOwnerCredentials? {
        var q = query
        q[kSecReturnData as String] = kCFBooleanTrue
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &item) == errSecSuccess, let data = item as? Data else { return nil }
        return try? JSONDecoder().decode(ConnectOwnerCredentials.self, from: data)
    }

    static func localQuery(_ ownerId: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: KeychainStore.service,
            kSecAttrAccount as String: localAccount(ownerId),
            kSecAttrSynchronizable as String: kCFBooleanFalse as Any,
        ]
    }

    static func sharedQuery() -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: sharedService,
            kSecAttrAccount as String: sharedAccount,
            kSecAttrAccessGroup as String: SharedAccountBridge.accessGroup,
            kSecAttrSynchronizable as String: kCFBooleanFalse as Any,
        ]
    }
}
