import XCTest
@testable import NotchCore

// The send popup without a screen: one click is one send, cancel inside the hold sends nothing,
// what changed is asked again, and an unclear answer is never repeated.
final class OfferTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_000)

    private func offer(mode: String = "send", emails: [String] = ["a@example.com"], slack: SendOffer.Slack? = nil,
                       fingerprint: String = "f1") -> SendOffer {
        SendOffer(id: "m1", title: "Review", summary: "Ship it.", mode: mode, emails: emails, me: nil, missing: [],
                  canConnect: false, slack: slack, choices: nil, fingerprint: fingerprint)
    }

    private func reply(_ outcome: String, _ states: [String] = []) -> SendReply {
        SendReply(outcome: outcome, already: nil,
                  deliveries: states.map { .init(kind: "email", to: "a", label: "a", me: false, state: $0) },
                  offer: nil, reason: nil)
    }

    func testDoubleClickIsOneSend() {
        var flow = OfferFlow()
        flow.present(offer())
        XCTAssertTrue(flow.tapSend(now: t0))
        XCTAssertFalse(flow.tapSend(now: t0.addingTimeInterval(0.1)), "a second click while holding does nothing")
        XCTAssertEqual(flow.due()?.fingerprint, "f1")
        XCTAssertNil(flow.due(), "the hold hands out the send once")
        XCTAssertFalse(flow.tapSend(now: t0.addingTimeInterval(6)), "nor while sending")
        flow.reply(reply("sent", ["sent"]))
        XCTAssertFalse(flow.tapSend(now: t0.addingTimeInterval(7)), "nor after it was sent")
    }

    func testCancelInsideTheHoldSendsNothing() {
        var flow = OfferFlow()
        flow.present(offer())
        XCTAssertTrue(flow.tapSend(now: t0))
        flow.cancel()
        XCTAssertNil(flow.due())
        XCTAssertEqual(flow.phase, .offering(offer()))
        // The same offer can still be sent afterwards, by a new click.
        XCTAssertTrue(flow.tapSend(now: t0.addingTimeInterval(2)))
    }

    func testTheHoldIsFiveSecondsAndTheCloseButtonCannotHideIt() {
        XCTAssertEqual(OfferFlow.hold, 5)
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        guard case .holding(_, _, let until)? = flow.phase else { return XCTFail("not holding") }
        XCTAssertEqual(until, t0.addingTimeInterval(5))
        flow.dismiss()
        XCTAssertTrue(flow.visible, "a held send keeps its cancel in view")
        _ = flow.due()
        flow.dismiss()
        XCTAssertTrue(flow.visible, "and a send in flight keeps its result in view")
    }

    func testChangedDestinationsAskAgainWithTheNewOffer() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        _ = flow.due()
        var changed = reply("changed")
        changed.offer = offer(emails: ["a@example.com", "b@example.com"], fingerprint: "f2")
        flow.reply(changed)
        XCTAssertEqual(flow.current?.fingerprint, "f2")
        XCTAssertTrue(flow.tapSend(now: t0.addingTimeInterval(10)), "a new click is needed")
        XCTAssertEqual(flow.due()?.fingerprint, "f2", "and it sends what is on screen now")
    }

    func testChangedWithoutAnOfferIsLostNotARetry() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        _ = flow.due()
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

    func testRetryOnlyForWhatFailedAndNeverForWhatMayHaveLeft() {
        var partial = OfferFlow()
        partial.present(offer())
        partial.tapSend(now: t0)
        _ = partial.due()
        partial.reply(reply("partial", ["sent", "failed"]))
        XCTAssertTrue(partial.tapRetry(now: t0.addingTimeInterval(9)))
        XCTAssertEqual(partial.due()?.retry, true)

        var unknown = OfferFlow()
        unknown.present(offer())
        unknown.tapSend(now: t0)
        _ = unknown.due()
        unknown.reply(reply("partial", ["failed", "unknown"]))
        XCTAssertFalse(unknown.tapRetry(now: t0.addingTimeInterval(9)), "an unknown outcome is never sent again")

        var sent = OfferFlow()
        sent.present(offer())
        sent.tapSend(now: t0)
        _ = sent.due()
        sent.reply(reply("sent", ["sent"]))
        XCTAssertFalse(sent.tapRetry(now: t0.addingTimeInterval(9)))
    }

    func testALostAnswerIsNeverRepeated() {
        var flow = OfferFlow()
        flow.present(offer())
        flow.tapSend(now: t0)
        _ = flow.due()
        flow.lost()
        XCTAssertEqual(flow.phase, .lost)
        XCTAssertFalse(flow.tapSend(now: t0.addingTimeInterval(9)))
        XCTAssertFalse(flow.tapRetry(now: t0.addingTimeInterval(9)))
        XCTAssertNil(flow.due())
    }

    func testPickingASlackChannelRefreshesTheOfferButDoesNotSend() {
        var flow = OfferFlow()
        flow.present(offer(mode: "choose", emails: []))
        flow.refresh(offer(mode: "send", emails: [], slack: .init(id: "C1", name: "team", me: false), fingerprint: "f9"))
        XCTAssertEqual(flow.current?.fingerprint, "f9")
        guard case .offering? = flow.phase else { return XCTFail("still waiting for the click") }
        XCTAssertNil(flow.due())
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
         "missing":[],"canConnect":false,"slack":{"id":"C1","name":"team","me":false},"choices":null,"fingerprint":"abc"},"reason":null}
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
        XCTAssertEqual(readInbound(#"{"type":"press","id":"offer.send"}"#), .press(id: "offer.send"))
        XCTAssertNil(readInbound(#"{"type":"press","id":""}"#))
    }

    func testTheNewestMeetingBeingWrittenUpIsShownQuietly() {
        let now = Date(timeIntervalSince1970: 100_000)
        func row(_ id: String, _ phase: String, ago: Double) -> MeetingRow {
            MeetingRow(id: id, createdAt: (now.timeIntervalSince1970 - ago) * 1000, phase: phase, title: nil, tldr: nil)
        }
        XCTAssertEqual(notesWorking([row("a", "complete", ago: 10), row("b", "writing", ago: 60), row("c", "queued", ago: 30)], now: now)?.id, "c")
        XCTAssertNil(notesWorking([row("a", "complete", ago: 10), row("f", "failed", ago: 10), row("t", "transcriptReady", ago: 10)], now: now))
        XCTAssertNil(notesWorking([row("old", "queued", ago: 13 * 3600)], now: now), "an old stuck row is not 'working'")
        XCTAssertEqual(snapshot(threads: [], capture: nil, notes: nil, share: nil, working: row("b", "transcribing", ago: 5), now: now).mood, .thinking)
    }
}
