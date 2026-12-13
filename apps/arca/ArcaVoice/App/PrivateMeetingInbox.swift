#if os(iOS)
import ArcaVoiceKit
import Foundation
import Observation
import SwiftData

@MainActor @Observable
final class PrivateMeetingInbox {
    static let shared = PrivateMeetingInbox()
    private(set) var updated = UUID()
    private var cursors: [String: Cursor] = [:]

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

    static func root(for session: RecordingSession) -> URL? {
        guard UUID(uuidString: session.directoryName) != nil, session.source == .macMeeting,
              session.locallyAuthoredForSharing != true else { return nil }
        return SessionPaths.directory(for: session.directoryName)
            .appendingPathComponent(".private-meeting-copies", isDirectory: true)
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

    func run(context: ModelContext, pair: Pair, check: () throws -> Void, exchange: Exchange) async throws {
        // Treat drafts independently, even if a large audio transfer is interrupted.
        for kind in [PrivateMeetingCopy.Kind.draftSync, .audioSync] {
            try check()
            do { try await pull(kind, context: context, pair: pair, check: check, exchange: exchange) }
            catch { try check() }
        }
    }

    private func pull(_ kind: PrivateMeetingCopy.Kind, context: ModelContext, pair: Pair,
                      check: () throws -> Void, exchange: Exchange) async throws {
        let cursorKey = pair.owner + "." + pair.host + "." + kind.rawValue
        var after = cursors[cursorKey]
        var scanned = 0
        while scanned < 4 {
            try check()
            var query: [String: Any] = ["op": "list", "kind": kind.rawValue]
            query["after"] = after?.wire
            let page = try await exchange(query)
            guard let rows = page["rows"] as? [[String: Any]], rows.count <= 16 else { throw RelayError.offline }
            for row in rows {
                try check()
                let offer = try JSONDecoder().decode(Offer.self, from: JSONSerialization.data(withJSONObject: row))
                guard PrivateMeetingCopy.valid(revision: offer.revision, kind: kind, assets: offer.files),
                      offer.ticket.utf8.count == 64 else { throw RelayError.offline }
                guard let target = try target(offer.uid, context: context, pair: pair) else { continue }
                try await receive(offer, kind: kind, root: target, check: {
                    try check()
                    guard try self.target(offer.uid, context: context, pair: pair) == target else { throw RelayError.offline }
                }, exchange: exchange)
                // Limit each pass to one copy of each kind.
                return
            }
            guard let next = page["next"] as? [Any], next.count == 2, let created = next[0] as? Int64,
                  let uid = next[1] as? String, UUID(uuidString: uid) != nil else {
                cursors[cursorKey] = nil
                return
            }
            let cursor = Cursor(created: created, uid: uid)
            guard cursor != after else { throw RelayError.offline }
            cursors[cursorKey] = cursor
            after = cursor
            scanned += 1
        }
    }

    private func target(_ uid: UUID, context: ModelContext, pair: Pair) throws -> URL? {
        // Only a ready session already reconciled with this Mac may get a copy.
        // A phone's local recording is not a target, even if it has a similar name.
        let key = AccountDefaults.key("meetingLibrary.v1." + pair.owner + "." + pair.host) + "." + uid.uuidString
        guard UserDefaults.standard.dictionary(forKey: key)?["rev"] is String else { return nil }
        let upper = uid.uuidString
        let lower = upper.lowercased()
        var request = FetchDescriptor<RecordingSession>(predicate: #Predicate<RecordingSession> { $0.directoryName == upper || $0.directoryName == lower })
        request.fetchLimit = 2
        let rows = try context.fetch(request)
        guard rows.count == 1, let session = rows.first, session.state == .ready else { return nil }
        return Self.root(for: session)
    }

    private func receive(_ offer: Offer, kind: PrivateMeetingCopy.Kind, root: URL,
                         check: () throws -> Void, exchange: Exchange) async throws {
        func query(_ operation: String) -> [String: Any] {
            ["op": operation, "kind": kind.rawValue, "meeting": offer.uid.uuidString, "ticket": offer.ticket]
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
                    let reply = try await exchange(request)
                    try Task.checkCancellation()
                    guard reply["offset"] as? Int == offset, let raw = reply["data"] as? String,
                          raw.utf8.count <= 4 * PrivateMeetingCopy.chunkBytes / 3,
                          let chunk = Data(base64Encoded: raw) else { throw RelayError.offline }
                    try copy.append(chunk, file: index, offset: offset)
                }
            }
            let validated = try await exchange(query("validate"))
            guard validated["valid"] as? Bool == true else { throw RelayError.offline }
            try check()
            try copy.install()
            updated = UUID()
        }
        try check()
        var ack = query("ack")
        ack["occupied"] = existing.map { $0.revision != offer.revision } ?? false
        let reply = try await exchange(ack)
        guard reply["received"] as? Bool == true else { throw RelayError.offline }
    }
}
#endif
