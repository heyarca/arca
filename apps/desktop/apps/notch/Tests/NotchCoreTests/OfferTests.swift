import XCTest
@testable import NotchCore

// The send popup without a screen: one click is one send, cancel inside the hold sends nothing,
// what changed is asked again, and an unclear answer is never repeated.
final class OfferTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_000)

    private func offer(mode: String = "send", emails: [String] = ["a@example.com"], slack: SendOffer.Slack? = nil,
                       fingerprint: String = "f1") -> SendOffer {
        SendOffer(id: "m1", title: "Review", summary: "Ship it.", mode: mode, emails: emails, me: nil, missing: [],
                  canConnect: false, slack: slack, choices: nil, fingerprint: fingerprint, text: "Ship it.", itemCount: 1)
    }

    private func reply(_ outcome: String, _ states: [String] = []) -> SendReply {
        SendReply(outcome: outcome, already: nil,
                  deliveries: states.enumerated().map { .init(kind: "email", to: "p\($0.offset)@example.com", label: "a", me: false, state: $0.element) },
                  offer: nil, reason: nil)
    }

    func testPreviewUsesEmailHeadingsBulletsAndWholeLineBoldWithoutEditingApproval() {
        var note = offer()
        let raw = "  ## 약속 & <일정>  \r\n- Mina · 계획 🗓️ · 2026-12-04\n\n**Ship on Friday**\n• Keep this\n# Next"
        note.text = raw
        let preview = note.preview
        XCTAssertEqual(String(preview.characters), "약속 & <일정>\n• Mina · 계획 🗓️ · 2026-12-04\nShip on Friday\n• Keep this\nNext")
        let bold = preview.runs.filter { $0.inlinePresentationIntent == .stronglyEmphasized }
            .map { String(preview[$0.range].characters) }
        XCTAssertEqual(bold, ["약속 & <일정>", "Ship on Friday", "Next"])
        XCTAssertEqual(note.text, raw)
        XCTAssertEqual(note.fingerprint, "f1")
    }

    func testPreviewKeepsLiteralLinksInlineStarsAndAllOtherText() {
        var note = offer()
        let raw = "##ticket\n**one** and **two**\n****\n- **literal**\n[link](https://example.org) <@U123> **fine**\n한글 e\u{301} 👩🏽‍💻"
        note.text = raw
        let preview = note.preview
        XCTAssertEqual(Array(String(preview.characters).utf8), Array(raw.replacingOccurrences(of: "- **", with: "• **").utf8))
        XCTAssertTrue(preview.runs.allSatisfy { $0.inlinePresentationIntent == nil && $0.link == nil })
    }

    func testThereIsNoSendBeforeTheHoldEnds() {
        var flow = OfferFlow()
        flow.present(offer())
        XCTAssertTrue(flow.tapSend(now: t0))
        XCTAssertNil(flow.tick(now: t0))
        XCTAssertTrue(flow.holding)
    }

    func testTimedOutSendingBecomesUnknown() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        _ = flow.tick(now: t0.addingTimeInterval(5))
        flow.reply(reply("sending", ["sending"]))
        XCTAssertEqual(flow.phase, .lost)
    }

    func testDoubleClickIsOneSend() {
        var flow = OfferFlow()
        flow.present(offer())
        XCTAssertTrue(flow.tapSend(now: t0))
        XCTAssertFalse(flow.tapSend(now: t0.addingTimeInterval(0.1)), "a second click while holding does nothing")
        XCTAssertEqual(flow.tick(now: t0.addingTimeInterval(5))?.fingerprint, "f1")
        XCTAssertNil(flow.tick(now: t0.addingTimeInterval(5)), "the hold hands out the send once")
        XCTAssertFalse(flow.tapSend(now: t0.addingTimeInterval(6)), "nor while sending")
        flow.reply(reply("sent", ["sent"]))
        XCTAssertFalse(flow.tapSend(now: t0.addingTimeInterval(7)), "nor after it was sent")
    }

    func testCancelInsideTheHoldSendsNothing() {
        var flow = OfferFlow()
        flow.present(offer())
        XCTAssertTrue(flow.tapSend(now: t0))
        flow.cancel()
        XCTAssertNil(flow.tick(now: t0.addingTimeInterval(5)))
        XCTAssertEqual(flow.phase, .offering(offer()))
        // The same offer can still be sent afterwards, by a new click.
        XCTAssertTrue(flow.tapSend(now: t0.addingTimeInterval(2)))
    }

    func testTheHoldIsFiveSecondsAndTheCloseButtonCannotHideIt() {
        XCTAssertEqual(OfferFlow.hold, 5)
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        guard case .holding(_, let until)? = flow.phase else { return XCTFail("not holding") }
        XCTAssertEqual(until, t0.addingTimeInterval(5))
        flow.dismiss()
        XCTAssertTrue(flow.visible, "a held send keeps its cancel in view")
        _ = flow.tick(now: t0.addingTimeInterval(5))
        flow.dismiss()
        XCTAssertTrue(flow.visible, "and a send in flight keeps its result in view")
    }

    func testChangedDestinationsAskAgainWithTheNewOffer() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        _ = flow.tick(now: t0.addingTimeInterval(5))
        var changed = reply("changed")
        changed.offer = offer(emails: ["a@example.com", "b@example.com"], fingerprint: "f2")
        flow.reply(changed)
        XCTAssertEqual(flow.current?.fingerprint, "f2")
        XCTAssertTrue(flow.tapSend(now: t0.addingTimeInterval(10)), "a new click is needed")
        XCTAssertEqual(flow.tick(now: t0.addingTimeInterval(15))?.fingerprint, "f2", "and it sends what is on screen now")
    }

    func testChangedWithoutAnOfferIsLostNotARetry() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        _ = flow.tick(now: t0.addingTimeInterval(5))
        flow.reply(reply("changed"))
        XCTAssertEqual(flow.phase, .lost)
    }

    func testNoCertainDestinationIsNeverASendButton() {
        for mode in ["choose", "connect"] {
            var flow = OfferFlow()
            flow.present(offer(mode: mode, emails: []))
            XCTAssertFalse(flow.tapSend(now: t0), mode)
        }
        var empty = OfferFlow()
        empty.present(offer(mode: "send", emails: []))
        XCTAssertFalse(empty.tapSend(now: t0), "send mode with nothing certain is still not a send")
        var slack = OfferFlow()
        slack.present(offer(mode: "send", emails: [], slack: .init(id: "C1", name: "team", me: false)))
        XCTAssertTrue(slack.tapSend(now: t0), "a certain Slack channel is enough")
    }

    func testAllResultsAreReadOnlyInThePopup() {
        for (outcome, states) in [("partial", ["sent", "failed"]), ("partial", ["unknown", "failed"]),
                                  ("unknown", ["unknown"]), ("sent", ["sent"]), ("failed", ["failed"])] {
            var flow = OfferFlow()
            flow.present(offer())
            XCTAssertTrue(flow.tapSend(now: t0))
            XCTAssertNotNil(flow.tick(now: t0.addingTimeInterval(5)))
            let result = reply(outcome, states)
            flow.reply(result)
            XCTAssertEqual(flow.phase, .done(result))
            XCTAssertFalse(flow.tapSend(now: t0.addingTimeInterval(9)))
            XCTAssertNil(flow.tick(now: t0.addingTimeInterval(5)))
        }
    }

    func testALostAnswerIsNeverRepeated() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        _ = flow.tick(now: t0.addingTimeInterval(5))
        flow.lost()
        XCTAssertEqual(flow.phase, .lost)
        XCTAssertFalse(flow.tapSend(now: t0.addingTimeInterval(9)))
        XCTAssertNil(flow.tick(now: t0.addingTimeInterval(5)))
    }

    func testPickingASlackChannelRefreshesTheOfferButDoesNotSend() {
        var flow = OfferFlow()
        flow.present(offer(mode: "choose", emails: []))
        flow.refresh(offer(mode: "send", emails: [], slack: .init(id: "C1", name: "team", me: false), fingerprint: "f9"))
        XCTAssertEqual(flow.current?.fingerprint, "f9")
        guard case .offering? = flow.phase else { return XCTFail("still waiting for the click") }
        XCTAssertNil(flow.tick(now: t0.addingTimeInterval(5)))
    }

    func testItWaitsForACalmMoment() {
        func show(recording: Bool = false, inCall: Bool = false, panel: Bool = false, prompt: Bool = false, showing: Bool = false, enabled: Bool = true) -> Bool {
            shouldShowOffer(enabled: enabled, recording: recording, inCall: inCall, panelOpen: panel, promptOpen: prompt, alreadyShowing: showing)
        }
        XCTAssertTrue(show())
        XCTAssertFalse(show(recording: true), "a new recording in progress")
        XCTAssertFalse(show(inCall: true), "a call or a shared screen")
        XCTAssertFalse(show(panel: true))
        XCTAssertFalse(show(prompt: true))
        XCTAssertFalse(show(showing: true))
        XCTAssertFalse(show(enabled: false), "notifications off")
    }

    func testDecodesTheDaemonsAnswers() throws {
        let json = #"""
        {"offer":{"id":"m1","title":"Review","summary":"Ship it.","mode":"send","emails":["a@example.com"],"me":"a@example.com",
         "missing":[],"canConnect":false,"slack":{"id":"C1","name":"team","me":false},"choices":null,"fingerprint":"abc","text":"Ship it.","itemCount":1},"reason":null}
        """#
        let decoded = try JSONDecoder().decode(OfferReply.self, from: Data(json.utf8))
        XCTAssertEqual(decoded.offer?.slack?.name, "team")
        XCTAssertTrue(decoded.offer?.canSend == true)
        let none = try JSONDecoder().decode(OfferReply.self, from: Data(#"{"offer":null,"reason":"shared"}"#.utf8))
        XCTAssertNil(none.offer)
        XCTAssertTrue(offerIsSettled(reason: none.reason))
        let sent = try JSONDecoder().decode(SendReply.self, from: Data(#"{"outcome":"partial","already":false,"deliveries":[{"kind":"email","to":"a","label":"a","me":false,"state":"failed"}]}"#.utf8))
        XCTAssertEqual(sent.deliveries?.first?.state, "failed")
    }

    func testTheDestinationsAreNamedExactly() {
        let o = offer(emails: ["a@example.com", "b@example.com", "c@example.com"], slack: .init(id: "C1", name: "team", me: false))
        XCTAssertEqual(destinationText(o, korean: false), ["Slack #team", "Email a@example.com, b@example.com and 1 more"])
        XCTAssertEqual(destinationText(o, korean: true), ["Slack #team", "메일 a@example.com, b@example.com 외 1명"])
    }

    func testTheButtonNamesTheActionAndTheDestination() {
        let ko = Copy(korean: true), en = Copy(korean: false)
        XCTAssertEqual(ko.offerSendMail(count: 3, onlyMe: false), "3명에게 메일 보내기")
        XCTAssertEqual(ko.offerSendSlack(.init(id: "C1", name: "team", me: false)), "Slack #team에 보내기")
        XCTAssertEqual(en.offerSendSlack(.init(id: "C1", name: "team", me: false)), "Send to Slack #team")
        XCTAssertEqual(en.offerSendMail(count: 3, onlyMe: false), "Email 3 people")
        XCTAssertEqual(ko.offerSendAll, "Slack과 메일로 보내기")
    }

    func testTheProtocolCarriesTheSwitchAndTheProofPress() {
        XCTAssertEqual(readInbound(#"{"type":"offer-send","value":false}"#), .offerSend(false))
        XCTAssertNil(readInbound(#"{"type":"offer-send"}"#))
        #if DEBUG
        XCTAssertEqual(readInbound(#"{"type":"press","id":"offer.send"}"#), .press(id: "offer.send"))
        XCTAssertNil(readInbound(#"{"type":"press","id":""}"#))
        #else
        XCTAssertNil(readInbound(#"{"type":"press","id":"offer.send"}"#), "a release build does not parse it")
        #endif
    }

    func testTheNewestMeetingBeingWrittenUpIsShownQuietly() {
        let now = Date(timeIntervalSince1970: 100_000)
        func row(_ id: String, _ phase: String, ago: Double) -> MeetingRow {
            MeetingRow(id: id, createdAt: (now.timeIntervalSince1970 - ago) * 1000, phase: phase, title: nil, tldr: nil)
        }
        XCTAssertEqual(notesWorking([row("a", "complete", ago: 10), row("b", "writing", ago: 60), row("c", "queued", ago: 30)], now: now)?.id, "c")
        XCTAssertNil(notesWorking([row("a", "complete", ago: 10), row("f", "failed", ago: 10), row("t", "transcriptReady", ago: 10)], now: now))
        XCTAssertNil(notesWorking([row("future", "queued", ago: -1)], now: now))
        XCTAssertNil(notesWorking([row("old", "queued", ago: 13 * 3600)], now: now), "an old stuck row is not 'working'")
        XCTAssertEqual(snapshot(threads: [], capture: nil, notes: nil, share: nil, working: row("b", "transcribing", ago: 5), now: now).mood, .thinking)
    }

    // MARK: Review round

    /// The heading is a question only while the person still has to decide.
    func testTheHeadingIsAQuestionOnlyWhileTheyStillDecide() {
        let ko = Copy(korean: true), en = Copy(korean: false)
        XCTAssertEqual(ko.offerAsk, "회의록을 보낼까요?")
        XCTAssertEqual(ko.offerHeading, "회의록 보내기")
        XCTAssertEqual(en.offerHeading, "Meeting notes")
        XCTAssertNotEqual(en.offerHeading, en.offerAsk)
        XCTAssertEqual(offerHeadingKind(for: nil), .none)
        var flow = OfferFlow()
        flow.present(offer())
        XCTAssertEqual(offerHeadingKind(for: flow.phase), .question)
        flow.tapSend(now: t0)
        XCTAssertEqual(offerHeadingKind(for: flow.phase), .label, "the hold")
        _ = flow.tick(now: t0.addingTimeInterval(5))
        XCTAssertEqual(offerHeadingKind(for: flow.phase), .label, "sending")
        flow.reply(reply("sent", ["sent"]))
        XCTAssertEqual(offerHeadingKind(for: flow.phase), .label, "the result")
        var changed = OfferFlow()
        changed.present(offer())
        changed.tapSend(now: t0)
        _ = changed.tick(now: t0.addingTimeInterval(5))
        var again = reply("changed")
        again.offer = offer(fingerprint: "f2")
        changed.reply(again)
        XCTAssertEqual(offerHeadingKind(for: changed.phase), .question, "asked again")
    }

    /// 6. The timer, with an injected clock: before the end nothing, at the end one send, long after a cancel.
    func testTheHoldIsDecidedByTheClockHandedIn() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        XCTAssertNil(flow.tick(now: t0.addingTimeInterval(4.9)))
        XCTAssertTrue(flow.holding)
        XCTAssertEqual(flow.tick(now: t0.addingTimeInterval(5.1))?.fingerprint, "f1")
        XCTAssertNil(flow.tick(now: t0.addingTimeInterval(5.2)), "once")
        XCTAssertEqual(flow.phase, .sending)
        // A process frozen through the end of the hold (sleep) wakes up late: it cancels, not sends.
        var frozen = OfferFlow()
        frozen.present(offer())
        frozen.tapSend(now: t0)
        XCTAssertNil(frozen.tick(now: t0.addingTimeInterval(600)))
        XCTAssertEqual(frozen.phase, .offering(offer()))
        // Hidden, locked or asleep inside the hold: cancelled.
        var hidden = OfferFlow()
        hidden.present(offer())
        hidden.tapSend(now: t0)
        hidden.hidden()
        XCTAssertNil(hidden.tick(now: t0.addingTimeInterval(5.1)))
        XCTAssertFalse(hidden.holding)
    }

    /// 6. While a send is held its Cancel outranks the drop, the question about a call and the panel.
    func testTheHeldSendOutranksEverythingElse() {
        var flow = OfferFlow()
        flow.present(offer())
        XCTAssertEqual(surface(dropping: true, prompt: true, offer: flow, expanded: true), .drop, "before the click the old order")
        XCTAssertEqual(surface(dropping: false, prompt: true, offer: flow, expanded: false), .prompt)
        XCTAssertEqual(surface(dropping: false, prompt: false, offer: flow, expanded: true), .panel)
        flow.tapSend(now: t0)
        for dropping in [false, true] {
            for prompt in [false, true] {
                for expanded in [false, true] {
                    XCTAssertEqual(surface(dropping: dropping, prompt: prompt, offer: flow, expanded: expanded), .hold)
                }
            }
        }
        _ = flow.tick(now: t0.addingTimeInterval(5))
        XCTAssertEqual(surface(dropping: false, prompt: false, offer: flow, expanded: false), .offer, "sending shows its state, with no Cancel")
    }

    /// 9. The oldest recent meeting first, none older than a day, one card at a time.
    func testTheOldestFinishedMeetingOfTheLastDayComesFirst() {
        let now = Date(timeIntervalSince1970: 1_000_000)
        func row(_ id: String, _ hoursAgo: Double, _ phase: String = "complete") -> MeetingRow {
            MeetingRow(id: id, createdAt: (now.timeIntervalSince1970 - hoursAgo * 3600) * 1000, phase: phase, title: nil, tldr: nil)
        }
        let rows = [row("new", 1), row("mid", 14), row("old", 23.5), row("stale", 25), row("working", 2, "writing"), row("failed", 3, "failed")]
        XCTAssertEqual(offerCandidates(rows, now: now).map(\.id), ["old", "mid", "new"])
        XCTAssertEqual(offerCandidates([row("stale", 25)], now: now), [])
    }

    /// 14. Faster polling only while settling, never while recording and never when the offer is off.
    func testTheMeetingListIsNotPolledFasterWhileRecordingOrWhenTheOfferIsOff() {
        XCTAssertEqual(meetingPollInterval(settling: true, offerEnabled: true, recording: false), 4)
        XCTAssertEqual(meetingPollInterval(settling: true, offerEnabled: true, recording: true), 30)
        XCTAssertEqual(meetingPollInterval(settling: true, offerEnabled: false, recording: false), 30)
        XCTAssertEqual(meetingPollInterval(settling: false, offerEnabled: true, recording: false), 30)
    }

    /// 12 and 5. A card-only offer is never a send button.
    func testAnOfferThatNeedsTheCardIsNotASendButton() {
        for why in ["long", "many", "suggested"] {
            var flow = OfferFlow()
            var card = offer(mode: "card", emails: ["a@example.com"])
            card.why = why
            flow.present(card)
            XCTAssertFalse(flow.tapSend(now: t0), why)
        }
    }

    /// The daemon's "leased" answer is not for good.
    func testTheLeaseAndTheDaemonsAnswersDecode() throws {
        let reply = try JSONDecoder().decode(OfferReply.self, from: Data(#"{"offer":null,"reason":"leased"}"#.utf8))
        XCTAssertEqual(reply.reason, "leased")
        let given = try JSONDecoder().decode(OfferReply.self, from: Data(#"""
        {"offer":{"id":"m1","title":"T","summary":"s","mode":"send","emails":["a@example.com"],"me":null,"missing":[],"canConnect":false,
         "slack":null,"choices":null,"fingerprint":"f","leftOut":0,"why":null,"showAll":true},"lease":"abc"}
        """#.utf8))
        XCTAssertEqual(given.lease, "abc")
        XCTAssertEqual(given.offer?.showAll, true)
        XCTAssertTrue(try JSONDecoder().decode(ShownReply.self, from: Data(#"{"ok":true}"#.utf8)).ok)
    }
}

extension OfferTests {
    func testLegacySummaryWithoutBodyCannotSend() throws {
        let data = Data(#"{"id":"1","title":"Meeting","summary":"teaser","mode":"send","emails":["a@example.com"],"missing":[],"canConnect":false,"fingerprint":"old"}"#.utf8)
        XCTAssertFalse(try JSONDecoder().decode(SendOffer.self, from: data).canSend)
    }

    func testLongOrUnlabelledDestinationRequiresCard() {
        XCTAssertFalse(offer(emails: [String(repeating: "i", count: 150) + "@gmail.com"]).canSend)
        XCTAssertFalse(offer(slack: .init(id: "C123", name: "", me: false)).canSend)
        XCTAssertFalse(offer(emails: (1...10).map { "guest\($0)@gmail.com" }).canSend)
    }

    func testAnotherWindowsFailureCannotStartAHold() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        _ = flow.tick(now: t0.addingTimeInterval(5))
        var report = reply("failed", ["failed"])
        report.already = true
        flow.reply(report)
        XCTAssertFalse(flow.tapSend(now: t0))
        XCTAssertNil(flow.tick(now: t0.addingTimeInterval(5)))
    }

    func testWakeAloneCannotAcknowledgeALockedOrInactiveSession() {
        var session = OfferSession()
        session.locked = true
        session.inactive = true
        session.asleep = true
        session.asleep = false
        XCTAssertFalse(session.canAcknowledge(visible: true, surface: .offer))
        session.locked = false
        XCTAssertFalse(session.canAcknowledge(visible: true, surface: .offer))
        session.inactive = false
        XCTAssertFalse(session.canAcknowledge(visible: false, surface: .offer))
        XCTAssertFalse(session.canAcknowledge(visible: true, surface: .drop))
        XCTAssertTrue(session.canAcknowledge(visible: true, surface: .offer))
    }

    func testHiddenOfferCannotConsumeItsLeaseBeforeReturning() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.hidden()
        XCTAssertFalse(flow.visible)
        XCTAssertFalse(flow.tapSend(now: t0))
    }
}
