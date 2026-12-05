#if os(iOS)
import ArcaVoiceKit
import CryptoKit
import Foundation
import SwiftData

@MainActor
enum ChatLibrarySync {
    private enum SyncError: Error { case invalidPage, identityChanged }
    private static let chunk = 24 * 1024

    /// Each pass rescans both stores by stable ID. Lost acknowledgments and
    /// process restarts replay persisted records without creating new turns.
    static func run(context: ModelContext, exchange: @MainActor ([String: Any]) async throws -> [String: Any]) async throws {
        let account = AccountStore.currentAccountId()
        guard account == ArcaVoiceApp.activeAccountId else { throw SyncError.identityChanged }
        // Isolate sync saves from unsaved edits in the foreground context.
        let store = ModelContext(context.container)
        let stored = try store.fetch(FetchDescriptor<ChatLogEntry>())
        var threadIDs: [String: String] = [:]
        for row in stored {
            if let id = row.libraryThreadID { threadIDs[row.conversationId] = id }
        }
        var byThread: [String: String] = [:]
        var byID: [String: ChatLogEntry] = [:]
        var outgoing: [ChatLogEntry] = []
        for row in stored {
            guard PhoneChatStorage.isLocal(row.conversationId) || row.libraryThreadID != nil else { continue }
            let thread = threadIDs[row.conversationId] ?? SHA256.hash(data: Data(row.conversationId.utf8)).map { String(format: "%02x", $0) }.joined()
            row.libraryThreadID = thread
            if row.libraryMessageID == nil { row.libraryMessageID = "p:" + UUID().uuidString }
            guard let id = row.libraryMessageID else { throw SyncError.invalidPage }
            byThread[thread] = row.conversationId
            byID[thread + "/" + id] = row
            if id.hasPrefix("p:") { outgoing.append(row) }
        }
        try store.save()
        let format = ISO8601DateFormatter()
        format.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        var cursor: [String: Any]?
        var receiving = true
        var partial = Data()
        var partialKey: String?
        var position = 0
        var offset = 0
        var contents = Data()
        while receiving || position < outgoing.count {
            try Task.checkCancellation()
            guard AccountStore.currentAccountId() == account else { throw SyncError.identityChanged }
            var request: [String: Any] = [:]
            if let cursor { request["cursor"] = cursor }
            if position < outgoing.count {
                let row = outgoing[position]
                if offset == 0 { contents = Data(row.text.utf8) }
                let end = min(offset + chunk, contents.count)
                request["part"] = ["thread": row.libraryThreadID!, "id": String(row.libraryMessageID!.dropFirst(2)),
                                   "role": row.roleRaw, "at": format.string(from: row.createdAt),
                                   "offset": offset, "bytes": contents[offset..<end].base64EncodedString(),
                                   "last": end == contents.count] as [String: Any]
                offset = end
                if end == contents.count { position += 1; offset = 0 }
            }
            let response = try await exchange(request)
            guard AccountStore.currentAccountId() == account else { throw SyncError.identityChanged }
            guard let part = response["part"] as? [String: Any] else {
                guard response.isEmpty, partialKey == nil else { throw SyncError.invalidPage }
                receiving = false
                continue
            }
            guard let next = response["cursor"] as? [String: Any],
                  let thread = part["thread"] as? String, let id = part["id"] as? String,
                  let role = part["role"] as? String, let date = part["at"] as? String,
                  let at = format.date(from: date) ?? ISO8601DateFormatter().date(from: date),
                  let start = part["offset"] as? Int, let last = part["last"] as? Bool,
                  let encoded = part["bytes"] as? String, let bytes = Data(base64Encoded: encoded),
                  start == partial.count, next["thread"] as? String == thread, next["id"] as? String == id,
                  next["offset"] as? Int == (last ? 0 : start + bytes.count),
                  cursor.map({ !NSDictionary(dictionary: $0).isEqual(to: next) }) ?? true else { throw SyncError.invalidPage }
            let key = thread + "/" + id
            guard partialKey == nil || partialKey == key else { throw SyncError.invalidPage }
            cursor = next
            receiving = true
            partialKey = key
            partial.append(bytes)
            if last {
                guard let text = String(data: partial, encoding: .utf8) else { throw SyncError.invalidPage }
                let conversation = byThread[thread] ?? "iphone-local-mac-" + thread
                let row = byID[key] ?? ChatLogEntry(role: role, text: text, conversationId: conversation, createdAt: at)
                if byID[key] == nil {
                    row.libraryThreadID = thread
                    row.libraryMessageID = id
                    store.insert(row)
                    byID[key] = row
                    byThread[thread] = conversation
                } else if id.hasPrefix("m:") { row.text = text }
                try store.save()
                partial.removeAll(keepingCapacity: false)
                partialKey = nil
            }
        }
    }
}
#endif
