import Foundation

/// One row in the app's 알림 sheet: an announcement from us, the one-time
/// shortcut setup prompt, or something the app already tracks locally
/// (a task waiting on you, a finished voice task, a ready meeting note).
public struct ArcaNotice: Identifiable, Equatable, Sendable {
    public enum Kind: String, Sendable { case announcement, shortcut, needsYou, done, notes }

    public let id: String
    public let kind: Kind
    public let title: String
    public let body: String
    public let date: Date
    public var url: URL?

    public init(id: String, kind: Kind, title: String, body: String = "", date: Date, url: URL? = nil) {
        self.id = id
        self.kind = kind
        self.title = title
        self.body = body
        self.date = date
        self.url = url
    }
}

/// The announcement feed and the read rules. Pure, so it unit-tests.
///
/// Posting an announcement = adding an item to `public/app/notices.json` in the
/// heyarca-web repo and pushing to main (see that repo's docs/app-notices.md).
public enum NoticeFeed {
    public static let url = URL(string: "https://heyarca.app/app/notices.json")!

    private struct Wire: Decodable {
        struct Item: Decodable {
            let id: String
            let title: String
            let body: String?
            let date: String
            let url: String?
            let expires: String?
        }
        let notices: [Item]
    }

    /// Feed JSON → announcements. Items with a bad date, an empty id/title, or
    /// an `expires` in the past are dropped; a malformed file yields nothing.
    public static func decode(_ data: Data, now: Date = .now) -> [ArcaNotice] {
        guard let wire = try? JSONDecoder().decode(Wire.self, from: data) else { return [] }
        return wire.notices.compactMap { item in
            guard !item.id.isEmpty, !item.title.isEmpty, let date = parseDate(item.date) else { return nil }
            if let expires = item.expires.flatMap(parseDate), expires <= now { return nil }
            return ArcaNotice(id: "feed:\(item.id)", kind: .announcement, title: item.title,
                              body: item.body ?? "", date: date,
                              url: item.url.flatMap { URL(string: $0) })
        }
    }

    /// "2026-11-07T18:00:00+09:00" or "2026-11-07".
    static func parseDate(_ s: String) -> Date? {
        let full = ISO8601DateFormatter()
        if let d = full.date(from: s) { return d }
        let day = ISO8601DateFormatter()
        day.formatOptions = [.withFullDate]
        return day.date(from: s)
    }

    /// Newest first, one row per id, capped.
    public static func merge(_ lists: [ArcaNotice]..., limit: Int = 40) -> [ArcaNotice] {
        var seen = Set<String>()
        return lists.joined()
            .sorted { $0.date > $1.date }
            .filter { seen.insert($0.id).inserted }
            .prefix(limit).map { $0 }
    }

    /// The shortcut prompt stays unread until the setup is done; everything
    /// else is read once the sheet has been opened after it arrived.
    public static func isUnread(_ notice: ArcaNotice, lastSeen: Date, shortcutDone: Bool) -> Bool {
        notice.kind == .shortcut ? !shortcutDone : notice.date > lastSeen
    }

    public static func hasUnread(_ notices: [ArcaNotice], lastSeen: Date, shortcutDone: Bool) -> Bool {
        notices.contains { isUnread($0, lastSeen: lastSeen, shortcutDone: shortcutDone) }
    }
}
