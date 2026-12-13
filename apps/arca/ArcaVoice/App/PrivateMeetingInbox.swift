import ArcaVoiceKit
import Foundation
import Observation
import SwiftData

@MainActor @Observable
final class PrivateMeetingInbox {
    static let shared = PrivateMeetingInbox()
    private(set) var updated = UUID()
    private var cursors: [String: Cursor] = [:]
    private var reapedRoots: Set<URL> = []
    private enum TransferError: Error { case unavailable }

    struct Pair: Codable, Equatable, Identifiable {
        let owner: String
        let host: String
        let phone: String
        var id: String { host }
    }

    private static let key = "privateMeetingPairs.v1"

    static var pairs: [Pair] {
        guard let raw = AccountDefaults.string(key),
              let pairs = try? JSONDecoder().decode([Pair].self, from: Data(raw.utf8)) else { return [] }
        return pairs
    }

    static func savePairs(_ pairs: [Pair]) throws {
        AccountDefaults.set(String(decoding: try JSONEncoder().encode(pairs), as: UTF8.self), for: key)
    }

    static func device(_ credential: String) -> String? {
        let parts = credential.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 3, parts[0] == "d1", validID(String(parts[1])) else { return nil }
        return String(parts[1])
    }

    static func validID(_ text: String) -> Bool {
        (1...128).contains(text.utf8.count) && text.utf8.allSatisfy {
            (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || $0 == 45 || $0 == 95
        }
    }

    static func parsePairingCode(_ input: String) -> (host: String, code: String)? {
        let code = input.trimmingCharacters(in: .whitespacesAndNewlines)
        let fields = code.split(separator: ".", omittingEmptySubsequences: false)
        guard fields.count == 2, validID(String(fields[0])), fields[1].utf8.count == 32,
              fields[1].utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }) else { return nil }
        return (String(fields[0]), code)
    }

    static func root(for session: RecordingSession, sessions: URL) -> URL? {
        guard !session.isDeleted, session.state == .ready, UUID(uuidString: session.directoryName) != nil,
              session.meetingLibraryOriginHost != nil,
              session.locallyAuthoredForSharing == false else { return nil }
        return sessions.appendingPathComponent(session.directoryName, isDirectory: true)
            .appendingPathComponent(PrivateMeetingCopy.rootName, isDirectory: true)
    }

    private struct Offer: Decodable {
        let uid: UUID
        let revision: String
        let ticket: String
        let files: [PrivateMeetingCopy.Asset]
    }

    private struct Cursor: Equatable {
        let created: Int64
        let uid: String
        var wire: [Any] { [created, uid] }
    }

    typealias Exchange = @MainActor ([String: Any]) async throws -> [String: Any]

    // The caller replaces a failed socket before the next exchange.
    func run(context: ModelContext, pair: Pair, sessions: URL, accountID: String, defaults: UserDefaults = .standard,
             check: () throws -> Void, exchange: Exchange) async throws {
        try check()
        if !reapedRoots.contains(sessions) {
            try PrivateMeetingCopy.reapAbandoned(inSessionsAt: sessions)
            reapedRoots.insert(sessions)
        }
        let scope = AccountDefaults.key("meetingLibrary.v1." + pair.owner + "." + pair.host, accountId: accountID)
        func target(_ uid: UUID) throws -> URL? {
            try self.target(uid, context: context, pair: pair, sessions: sessions, scope: scope, defaults: defaults)
        }
        // Treat drafts independently, even if a large audio transfer is interrupted.
        for kind in [PrivateMeetingCopy.Kind.draftSync, .audioSync] {
            try check()
            do { try await pull(kind, pair: pair, target: target, check: check, exchange: exchange) }
            catch { try check() }
        }
    }

    private func pull(_ kind: PrivateMeetingCopy.Kind, pair: Pair, target: (UUID) throws -> URL?,
                      check: () throws -> Void, exchange: Exchange) async throws {
        let cursorKey = pair.owner + "." + pair.host + "." + pair.phone + "." + kind.rawValue
        var after = cursors[cursorKey]
        var scanned = 0
        while scanned < 4 {
            try check()
            var query: [String: Any] = ["op": "list", "kind": kind.rawValue]
            query["after"] = after?.wire
            let page = try await retrying(query, check: check, exchange: exchange)
            guard let rows = page["rows"] as? [[String: Any]], rows.count <= 16 else { throw TransferError.unavailable }
            for row in rows {
                try check()
                do {
                    let offer = try JSONDecoder().decode(Offer.self, from: JSONSerialization.data(withJSONObject: row))
                    guard PrivateMeetingCopy.valid(revision: offer.revision, kind: kind, assets: offer.files),
                          offer.ticket.utf8.count == 64,
                          let root = try target(offer.uid) else { continue }
                    try await receive(offer, kind: kind, root: root, check: {
                        try check()
                        guard try target(offer.uid) == root else {
                            throw TransferError.unavailable
                        }
                    }, exchange: exchange)
                    // Limit each pass to one completed copy of each kind.
                    return
                } catch {
                    // A stale offer or failed copy must not block the rest of the page.
                    try check()
                }
            }
            guard let next = page["next"] as? [Any], next.count == 2, let created = next[0] as? Int64,
                  let uid = next[1] as? String, UUID(uuidString: uid) != nil else {
                cursors[cursorKey] = nil
                return
            }
            let cursor = Cursor(created: created, uid: uid)
            guard cursor != after else { throw TransferError.unavailable }
            cursors[cursorKey] = cursor
            after = cursor
            scanned += 1
        }
    }

    private func target(_ uid: UUID, context: ModelContext, pair: Pair, sessions: URL, scope: String,
                        defaults: UserDefaults) throws -> URL? {
        // Only a ready session already reconciled with this Mac may get a copy.
        // A phone's local recording is not a target, even if it has a similar name.
        let key = scope + "." + uid.uuidString
        guard defaults.dictionary(forKey: key)?["rev"] is String else { return nil }
        let upper = uid.uuidString
        let lower = upper.lowercased()
        var request = FetchDescriptor<RecordingSession>(predicate: #Predicate<RecordingSession> { $0.directoryName == upper || $0.directoryName == lower })
        request.fetchLimit = 2
        let rows = try context.fetch(request)
        guard rows.count == 1, let session = rows.first, session.meetingLibraryOriginHost == pair.host else { return nil }
        return Self.root(for: session, sessions: sessions)
    }

    private func retrying(_ body: [String: Any], check: () throws -> Void, exchange: Exchange) async throws -> [String: Any] {
        try check()
        do { return try await exchange(body) }
        catch {
            try check()
            return try await exchange(body)
        }
    }

    private func receive(_ offer: Offer, kind: PrivateMeetingCopy.Kind, root: URL,
                         check: () throws -> Void, exchange: Exchange) async throws {
        func query(_ operation: String) -> [String: Any] {
            ["op": operation, "kind": kind.rawValue, "meeting": offer.uid.uuidString, "ticket": offer.ticket]
        }
        func validate() async throws {
            let reply = try await retrying(query("validate"), check: check, exchange: exchange)
            guard reply["valid"] as? Bool == true else { throw TransferError.unavailable }
            try check()
        }
        try check()
        let existing = PrivateMeetingCopy.installed(root: root, kind: kind)
        if existing == nil {
            let copy = try PrivateMeetingCopy(root: root, kind: kind, revision: offer.revision, assets: offer.files)
            for (index, asset) in offer.files.enumerated() {
                for offset in stride(from: 0, to: asset.size, by: PrivateMeetingCopy.chunkBytes) {
                    var request = query("get")
                    request["file"] = index
                    request["offset"] = offset
                    let reply: [String: Any]
                    do { reply = try await exchange(request) }
                    catch {
                        // A new socket must reauthorize the same ticket before it can continue
                        // at this offset. An expired grant or changed source discards staging.
                        try await validate()
                        reply = try await exchange(request)
                    }
                    try check()
                    guard reply["offset"] as? Int == offset, let raw = reply["data"] as? String,
                          raw.utf8.count <= 4 * PrivateMeetingCopy.chunkBytes / 3,
                          let chunk = Data(base64Encoded: raw) else { throw TransferError.unavailable }
                    try copy.append(chunk, file: index, offset: offset)
                }
            }
            try await validate()
            try copy.install()
            updated = UUID()
        }
        try check()
        var ack = query("ack")
        ack["occupied"] = existing.map { $0.revision != offer.revision } ?? false
        let reply = try await retrying(ack, check: check, exchange: exchange)
        guard reply["received"] as? Bool == true else { throw TransferError.unavailable }
    }
}
