import Foundation

enum PhoneChatStorage {
    private static let localPrefix = "iphone-local-"
    static let queuedRole = "user.queuedForMac"

    static func makeID() -> String { localPrefix + UUID().uuidString }
    /// The one ongoing conversation with Arca the Chat tab lands on.
    static let mainID = localPrefix + "main"

    static func isLocal(_ conversationID: String) -> Bool {
        conversationID.hasPrefix(localPrefix)
    }

    static func isUserRole(_ role: String) -> Bool {
        role == "user" || role == queuedRole
    }
}
