import XCTest

@MainActor
final class PhoneMacLinkTests: XCTestCase {
    private func defaults() -> UserDefaults {
        let name = "PhoneMacLinkTests.\(UUID().uuidString)"
        let d = UserDefaults(suiteName: name)!
        d.removePersistentDomain(forName: name)
        return d
    }

    struct Offline: Error {}

    func testOutboxKeepsOrderAcrossRestartsAndOnlyDropsAcceptedMessages() async {
        let d = defaults()
        let queue = PhoneOutboxQueue(defaults: d)
        XCTAssertNil(queue.enqueue("   ", thread: "t1"), "blank text never queues")
        queue.enqueue("첫 번째", thread: "t1")
        queue.enqueue("두 번째", thread: "t1")
        queue.enqueue("새 작업 시작해 줘", thread: nil)
        // A relaunch reads the same queue.
        let reopened = PhoneOutboxQueue(defaults: d)
        XCTAssertEqual(reopened.items.map(\.text), ["첫 번째", "두 번째", "새 작업 시작해 줘"])
        XCTAssertEqual(reopened.box.waiting(in: "t1").count, 2)

        // The Mac takes the first message, then drops off: the rest wait, in order.
        var sent: [String] = []
        let n = await reopened.flush(create: { _ in XCTFail("not reached"); return "" }, send: { item, thread in
            if sent.count == 1 { throw Offline() }
            sent.append("\(thread):\(item.text)")
        })
        XCTAssertEqual(n, 1)
        XCTAssertEqual(sent, ["t1:첫 번째"])
        XCTAssertEqual(PhoneOutboxQueue(defaults: d).items.map(\.text), ["두 번째", "새 작업 시작해 줘"])

        // Back online: a queued message without a thread gets its own new thread first.
        var created: [String] = []
        let ids = reopened.items.map(\.id)
        var sentIDs: [String] = []
        let rest = await reopened.flush(create: { title in created.append(title); return "new-thread" }, send: { item, thread in
            sent.append("\(thread):\(item.text)")
            sentIDs.append(item.id)
        })
        XCTAssertEqual(rest, 2)
        XCTAssertEqual(created, ["새 작업 시작해 줘"])
        XCTAssertEqual(sent, ["t1:첫 번째", "t1:두 번째", "new-thread:새 작업 시작해 줘"])
        XCTAssertEqual(sentIDs, ids, "the outbox id is the message id the Mac deduplicates by")
        XCTAssertTrue(PhoneOutboxQueue(defaults: d).items.isEmpty)
    }

    func testAThreadCreatedBeforeAFailedSendIsReusedOnRetry() async {
        let queue = PhoneOutboxQueue(defaults: defaults())
        queue.enqueue("배포 확인해 줘", thread: nil)
        var creates = 0
        _ = await queue.flush(create: { _ in creates += 1; return "made" }, send: { _, _ in throw Offline() })
        XCTAssertEqual(queue.items.first?.thread, "made")
        _ = await queue.flush(create: { _ in creates += 1; return "again" }, send: { _, thread in XCTAssertEqual(thread, "made") })
        XCTAssertEqual(creates, 1)
        XCTAssertTrue(queue.items.isEmpty)
    }

    func testMessagesTypedIntoOneNewChatShareTheOneThreadItMakes() async {
        let queue = PhoneOutboxQueue(defaults: defaults())
        queue.enqueue("새 작업 시작해 줘", thread: nil, draft: "d1")
        queue.enqueue("테스트도 돌려 줘", thread: nil, draft: "d1")
        queue.enqueue("다른 새 대화", thread: nil, draft: "d2")
        var creates: [String] = []
        var sent: [String] = []
        let n = await queue.flush(create: { title in creates.append(title); return "t\(creates.count)" },
                                  send: { item, thread in sent.append("\(thread):\(item.text)") })
        XCTAssertEqual(n, 3)
        XCTAssertEqual(creates, ["새 작업 시작해 줘", "다른 새 대화"])
        XCTAssertEqual(sent, ["t1:새 작업 시작해 줘", "t1:테스트도 돌려 줘", "t2:다른 새 대화"])
    }

    func testCardsDecodeMacRowsAndOlderRows() throws {
        let json = #"""
        [{"id":"a","title":"메인 관제","status":null,"tier":-1,"main":true,"pinned":false},
         {"id":"b","title":"Fix login","projectId":"p1","projectTitle":"Arca app","status":"approval","tier":0,
          "provider":"claudeAgent","diff":{"additions":12,"deletions":3},"waitingSince":"2026-12-05T01:00:00.000Z","future":true},
         {"id":"c","title":"Old Mac"}]
        """#
        let rows = try JSONDecoder().decode([RelayThread].self, from: Data(json.utf8))
        XCTAssertEqual(rows[0].main, true)
        XCTAssertEqual(rows[1].diff, RelayThread.Diff(additions: 12, deletions: 3))
        XCTAssertEqual(PhoneCard.pill(rows[1].status), .waiting)
        XCTAssertEqual(PhoneCard.mark(rows[1].provider, model: nil), "claude")
        XCTAssertNil(rows[2].status)
        XCTAssertNil(PhoneCard.pill(rows[2].status))
        XCTAssertNotNil(PhoneCard.date(rows[1].waitingSince))
    }

    func testPillsMonogramsAndColorsMatchTheDesktop() {
        XCTAssertEqual(PhoneCard.pill("input"), .waiting)
        XCTAssertEqual(PhoneCard.pill("connecting"), .starting)
        XCTAssertEqual(PhoneCard.pill("completed"), .done)
        // Expected values computed with desktop threadCards.ts (monogram, iconColor).
        let monograms = ["Arca app": "AA", "the arca": "AR", "arca": "AR", "더존바이오 연구": "더",
                         "x-reply-guy": "XR", "Ergo v2": "EV", "": "#", "..": "#"]
        for (title, expected) in monograms { XCTAssertEqual(PhoneCard.monogram(title), expected, title) }
        XCTAssertEqual(PhoneCard.color("proj-1"), 0xb9652f)
        XCTAssertEqual(PhoneCard.color("arca"), 0x56658a)
        XCTAssertEqual(PhoneCard.color("한글프로젝트"), 0x3d8a99)
        XCTAssertEqual(PhoneCard.color("b6f0c1"), 0xa2502f)
        let now = Date(timeIntervalSince1970: 1_000_000)
        XCTAssertEqual(PhoneCard.ago(from: now.addingTimeInterval(-30), now: now), PhoneCard.ago(from: now, now: now))
        XCTAssertTrue(["7m", "7분"].contains(PhoneCard.ago(from: now.addingTimeInterval(-7 * 60), now: now)))
        XCTAssertTrue(["2w", "2주"].contains(PhoneCard.ago(from: now.addingTimeInterval(-15 * 86_400), now: now)))
    }

    func testApprovalsOfferTheMacsOptionsOrTheDefaults() throws {
        let json = #"{"requestId":"req:1","kind":"command","prompt":"Run `pnpm test`?","options":[{"decision":"accept","label":"Allow once"},{"decision":"decline","label":""}],"parentId":"t"}"#
        let card = try JSONDecoder().decode(RelayApproval.self, from: Data(json.utf8))
        XCTAssertEqual(card.choices.map(\.decision), ["accept", "decline"])
        XCTAssertEqual(RelayApproval.label(card.choices[0]), "Allow once")
        XCTAssertTrue(["거절", "Decline"].contains(RelayApproval.label(card.choices[1])))
        XCTAssertEqual(card.headline, "Run `pnpm test`?")
        let bare = RelayApproval(requestId: "r", kind: "permission")
        XCTAssertEqual(bare.choices.map(\.decision), ["accept", "acceptForSession", "decline"])
        XCTAssertTrue(RelayApproval.isDecline("decline"))
    }
}
