import Foundation
import ArcaVoiceCore

/// "오늘 정리" at the top of the wiki: today's meetings, decisions, new tasks
/// and people, built only from what is already on the device.
public struct TodayDigest: Equatable, Sendable {
    public struct Meeting: Equatable, Sendable {
        public var title: String
        public var at: Date
        /// First real line of the summary, or "정리하는 중" while it is processing.
        public var line: String?
    }

    /// One recording, as plain values (so this is testable without SwiftData).
    public struct Entry: Sendable {
        public var title: String
        public var createdAt: Date
        public var summaryMarkdown: String?
        public var decisions: [String]
        public var actionItems: [String]
        public var participants: [String]

        public init(title: String, createdAt: Date, summaryMarkdown: String?,
                    decisions: [String], actionItems: [String], participants: [String]) {
            self.title = title
            self.createdAt = createdAt
            self.summaryMarkdown = summaryMarkdown
            self.decisions = decisions
            self.actionItems = actionItems
            self.participants = participants
        }
    }

    public var meetings: [Meeting]
    public var decisions: [String]
    public var tasks: [String]
    public var people: [String]
    public var isEmpty: Bool { meetings.isEmpty }

    public init(entries: [Entry], now: Date = .now, owner: String = "", calendar: Calendar = .current) {
        let today = entries.filter { calendar.isDate($0.createdAt, inSameDayAs: now) }
            .sorted { $0.createdAt < $1.createdAt }
        meetings = today.map { Meeting(title: $0.title, at: $0.createdAt, line: Self.firstLine($0.summaryMarkdown)) }
        decisions = Self.unique(today.flatMap(\.decisions))
        tasks = Self.unique(today.flatMap(\.actionItems))
        people = Self.unique(today.flatMap(\.participants)).filter {
            !$0.isEmpty && $0.caseInsensitiveCompare(owner) != .orderedSame
        }
    }

    public init(sessions: [RecordingSession], now: Date = .now, owner: String = "", calendar: Calendar = .current) {
        self.init(entries: sessions.map { s in
            Entry(title: s.title, createdAt: s.createdAt, summaryMarkdown: s.note?.summaryMarkdown,
                  decisions: MeetingNoteMarkdown.decodeDecisions(from: s.note?.decisionsJSON),
                  actionItems: MeetingNoteMarkdown.decodeActionItems(from: s.note?.actionItemsJSON),
                  participants: s.participants.map(\.name))
        }, now: now, owner: owner, calendar: calendar)
    }

    /// First line that is prose, with markdown chrome stripped, ≤ 80 chars.
    public static func firstLine(_ markdown: String?) -> String? {
        guard let markdown else { return nil }
        for raw in markdown.split(separator: "\n") {
            var line = raw.trimmingCharacters(in: .whitespaces)
            if line.isEmpty || line.hasPrefix("#") || line.hasPrefix("|") || line.hasPrefix("---") { continue }
            line = line.replacingOccurrences(of: "**", with: "")
                .trimmingCharacters(in: CharacterSet(charactersIn: "-•*> ").union(.whitespaces))
            if line.isEmpty { continue }
            return line.count > 80 ? String(line.prefix(79)) + "…" : line
        }
        return nil
    }

    static func unique(_ items: [String]) -> [String] {
        var seen = Set<String>()
        return items.map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && seen.insert($0.lowercased()).inserted }
    }
}
