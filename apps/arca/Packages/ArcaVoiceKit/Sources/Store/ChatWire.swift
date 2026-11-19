import CryptoKit
import Foundation
import SwiftData

/// Wire format for relaying one conversation between devices.
///
/// Chat was the most glaring hole in "it's the same app": a conversation held on
/// the Mac simply did not exist on the phone, even though tasks and transcripts
/// had been syncing for weeks.
///
/// Two deliberate omissions:
///
/// - **Images stay home.** A turn can carry a full screenshot; shipping those
///   through a git-backed relay would bloat it fast, for the same reason meeting
///   audio never leaves the device that recorded it. The wire records only that
///   an image *was* there, so the other device can say so rather than silently
///   showing a turn with the subject missing.
/// - **No new identity column.** `ChatLogEntry` has no uid, and adding one would
///   mean a schema migration on a store holding the user's real history. Role
///   plus timestamp and content identify turns without changing the database.
///   Older relay clients rounded ISO-8601 dates to whole seconds; the additive
///   millisecond field preserves precision for new clients.
public struct ChatWire: Codable, Sendable, Equatable {
    public struct Turn: Codable, Sendable, Equatable {
        public var role: String
        public var text: String
        public var createdAt: Date
        public var hadImage: Bool

        public init(role: String, text: String, createdAt: Date, hadImage: Bool) {
            self.role = role
            self.text = text
            self.createdAt = createdAt
            self.hadImage = hadImage
        }

        enum CodingKeys: String, CodingKey { case role, text, createdAt, hadImage, timestampMillis }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            role = try c.decode(String.self, forKey: .role)
            text = try c.decode(String.self, forKey: .text)
            hadImage = try c.decode(Bool.self, forKey: .hadImage)
            if let millis = try c.decodeIfPresent(Int64.self, forKey: .timestampMillis) {
                let date = Date(timeIntervalSince1970: Double(millis) / 1000)
                guard date >= .distantPast, date <= .distantFuture else {
                    throw DecodingError.dataCorruptedError(forKey: .timestampMillis, in: c, debugDescription: "Turn date out of range")
                }
                createdAt = date
            } else {
                createdAt = try c.decode(Date.self, forKey: .createdAt)
            }
        }

        public func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(role, forKey: .role)
            try c.encode(text, forKey: .text)
            try c.encode(hadImage, forKey: .hadImage)
            try c.encode(createdAt, forKey: .createdAt)
            try c.encode(millis, forKey: .timestampMillis)
        }

        fileprivate var millis: Int64 { Int64((createdAt.timeIntervalSince1970 * 1000).rounded()) }

        fileprivate var sortKey: (Int64, Int, String, String, Int) {
            (millis, role == "user" ? 0 : 1, role, text, hadImage ? 1 : 0)
        }

        fileprivate func combined(with other: Self) -> Self {
            var turn = millis % 1000 == 0 ? other : self
            turn.hadImage = hadImage || other.hadImage
            return turn
        }

        fileprivate var matchBucket: MatchBucket {
            MatchBucket(role: role, text: text, second: Int64((Double(millis) / 1000).rounded(.down)))
        }

        fileprivate init(_ entry: ChatLogEntry) {
            let imagePlaceholder = entry.imageData == nil && entry.text == ChatWire.remoteImagePlaceholder
            self.init(role: entry.roleRaw, text: imagePlaceholder ? "" : entry.text, createdAt: entry.createdAt,
                      hadImage: entry.imageData != nil || imagePlaceholder)
        }
    }

    fileprivate struct MatchBucket: Hashable {
        let role: String
        let text: String
        let second: Int64
    }

    private static let remoteImagePlaceholder = "(이미지는 원래 기기에 있어요)"

    public var conversationId: String
    public var projectName: String?
    public var updatedAt: Date
    public var turns: [Turn]

    public init(conversationId: String, projectName: String?, updatedAt: Date, turns: [Turn]) {
        self.conversationId = conversationId
        self.projectName = projectName
        self.updatedAt = updatedAt
        self.turns = turns
    }

    /// Builds a wire from the local rows of one conversation.
    public init(conversationId: String, entries: [ChatLogEntry]) {
        let ordered = entries.sorted { $0.createdAt < $1.createdAt }
        self.conversationId = conversationId
        self.projectName = ordered.compactMap(\.projectName).first { !$0.isEmpty }
        self.updatedAt = ordered.last?.createdAt ?? .distantPast
        turns = ordered.map(Turn.init).sorted { $0.sortKey < $1.sortKey }
    }

    /// Inserts new remote turns without rewriting a legacy stored row.
    @discardableResult
    public func merge(into existing: [ChatLogEntry], context: ModelContext) -> Int {
        let missing = reconcile(with: existing.map(Turn.init)).missingLocally
        for turn in missing {
            context.insert(ChatLogEntry(
                role: turn.role,
                text: turn.hadImage && turn.text.isEmpty ? Self.remoteImagePlaceholder : turn.text,
                conversationId: conversationId,
                projectName: projectName,
                imageData: nil,
                createdAt: turn.createdAt))
        }
        return missing.count
    }

    /// Builds the next outgoing wire from this verified remote revision and
    /// the local snapshot. The stored rows alone cannot recover remote image
    /// markers or the precise timestamp matched to a legacy row.
    public func includingLocal(_ local: Self) -> Self {
        Self(conversationId: conversationId, projectName: projectName ?? local.projectName,
             updatedAt: max(updatedAt, local.updatedAt), turns: reconcile(with: local.turns).combined)
    }

    private func reconcile(with localTurns: [Turn]) -> (combined: [Turn], missingLocally: [Turn]) {
        var local = Dictionary(grouping: localTurns.sorted { $0.sortKey < $1.sortKey }, by: \.matchBucket)
        let remote = Dictionary(grouping: turns.sorted { $0.sortKey < $1.sortKey }, by: \.matchBucket)
        var combined: [Turn] = []
        var missing: [Turn] = []
        for (bucket, remoteTurns) in remote {
            var unmatchedLocal = local.removeValue(forKey: bucket) ?? []
            var unmatchedRemote: [Turn] = []
            for turn in remoteTurns {
                if let index = unmatchedLocal.firstIndex(where: { $0.millis == turn.millis }) {
                    combined.append(turn.combined(with: unmatchedLocal.remove(at: index)))
                } else {
                    unmatchedRemote.append(turn)
                }
            }
            if unmatchedRemote.count == 1, unmatchedLocal.count == 1,
               let incoming = unmatchedRemote.first, let existing = unmatchedLocal.first,
               incoming.millis % 1000 == 0 || existing.millis % 1000 == 0 {
                // Collapse a unique whole-second legacy match. If more than
                // one candidate remains on either side, keep every turn.
                combined.append(incoming.combined(with: existing))
            } else {
                combined.append(contentsOf: unmatchedLocal)
                combined.append(contentsOf: unmatchedRemote)
                missing.append(contentsOf: unmatchedRemote)
            }
        }
        combined.append(contentsOf: local.values.joined())
        return (combined.sorted { $0.sortKey < $1.sortKey }, missing.sorted { $0.sortKey < $1.sortKey })
    }

    /// Includes content as well as identity (notably legacy project changes).
    public var fingerprint: String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        encoder.dateEncodingStrategy = .iso8601
        let data = (try? encoder.encode(self)) ?? Data()
        return SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
}
