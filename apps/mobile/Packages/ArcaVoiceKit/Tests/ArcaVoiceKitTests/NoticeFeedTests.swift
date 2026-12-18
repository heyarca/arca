import Testing
import Foundation
@testable import ArcaVoiceCore

/// The 알림 bell: announcement feed parsing and the unread rules.
struct NoticeFeedTests {
    private let now = ISO8601DateFormatter().date(from: "2026-11-07T12:00:00Z")!

    @Test func decodesFeedAndDropsBadOrExpiredItems() {
        let json = """
        {"notices": [
          {"id": "a", "title": "새 기능", "body": "본문", "date": "2026-11-07T18:00:00+09:00", "url": "https://heyarca.app/shortcut"},
          {"id": "b", "title": "날짜만", "date": "2026-11-06"},
          {"id": "c", "title": "지난 공지", "date": "2026-11-01", "expires": "2026-11-05"},
          {"id": "d", "title": "날짜 깨짐", "date": "어제"},
          {"id": "", "title": "아이디 없음", "date": "2026-11-06"},
          {"id": "e", "title": "", "date": "2026-11-06"}
        ]}
        """
        let notices = NoticeFeed.decode(Data(json.utf8), now: now)
        #expect(notices.map(\.id) == ["feed:a", "feed:b"])
        #expect(notices[0].kind == .announcement)
        #expect(notices[0].body == "본문")
        #expect(notices[0].url?.absoluteString == "https://heyarca.app/shortcut")
        #expect(notices[1].body == "")
        #expect(notices[1].url == nil)
    }

    @Test func malformedFeedYieldsNothing() {
        #expect(NoticeFeed.decode(Data("not json".utf8)).isEmpty)
        #expect(NoticeFeed.decode(Data("[]".utf8)).isEmpty)
        #expect(NoticeFeed.decode(Data(#"{"notices": []}"#.utf8)).isEmpty)
    }

    @Test func mergeSortsNewestFirstDedupesAndCaps() {
        let a = ArcaNotice(id: "x", kind: .done, title: "old", date: now.addingTimeInterval(-60))
        let b = ArcaNotice(id: "y", kind: .needsYou, title: "new", date: now)
        let dup = ArcaNotice(id: "x", kind: .done, title: "older dup", date: now.addingTimeInterval(-120))
        let merged = NoticeFeed.merge([a, dup], [b])
        #expect(merged.map(\.title) == ["new", "old"])
        #expect(NoticeFeed.merge([a, b], limit: 1).map(\.id) == ["y"])
    }

    @Test func shortcutStaysUnreadUntilDoneOthersUntilSeen() {
        let shortcut = ArcaNotice(id: "shortcut", kind: .shortcut, title: "단축어", date: now.addingTimeInterval(-3600))
        let news = ArcaNotice(id: "feed:a", kind: .announcement, title: "소식", date: now)

        // Opened the sheet after both arrived: only the shortcut is still unread.
        let seenLater = now.addingTimeInterval(10)
        #expect(NoticeFeed.isUnread(shortcut, lastSeen: seenLater, shortcutDone: false))
        #expect(!NoticeFeed.isUnread(news, lastSeen: seenLater, shortcutDone: false))
        #expect(NoticeFeed.hasUnread([shortcut, news], lastSeen: seenLater, shortcutDone: false))
        #expect(!NoticeFeed.hasUnread([shortcut, news], lastSeen: seenLater, shortcutDone: true))

        // Never opened: the announcement is unread too.
        #expect(NoticeFeed.isUnread(news, lastSeen: .distantPast, shortcutDone: true))
    }
}
