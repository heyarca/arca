import AppKit
import XCTest
@testable import NotchCore
@testable import ArcaNotch

/// Only this test's ephemeral sessions use this transport. No request leaves the process.
private final class FixtureProtocol: URLProtocol, @unchecked Sendable {
    @MainActor static var handle: (String) -> String = { _ in "{}" }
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
                XCTAssertEqual((payload as? [String: String])?["lease"], "one")
            }
            let data = Data(Self.handle(url.path).utf8)
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)!,
                                cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: data)
            client?.urlProtocolDidFinishLoading(self)
        }
    }
    override func stopLoading() {}
}

@MainActor
private final class OfferFixture {
    let model = NotchModel(geometry: .init(screenWidth: 1280, safeTop: 0, leftWidth: nil, rightWidth: nil)) { _ in }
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

    init() {
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [FixtureProtocol.self]
        daemon = Daemon(port: 1, bearer: "fixture", configuration: config)
        agent = OfferAgent(daemon: daemon, model: model)
        poller = Poller(daemon: daemon, model: model)
        model.offers = agent
        agent.visible = { true }
        agent.clock = { [unowned self] in self.now }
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
            return #"{"offer":{"id":"m","title":"Plan","summary":"Ship","mode":"send","emails":["a@example.org"],"missing":[],"canConnect":false,"fingerprint":"a","text":"Ship","itemCount":1},"lease":"one"}"#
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
    @MainActor func testRecordingCancelsAHeldClick() async {
        let f = OfferFixture()
        await f.poller.tick(urgent: true)
        f.agent.send()
        XCTAssertTrue(f.model.offer.holding)
        f.agent.recordingStarted()
        await f.finishHold()
        XCTAssertFalse(f.model.offer.visible)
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
