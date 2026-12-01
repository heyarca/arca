import Foundation

enum PhoneChatStorage {
    private static let localPrefix = "iphone-local-"
    static let queuedRole = "user.queuedForMac"

    static func makeID() -> String { localPrefix + UUID().uuidString }

    static func isLocal(_ conversationID: String) -> Bool {
        conversationID.hasPrefix(localPrefix)
    }

    static func isUserRole(_ role: String) -> Bool {
        role == "user" || role == queuedRole
    }
}
