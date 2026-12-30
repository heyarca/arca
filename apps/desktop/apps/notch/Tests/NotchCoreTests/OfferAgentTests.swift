import AppKit
import XCTest
@testable import NotchCore
@testable import ArcaNotch

/// Only this test's ephemeral sessions use this transport. No request leaves the process.
private final class FixtureProtocol: URLProtocol, @unchecked Sendable {
    @MainActor static var handle: (String) -> String = { _ in "{}" }
    @MainActor static var status: (String) -> Int = { _ in 200 }
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        Task { @MainActor in
            let url = request.url!
            if url.path.hasSuffix("/offer/shown") {
                let payload: Any?
                if let stream = request.httpBodyStream {
                    stream.open()
                    defer { stream.close() }
                    payload = try? JSONSerialization.jsonObject(with: stream)
                } else {
                    payload = try? JSONSerialization.jsonObject(with: request.httpBody ?? Data())
                }
                XCTAssertEqual((payload as? [String: String])?["lease"], url.path.contains("/n/") ? "two" : "one")
            }
            let data = Data(Self.handle(url.path).utf8)
            let status = Self.status(url.path)
            guard status != 0 else {
                client?.urlProtocol(self, didFailWithError: URLError(.networkConnectionLost))
                return
            }
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: nil)!,
                                cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: data)
            client?.urlProtocolDidFinishLoading(self)
        }
    }
    override func stopLoading() {}
}

@MainActor
private final class OfferFixture {
    let model: NotchModel
    let daemon: Daemon
    let agent: OfferAgent
    let poller: Poller
    var now = Date()
    var capture = #"{"phase":"idle","elapsedMs":0}"#
    var shown = 0
    var sends = 0
    var onShown: (Int) -> String = { _ in #"{"ok":true}"# }
    var receipt = #"{"outcome":"partial","receipt":"legacy","deliveries":[{"kind":"email","to":"a@example.org","label":"a","me":false,"state":"failed"}]}"#
    var list = true
    var reads = 0
    var nextReads = 0
    var shownStatus = 200
    var onRead: (() -> String)?
    var rows: [MeetingRow] {
        let ms = now.timeIntervalSince1970 * 1000
        return [MeetingRow(id: "m", createdAt: ms - 1000, phase: "complete"),
                MeetingRow(id: "n", createdAt: ms, phase: "complete")]
    }

    init(send: @escaping (Outbound) -> Void = { _ in }) {
        model = NotchModel(geometry: .init(screenWidth: 1280, safeTop: 0, leftWidth: nil, rightWidth: nil), send: send)
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [FixtureProtocol.self]
        daemon = Daemon(port: 1, bearer: "fixture", configuration: config)
        agent = OfferAgent(daemon: daemon, model: model)
        poller = Poller(daemon: daemon, model: model)
        model.offers = agent
        agent.visible = { true }
        agent.clock = { [unowned self] in self.now }
        FixtureProtocol.status = { [weak self] path in
            path == "/v3/meetings/m/offer/shown" ? (self?.shownStatus ?? 200) : 200
        }
        FixtureProtocol.handle = { [weak self] path in self?.respond(path) ?? "{}" }
    }

    func respond(_ path: String) -> String {
        switch path {
        case "/v3/meetings/capture/status": return capture
        case "/v3/meetings/recent":
            return list ? #"[{"id":"m","phase":"complete","createdAt":\#(Date().timeIntervalSince1970 * 1000)}]"# : "[]"
        case "/v3/meetings/m/share": return #"{"gmail":true}"#
        case "/v3/meetings/m/offer":
            reads += 1
            if let onRead { return onRead() }
            return #"{"offer":{"id":"m","title":"Plan","summary":"Ship","mode":"send","emails":["a@example.org"],"missing":[],"canConnect":false,"fingerprint":"a","text":"Ship","itemCount":1},"lease":"one"}"#
        case "/v3/meetings/n/offer":
            nextReads += 1
            return #"{"offer":{"id":"n","title":"Next","summary":"Next","mode":"choose","emails":[],"missing":[],"canConnect":false,"fingerprint":"b"},"lease":"two"}"#
        case "/v3/meetings/n/offer/shown": return #"{"ok":true}"#
        case "/v3/meetings/m/offer/shown": shown += 1; return onShown(shown)
        case "/v3/meetings/m/offer/send": sends += 1; return receipt
        default: return "[]"
        }
    }

    func finishHold() async {
        now.addTimeInterval(5)
        await agent.holdTask?.value
    }
}

final class OfferAgentTests: XCTestCase {
    @MainActor func testDefinitiveShownRefusalDropsTheLease() async {
        for status in [404, 409, 422, 200] {
            let f = OfferFixture()
            f.shownStatus = status
            f.onShown = { _ in #"{"ok":false}"# }
            await f.agent.considerNext(f.rows, now: f.now)
            XCTAssertFalse(f.model.offer.visible)
            await f.agent.considerNext([], now: f.now)
            XCTAssertEqual(f.shown, 1, "HTTP \(status)")
            await f.agent.considerNext(f.rows, now: f.now)
            XCTAssertEqual(f.model.offer.current?.id, "n")
        }
    }

    @MainActor func testUncertainShownDoesNotStarveOtherMeetingsOrLoseTheLease() async {
        for status in [0, 408, 425, 429, 503, 200] {
            let f = OfferFixture()
            f.shownStatus = status
            f.onShown = { _ in "bad" }
            await f.agent.considerNext(f.rows, now: f.now)
            XCTAssertEqual(f.nextReads, 0)
            await f.agent.considerNext(f.rows, now: f.now)
            XCTAssertEqual(f.model.offer.current?.id, "n", "HTTP \(status)")
            f.agent.dismiss()
            f.shownStatus = 200
            f.onShown = { _ in #"{"ok":true}"# }
            await f.agent.considerNext([], now: f.now)
            XCTAssertEqual(f.model.offer.current?.id, "m")
            XCTAssertEqual(f.shown, 2)
            XCTAssertEqual(f.reads, 1)
        }
    }

    @MainActor func testPanelOpenedDuringLookupStopsFurtherLeases() async {
        let f = OfferFixture()
        f.onRead = { [unowned f] in
            f.model.expanded = true
            return #"{"reason":"nothing"}"#
        }
        await f.agent.considerNext(f.rows, now: f.now)
        XCTAssertEqual(f.reads, 1)
        XCTAssertEqual(f.nextReads, 0)
    }

    @MainActor func testInvisiblePresentationEndsThisScan() async {
        let f = OfferFixture()
        f.agent.visible = { false }
        await f.agent.considerNext(f.rows, now: f.now)
        XCTAssertEqual(f.shown, 0)
        XCTAssertEqual(f.nextReads, 0)
    }

    @MainActor func testRefusedListenRestoresTheCardWithoutRestoringTheClick() async {
        for reason: RecordFailure in [.microphoneDenied, .microphoneMissing, .microphoneBusy, .startFailed] {
            let f = OfferFixture()
            await f.poller.tick(urgent: true)
            let original = f.model.offer.current
            f.agent.send()
            XCTAssertTrue(f.model.offer.holding)
            f.model.toggleRecording()
            XCTAssertFalse(f.model.offer.visible)
            f.list = false
            f.capture = #"{"phase":"starting","elapsedMs":0}"#
            await f.poller.tick(urgent: true)
            f.model.recordAnswered(reason)
            f.capture = #"{"phase":"idle","elapsedMs":0}"#
            await f.poller.tick(urgent: true)
            await f.finishHold()
            XCTAssertTrue(f.model.offerReady)
            XCTAssertEqual(f.model.offer.phase, original.map(OfferPhase.offering))
            XCTAssertEqual(f.shown, 2)
            XCTAssertEqual(f.reads, 1)
            XCTAssertEqual(f.sends, 0)
        }
    }

    @MainActor func testDeniedListenRestoresAnUnclickedCardAfterAnUnreadableSnapshot() async {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        f.model.toggleRecording()
        f.list = false
        f.capture = "bad"
        await f.poller.tick(urgent: true)
        f.model.recordAnswered(.microphoneDenied)
        f.capture = #"{"phase":"idle","elapsedMs":0}"#
        await f.poller.tick(urgent: true)
        XCTAssertEqual(f.model.offer.current?.id, "m")
        XCTAssertEqual(f.shown, 2)
        XCTAssertEqual(f.sends, 0)
    }

    @MainActor func testFailedStartCanPassThroughStoppingBeforeRefusal() async {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        f.agent.send()
        f.model.toggleRecording()
        f.list = false
        f.capture = #"{"phase":"stopping","elapsedMs":0}"#
        await f.poller.tick(urgent: true)
        f.model.recordAnswered(.startFailed)
        f.capture = #"{"phase":"idle","elapsedMs":0}"#
        await f.poller.tick(urgent: true)
        await f.finishHold()
        XCTAssertEqual(f.model.offer.current?.id, "m")
        XCTAssertEqual(f.sends, 0)
    }

    @MainActor func testConfirmedRecordingDoesNotRestoreAnOfferHiddenByUnknownStatus() async {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        f.list = false
        f.capture = "bad"
        await f.poller.tick(urgent: true)
        f.capture = #"{"phase":"recording","elapsedMs":100}"#
        await f.poller.tick(urgent: true)
        f.capture = #"{"phase":"idle","elapsedMs":0}"#
        await f.poller.tick(urgent: true)
        XCTAssertFalse(f.model.offer.visible)
        XCTAssertEqual(f.shown, 1)
        XCTAssertEqual(f.sends, 0)
    }

    @MainActor func testListenDoesNotRestoreDismissedOrSubmittedCardsOrAfterRecording() async {
        for action in ["dismiss", "submit", "record", "accepted"] {
            let f = OfferFixture()
            await f.poller.tick(urgent: true)
            f.list = false
            if action == "dismiss" { f.agent.dismiss() }
            if action == "submit" {
                f.agent.send()
                XCTAssertNotNil(f.model.offer.tick(now: f.now.addingTimeInterval(5)))
            }
            f.model.toggleRecording()
            if action == "record" {
                f.capture = #"{"phase":"recording","elapsedMs":10}"#
                await f.poller.tick(urgent: true)
                f.capture = #"{"phase":"idle","elapsedMs":0}"#
            }
            f.model.recordAnswered(action == "accepted" ? nil : .startFailed)
            await f.poller.tick(urgent: true)
            XCTAssertEqual(f.shown, 1, action)
            if action == "submit" { XCTAssertEqual(f.model.offer.phase, .sending) }
            else { XCTAssertFalse(f.model.offer.visible, action) }
        }
    }

    @MainActor func testTitleCardExplainsTheEditInBothLanguages() async throws {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        var card = try XCTUnwrap(f.model.offer.current)
        card.mode = "card"
        card.why = "title"
        let view = OfferView(model: f.model, ink: .primary, dim: .secondary)
        XCTAssertEqual(view.cardWhy(card), "회의 제목을 고친 뒤 보내 주세요.")
        f.model.copy = Copy(korean: false)
        XCTAssertEqual(view.cardWhy(card), "Edit the meeting title before sending.")
    }

    @MainActor func testUnansweredShownStopsAfterThreeAttempts() async {
        let f = OfferFixture()
        f.shownStatus = 503
        await f.poller.tick(urgent: true)
        f.list = false
        for _ in 0..<4 { await f.poller.tick(urgent: true) }
        XCTAssertEqual(f.shown, 3)
        XCTAssertFalse(f.model.offer.visible)
    }

    @MainActor func testUnknownCaptureRestoresAnUnclickedOfferOnlyWhenIdle() async {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        f.list = false
        f.capture = "bad"
        await f.poller.tick(urgent: true)
        XCTAssertFalse(f.model.offer.visible)
        f.capture = #"{"phase":"idle","elapsedMs":0}"#
        await f.poller.tick(urgent: true)
        XCTAssertEqual(f.model.offer.current?.id, "m")
        XCTAssertEqual(f.shown, 2)
        XCTAssertEqual(f.sends, 0)
    }

    @MainActor func testInterruptedHoldExplainsWhyNothingWasSent() async {
        for reason in ["recording", "starting", "stopping", "unavailable", "listen"] {
            var messages: [Outbound] = []
            let f = OfferFixture { messages.append($0) }
            await f.poller.tick(urgent: true)
            f.agent.send()
            if reason == "listen" {
                f.model.toggleRecording()
                XCTAssertFalse(f.model.offer.visible)
                f.model.recordAnswered(nil)
            } else if reason != "unavailable" {
                // Started in another window: the hold can meet any phase of that recording.
                f.capture = #"{"phase":"\#(reason)","elapsedMs":1}"#
                await f.poller.tick(urgent: true)
            } else {
                f.capture = "bad"
            }
            await f.finishHold()
            XCTAssertEqual(f.sends, 0)
            guard case .done(let result)? = f.model.offer.phase else { XCTFail(reason); continue }
            XCTAssertEqual(result.outcome, "refused")
            XCTAssertEqual(f.agent.title(for: result), reason == "unavailable"
                ? "녹음 상태를 확인하지 못해 보내지 않았어요." : "녹음이 시작돼 보내지 않았어요.")
            f.model.copy = Copy(korean: false)
            XCTAssertEqual(f.agent.title(for: result), reason == "unavailable"
                ? "Couldn’t check the recording status. Nothing was sent." : "Recording started. Nothing was sent.")
            f.agent.send()
            await f.finishHold()
            XCTAssertEqual(f.sends, 0)
            f.agent.openCard()
            XCTAssertEqual(messages.last, .openMeeting("m"))
            XCTAssertFalse(f.model.offer.visible)
        }
    }

    @MainActor func testRecordingCancelsAHeldClick() async {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        f.agent.send()
        XCTAssertTrue(f.model.offer.holding)
        f.agent.recordingStarted()
        await f.finishHold()
        XCTAssertFalse(f.model.offer.holding)
        XCTAssertNil(f.model.offer.current)
        guard case .done(let result)? = f.model.offer.phase else { return XCTFail("missing cancellation") }
        XCTAssertEqual(result.reason, "recording")
        XCTAssertEqual(f.sends, 0)
    }

    @MainActor func testListenDismissesBeforeTheFirstSnapshot() async {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        XCTAssertTrue(f.model.offerReady)
        f.model.toggleRecording()
        XCTAssertFalse(f.model.offer.visible)
        f.agent.send()
        await f.finishHold()
        XCTAssertEqual(f.sends, 0)
    }

    @MainActor func testUnknownCaptureBlocksPresentationAndTheEndOfAHold() async {
        let f = OfferFixture()
        f.capture = "bad"
        await f.poller.tick(urgent: true)
        XCTAssertEqual(f.reads, 0)
        f.capture = #"{"phase":"idle","elapsedMs":0}"#
        await f.poller.tick(urgent: true)
        f.agent.send()
        XCTAssertTrue(f.model.offer.holding)
        f.capture = "bad"
        await f.finishHold()
        XCTAssertEqual(f.sends, 0)
        XCTAssertFalse(f.model.offer.holding)
    }

    @MainActor func testUnknownCaptureHidesTheCachedShareBadge() async {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        XCTAssertNotNil(f.model.snap.notesReady)
        f.capture = "bad"
        await f.poller.tick(urgent: true)
        XCTAssertNil(f.model.snap.notesReady)
        XCTAssertFalse(f.model.offer.visible)
    }

    @MainActor func testLostShownReplyUsesTheSameLeaseEvenIfRecentIsEmpty() async {
        let f = OfferFixture()
        f.onShown = { $0 == 1 ? "" : #"{"ok":true}"# }
        await f.poller.tick(urgent: true)
        f.list = false
        await f.poller.tick(urgent: true)
        XCTAssertTrue(f.model.offerReady && f.model.offer.visible)
        XCTAssertEqual(f.reads, 1)
        XCTAssertEqual(f.shown, 2)
        XCTAssertEqual(f.sends, 0)
    }

    @MainActor func testLockAndUnlockDuringShownRedisplaysBeforeSettling() async {
        let f = OfferFixture()
        f.onShown = { [unowned f] count in
            if count == 1 {
                var locked = OfferSession()
                locked.locked = true
                f.agent.updateSession(locked)
                f.agent.updateSession(OfferSession())
            }
            return #"{"ok":true}"#
        }
        await f.poller.tick(urgent: true)
        f.list = false
        await f.poller.tick(urgent: true)
        XCTAssertTrue(f.model.offerReady && f.model.offer.visible)
        XCTAssertEqual(f.reads, 1)
        XCTAssertEqual(f.shown, 2)
    }

    @MainActor func testCallDetectedBetweenScheduledScans() async throws {
        let f = OfferFixture()
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let previous = getenv("ARCA_NOTCH_FAKE_MIC").map { String(cString: $0) }
        setenv("ARCA_NOTCH_FAKE_MIC", url.path, 1)
        defer {
            if let previous { setenv("ARCA_NOTCH_FAKE_MIC", previous, 1) } else { unsetenv("ARCA_NOTCH_FAKE_MIC") }
            try? FileManager.default.removeItem(at: url)
        }
        let agent = MeetingAgent(daemon: f.daemon, model: f.model)
        XCTAssertFalse(agent.inCall)
        try "us.zoom.xos".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertTrue(agent.inCall)
    }

    @MainActor func testSleepStateUsesTheNotchDisplayNumber() async {
        let description = [NSDeviceDescriptionKey("NSScreenNumber"): NSNumber(value: 42)]
        XCTAssertTrue(notchDisplayAsleep(description) { $0 == 42 })
        XCTAssertFalse(notchDisplayAsleep(description) { $0 == 7 })
        XCTAssertTrue(notchDisplayAsleep([:]) { _ in false })
    }

    #if DEBUG
    @MainActor func testLegacyRetryEventCannotSubmitAnotherRequest() async {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        f.agent.press("offer.send")
        await f.finishHold()
        XCTAssertEqual(f.sends, 1)
        guard case .done(let result)? = f.model.offer.phase else { return XCTFail("missing result") }
        XCTAssertEqual(result.outcome, "partial")
        f.agent.press("offer.retry")
        f.agent.press("offer.send")
        await f.finishHold()
        XCTAssertEqual(f.sends, 1)
        XCTAssertEqual(f.model.offer.phase, .done(result))
    }
    #endif
}
