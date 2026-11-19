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
                createdAt = Date(timeIntervalSince1970: Double(millis) / 1000)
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
        turns = ordered.map(Turn.init).sorted {
            ($0.millis, $0.role == "user" ? 0 : 1, $0.text) < ($1.millis, $1.role == "user" ? 0 : 1, $1.text)
        }
    }

    /// Inserts turns this device has never seen. Union rather than replace: each
    /// side may hold turns the other doesn't, and a conversation continued on two
    /// devices should end up with both halves rather than whichever synced last.
    ///
    /// Returns the number of turns actually added.
    @discardableResult
    public func merge(into existing: [ChatLogEntry], context: ModelContext) -> Int {
        let local = Dictionary(grouping: existing.map(Turn.init), by: \.matchBucket)
        let remote = Dictionary(grouping: turns, by: \.matchBucket)

        var added = 0
        for (bucket, incoming) in remote {
            var existingTimes = (local[bucket] ?? []).map(\.millis)
            var unmatched: [Turn] = []
            // Match exact timestamps first, then one-to-one legacy matches.
            for turn in incoming {
                if let exact = existingTimes.firstIndex(of: turn.millis) {
                    existingTimes.remove(at: exact)
                } else {
                    unmatched.append(turn)
                }
            }
            for turn in unmatched {
                if let legacy = existingTimes.firstIndex(where: { $0 % 1000 == 0 || turn.millis % 1000 == 0 }) {
                    existingTimes.remove(at: legacy)
                    continue
                }
                context.insert(ChatLogEntry(
                    role: turn.role,
                    // Marked so a screenshot that stayed on the original device
                    // is not mistaken for an empty prompt.
                    text: turn.hadImage && turn.text.isEmpty ? Self.remoteImagePlaceholder : turn.text,
                    conversationId: conversationId,
                    projectName: projectName,
                    imageData: nil,
                    createdAt: turn.createdAt))
                added += 1
            }
        }

        // A project assigned on one device should show up on the other.
        if let projectName, !projectName.isEmpty {
            for entry in existing where entry.projectName?.isEmpty ?? true {
                entry.projectName = projectName
            }
        }
        return added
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
