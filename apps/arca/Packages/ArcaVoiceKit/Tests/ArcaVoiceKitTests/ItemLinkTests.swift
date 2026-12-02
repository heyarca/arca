import Foundation
import Testing
@testable import ArcaVoiceCore
@testable import Store

/// Item deep links: https://link.heyarca.app/t/<kind>/<id> and arca://t/<kind>/<id>.
struct ItemLinkTests {
    private let ids = ["48E592C0-C266-40FC-A010-CD2C19EB5B13", "window-2026-12-02",
                       "iphone-local-3F1C", "legacy", "a_b.c"]

    @Test func buildsAndParsesEveryKindInBothSchemes() throws {
        for kind in ItemLink.Kind.allCases {
            for id in ids {
                let link = try #require(ItemLink(kind: kind, id: id))
                #expect(link.universalURL.absoluteString == "https://link.heyarca.app/t/\(kind.rawValue)/\(id)")
                #expect(link.appURL().absoluteString == "arca://t/\(kind.rawValue)/\(id)")
                #expect(ItemLink(url: link.universalURL) == link)
                #expect(ItemLink(url: link.appURL()) == link)
                #expect(ItemLink(url: link.appURL(scheme: "arca-test")) == link)
                #expect(ItemLink(url: link.appURL(scheme: "arca-beta")) == link)
            }
        }
    }

    @Test func linksCarryNoContent() throws {
        let link = try #require(ItemLink(kind: .note, id: "A9F937EC-32A7-416E-9AFF-3C8E91DB5638"))
        #expect(link.universalURL.query == nil)
        #expect(link.universalURL.fragment == nil)
        #expect(link.universalURL.pathComponents == ["/", "t", "note", "A9F937EC-32A7-416E-9AFF-3C8E91DB5638"])
    }

    @Test func caseInsensitiveSchemeAndHost() {
        #expect(ItemLink(url: URL(string: "HTTPS://Link.HeyArca.app/t/task/x1")!)?.id == "x1")
        #expect(ItemLink(url: URL(string: "ARCA://t/task/x1")!)?.kind == .task)
    }

    @Test(arguments: [
        // empty / bad ids
        "https://link.heyarca.app/t/thread/",
        "https://link.heyarca.app/t/thread",
        "https://link.heyarca.app/t//abc",
        "arca://t/thread/",
        "arca://t/task",
        "arca://t/",
        "arca://t",
        "arca://t/note/..",
        "arca://t/note/.",
        "arca://t/note/a%2Fb",
        "arca://t/note/a%20b",
        "arca://t/note/%E2%9C%93",
        "https://link.heyarca.app/t/note/\(String(repeating: "a", count: 129))",
        // extra or missing path segments
        "https://link.heyarca.app/t/thread/abc/extra",
        "https://link.heyarca.app/t/thread/abc/",
        "https://link.heyarca.app//t/thread/abc",
        "https://link.heyarca.app/x/thread/abc",
        "https://link.heyarca.app/thread/abc",
        "arca://t/thread/abc/extra",
        "arca://t//thread/abc",
        // unknown kind, wrong host/scheme/port
        "arca://t/meeting/abc",
        "arca://t/Thread/abc",
        "https://evil.example/t/thread/abc",
        "https://link.heyarca.app.evil.example/t/thread/abc",
        "http://link.heyarca.app/t/thread/abc",
        "https://link.heyarca.app:8443/t/thread/abc",
        "https://u@link.heyarca.app/t/thread/abc",
        "ring://t/thread/abc",
        "arca://x/thread/abc",
        // existing app URLs keep their own handlers
        "arca://record", "arca://stop", "arca://linked?email=a@b.c", "arca://talk",
        "arca://browse?task=hi", "arca://context", "arca://home",
        "arca://sync-pair?repo=min/arca-sync",
    ])
    func rejects(_ raw: String) throws {
        let url = try #require(URL(string: raw))
        #expect(ItemLink(url: url) == nil, "accepted \(raw)")
    }

    @Test func validIDBoundary() {
        #expect(ItemLink(kind: .task, id: String(repeating: "a", count: 128)) != nil)
        #expect(ItemLink(kind: .task, id: "") == nil)
        #expect(ItemLink(kind: .task, id: "a/b") == nil)
        #expect(ItemLink(kind: .task, id: "a b") == nil)
        #expect(ItemLink(kind: .task, id: "한글") == nil)
    }

    /// The pairing handler runs first and must see exactly what it saw before:
    /// pairing links still pair, item links never look like pairing links.
    @Test func pairingUntouched() throws {
        for scheme in ["arca", "arca-test"] {
            let pairing = try #require(SyncPairing.url(repo: "min/arca-sync", scheme: scheme))
            #expect(SyncPairing.repository(from: pairing) == "min/arca-sync")
            #expect(ItemLink(url: pairing) == nil)
        }
        for kind in ItemLink.Kind.allCases {
            let link = try #require(ItemLink(kind: kind, id: "abc"))
            #expect(SyncPairing.repository(from: link.appURL()) == nil)
            #expect(SyncPairing.repository(from: link.universalURL) == nil)
        }
    }

    @Test func queueHoldsUntilReadyAndHandsOutOnce() throws {
        var queue = ItemLinkQueue()
        let first = try #require(ItemLink(kind: .thread, id: "one"))
        let second = try #require(ItemLink(kind: .task, id: "two"))
        #expect(queue.take(ready: true) == nil)
        queue.enqueue(first)
        #expect(queue.take(ready: false) == nil)
        #expect(queue.pending == first)
        queue.enqueue(second)
        #expect(queue.take(ready: false) == nil)
        #expect(queue.take(ready: true) == second)
        #expect(queue.take(ready: true) == nil)
    }
}
