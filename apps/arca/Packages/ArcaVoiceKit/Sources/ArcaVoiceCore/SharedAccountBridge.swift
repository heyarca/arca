import Foundation
import Security

/// Hands this install's ARCA Cloud device token to ARCA Connect
/// (`app.heyarca.connect`, same Apple team) so the connect app writes people
/// into the same ARCA account with no second sign-in (docs/ARCA-PEOPLE.md §3).
///
/// The device token lives in one Keychain item in the shared access group
/// `Q85V836Q45.app.heyarca.shared`. The only other item there is the relay
/// owner token of an ARCA Connect card created in this app (`ConnectOwnerStore`,
/// account `connect-owner`). Every other secret (BYOK keys, GitHub token)
/// stays in the app's own default group, because the entitlement lists the
/// app's own group FIRST — the first entry is where items without an explicit
/// group land.
///
/// The token is what `ArcaCloudAccount` already shows the user as a link
/// code; sharing it with a second app of the same team gives that app the
/// same brain owner and nothing more. iOS only: ARCA Connect is iOS only, and
/// macOS shared groups need a provisioning profile the Mac builds don't carry.
public enum SharedAccountBridge {
    public static let accessGroup = "Q85V836Q45.app.heyarca.shared"
    static let service = "app.heyarca.shared"
    static let account = "arca-device-token"

    /// Publishes `token` for the connect app. Called whenever the ARCA app
    /// mints or loads its token for the current account. No-op off iOS.
    public static func publish(_ token: String) {
        #if os(iOS)
        guard ArcaCloudAccount.isWellFormed(token), let data = token.data(using: .utf8) else { return }
        let update: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlock,
        ]
        var status = SecItemUpdate(query() as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var add = query()
            add[kSecValueData as String] = data
            add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
            status = SecItemAdd(add as CFDictionary, nil)
        }
        // A failure (an unsigned dev build has no entitlement and gets
        // errSecMissingEntitlement) is fine: the connect app mints its own
        // token and links through the web like any other device.
        _ = status
        #endif
    }

    /// The token the ARCA app published, if any.
    public static func read() -> String? {
        #if os(iOS)
        var q = query()
        q[kSecReturnData as String] = kCFBooleanTrue
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &item) == errSecSuccess,
              let data = item as? Data, let token = String(data: data, encoding: .utf8),
              ArcaCloudAccount.isWellFormed(token) else { return nil }
        return token
        #else
        return nil
        #endif
    }

    /// Withdraws the shared token, but only when it is `token` — forgetting
    /// one account's identity must not unlink a different one.
    public static func withdraw(ifMatching token: String) {
        #if os(iOS)
        guard read() == token else { return }
        SecItemDelete(query() as CFDictionary)
        #endif
    }

    static func query() -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecAttrAccessGroup as String: accessGroup,
        ]
    }
}
