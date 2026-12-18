import AppKit
import XCTest
@testable import NotchCore

// The meeting prompt (which call, asked once) and the meeting-window snapshots (which window,
// how often, which change counts), without a screen.
final class MeetingTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_800_000_000)

    func testMeetingAppsMatchTheirMicrophoneHelpers() {
        XCTAssertEqual(meetingApp(micBundle: "us.zoom.xos")?.label, "Zoom")
        XCTAssertEqual(meetingApp(micBundle: "com.google.Chrome.helper")?.label, "Chrome")
        XCTAssertEqual(meetingApp(micBundle: "com.apple.WebKit.GPU")?.label, "Safari")
        XCTAssertEqual(meetingApp(micBundle: "com.apple.FaceTime")?.label, "FaceTime")
        XCTAssertNil(meetingApp(micBundle: "com.apple.VoiceMemos"))
        XCTAssertEqual(MeetingWatch.calls(micBundles: ["com.apple.Music", "com.google.Chrome.helper", "us.zoom.xos", "us.zoom.CptHost"]),
                       ["Zoom", "Chrome"], "one call per app, table order")
    }

    func testAsksOncePerCallAndAgainForTheNextCall() {
        var watch = MeetingWatch()
        // The first look only learns what is already going on.
        XCTAssertNil(watch.scan(calls: ["Zoom"], now: t0, enabled: true, recording: false), "a call running when Arca starts is not asked about")
        XCTAssertNil(watch.scan(calls: [], now: t0 + 3, enabled: true, recording: false))
        XCTAssertEqual(watch.scan(calls: ["FaceTime"], now: t0 + 6, enabled: true, recording: false), "FaceTime")
        for n in 1...20 { XCTAssertNil(watch.scan(calls: ["FaceTime"], now: t0 + 6 + Double(n) * 3, enabled: true, recording: false), "no re-ask") }
        // A short drop (mute, reconnect) is the same call.
        XCTAssertNil(watch.scan(calls: [], now: t0 + 100, enabled: true, recording: false))
        XCTAssertNil(watch.scan(calls: ["FaceTime"], now: t0 + 160, enabled: true, recording: false))
        // Gone for longer than the gap: the next call is asked about.
        XCTAssertEqual(watch.scan(calls: ["FaceTime"], now: t0 + 160 + MeetingWatch.gap + 1, enabled: true, recording: false), "FaceTime")
    }

    func testNoPromptWhileOffOrAlreadyRecording() {
        var watch = MeetingWatch()
        XCTAssertNil(watch.scan(calls: [], now: t0, enabled: true, recording: false))
        XCTAssertNil(watch.scan(calls: ["Zoom"], now: t0 + 3, enabled: false, recording: false), "setting off")
        XCTAssertNil(watch.scan(calls: ["Zoom"], now: t0 + 6, enabled: true, recording: false), "a call that started while off stays quiet")
        XCTAssertNil(watch.scan(calls: ["Teams"], now: t0 + 9, enabled: true, recording: true), "already listening")
        XCTAssertNil(watch.scan(calls: ["Teams"], now: t0 + 12, enabled: true, recording: false), "that call was handled by the recording")
        XCTAssertEqual(watch.scan(calls: ["Teams", "Discord"], now: t0 + 15, enabled: true, recording: false), "Discord")
    }

    func testThePromptReadsLikeArca() {
        XCTAssertEqual(Copy(korean: true).meetingAsk, "회의 중인 것 같아요. Arca가 들을까요?")
        XCTAssertEqual(Copy(korean: true).meetingListen, "들어 줘")
        XCTAssertEqual(Copy(korean: true).meetingSkip, "이번엔 괜찮아")
        XCTAssertEqual(Copy(korean: false).meetingAsk, "Looks like a meeting. Should Arca listen?")
    }

    func testTheSettingTravelsOnThePipe() {
        let config = readInbound(#"{"type":"config","port":4000,"bearer":"abc","art":"/tmp","language":"ko","askMeetings":false}"#)
        guard case .config(let launch)? = config else { return XCTFail("no config") }
        XCTAssertFalse(launch.askMeetings)
        guard case .config(let defaults)? = readInbound(#"{"type":"config","port":4000,"bearer":"abc","art":"/tmp"}"#) else { return XCTFail() }
        XCTAssertTrue(defaults.askMeetings, "on by default")
        XCTAssertEqual(readInbound(#"{"type":"ask-meetings","value":true}"#), .askMeetings(true))
        XCTAssertNil(readInbound(#"{"type":"ask-meetings","value":"yes"}"#))
    }

    // MARK: Snapshots

    private func window(_ id: UInt32, _ bundle: String, _ title: String, _ w: Double = 1200, _ h: Double = 800, layer: Int = 0) -> WindowInfo {
        WindowInfo(id: id, bundle: bundle, title: title, width: w, height: h, layer: layer)
    }

    func testOnlyTheMeetingWindowIsCaptured() {
        let zoom = meetingApps.first { $0.label == "Zoom" }!
        let chrome = meetingApps.first { $0.label == "Chrome" }!
        let windows = [
            window(1, "us.zoom.xos", "Zoom Meeting", 1400, 900),
            window(2, "us.zoom.xos", "", 300, 160),
            window(3, "us.zoom.xos", "floating", 1600, 1000, layer: 3),
            window(4, "com.google.Chrome", "Inbox (3) - Gmail", 1800, 1100),
            window(5, "com.google.Chrome", "Meet - Weekly sync", 1500, 950),
            window(6, "com.apple.Notes", "Zoom notes", 2000, 1200),
        ]
        XCTAssertEqual(meetingWindow(zoom, in: windows)?.id, 1, "the largest ordinary window of the app")
        XCTAssertEqual(meetingWindow(chrome, in: windows)?.id, 5, "a browser only by a call-like title, never the inbox")
        XCTAssertNil(meetingWindow(chrome, in: Array(windows.prefix(4))), "no call tab: nothing")
        let slack = meetingApps.first { $0.label == "Slack" }!
        XCTAssertNil(meetingWindow(slack, in: [window(7, "com.tinyspeck.slackmacgap", "general - Team")]))
        XCTAssertEqual(meetingWindow(slack, in: [window(8, "com.tinyspeck.slackmacgap", "Huddle: design")])?.id, 8)
    }

    func testTheFirstSnapshotThenOnlyChangesNoCloserThanTheFloor() {
        var plan = SnapshotPlan()
        let a = [UInt8](repeating: 40, count: 144)
        var b = a; for i in 0..<20 { b[i] = 200 }          // 14% of cells: a new slide
        var tiny = a; for i in 0..<5 { tiny[i] = 200 }      // 3%: the speaker tile moved
        XCTAssertTrue(plan.wants(thumb: a, now: t0), "always one at the start")
        plan.took(thumb: a, at: t0)
        XCTAssertFalse(plan.wants(thumb: b, now: t0 + 10), "floor: never closer than 30 s")
        XCTAssertFalse(plan.wants(thumb: a, now: t0 + 40), "same picture")
        XCTAssertFalse(plan.wants(thumb: tiny, now: t0 + 40), "below the change threshold")
        XCTAssertTrue(plan.wants(thumb: b, now: t0 + 40))
        XCTAssertTrue(plan.wants(thumb: a, now: t0 + 5, manual: true), "📸 ignores the plan")
        // Small drifts do not pile up into a change: they are measured from the last kept picture.
        plan.took(thumb: b, at: t0 + 40)
        XCTAssertFalse(plan.wants(thumb: b, now: t0 + 400))
    }

    func testAMovingVideoGridSettlesNearOneAMinute() {
        var plan = SnapshotPlan()
        var kept = 0
        // Every 10 s the picture is completely different, for an hour.
        for step in 0..<360 {
            let now = t0 + Double(step) * 10
            let thumb = [UInt8](repeating: step.isMultiple(of: 2) ? 10 : 240, count: 144)
            if plan.wants(thumb: thumb, now: now) { plan.took(thumb: thumb, at: now); kept += 1 }
        }
        XCTAssertLessThanOrEqual(kept, 60 + SnapshotPlan.maxPerWindow, "about one a minute")
        XCTAssertGreaterThanOrEqual(kept, 55)
        for window in stride(from: 0.0, to: 3600, by: 60) {
            let inside = plan.taken.filter { $0.timeIntervalSince(t0 + window) >= 0 && $0.timeIntervalSince(t0 + window) < SnapshotPlan.window }
            XCTAssertLessThanOrEqual(inside.count, SnapshotPlan.maxPerWindow)
        }
    }

    func testSnapshotsRunOnlyInALiveRecordingWithPermissionAndAWindow() {
        let live = Capture(phase: "recording", elapsedMs: 1000, sessionId: "s")
        XCTAssertTrue(snapshotsLive(capture: live, permission: true, window: true))
        XCTAssertFalse(snapshotsLive(capture: nil, permission: true, window: true), "no recording the person accepted")
        XCTAssertFalse(snapshotsLive(capture: Capture(phase: "paused", elapsedMs: 1000, sessionId: "s"), permission: true, window: true))
        XCTAssertFalse(snapshotsLive(capture: live, permission: false, window: true), "Screen Recording denied: audio goes on alone")
        XCTAssertFalse(snapshotsLive(capture: live, permission: true, window: false))
    }

    func testAThumbnailJpegAndTextFromARenderedSlide() throws {
        let canvas = NSImage(size: NSSize(width: 1920, height: 1080), flipped: true) { rect in
            NSColor.white.setFill(); rect.fill()
            let attributes: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 72, weight: .bold), .foregroundColor: NSColor.black]
            ("Q3 Roadmap Review" as NSString).draw(at: NSPoint(x: 120, y: 200), withAttributes: attributes)
            return true
        }
        let image = try XCTUnwrap(canvas.cgImage(forProposedRect: nil, context: nil, hints: nil))
        XCTAssertEqual(thumbnail(image).count, thumbWidth * thumbHeight)
        let size = snapshotSize(width: 3840, height: 2160)
        XCTAssertEqual(size.width, 1600); XCTAssertEqual(size.height, 900)
        XCTAssertEqual(snapshotSize(width: 800, height: 600).width, 800, "never upscaled")
        let data = try XCTUnwrap(jpeg(image))
        XCTAssertEqual(Array(data.prefix(3)), [0xFF, 0xD8, 0xFF])
        XCTAssertTrue(recognizeText(image).contains("Roadmap"))
        let body = try XCTUnwrap(snapshotBody(jpeg: data, text: "Q3"))
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: body) as? [String: String])
        XCTAssertEqual(object["text"], "Q3")
        XCTAssertEqual(Data(base64Encoded: object["jpeg"]!), data)
        XCTAssertNil(snapshotBody(jpeg: Data(), text: ""))
    }
}
