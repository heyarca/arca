import XCTest
@testable import NotchCore

final class StatusTests: XCTestCase {
    private let now = parseDate("2026-12-04T12:00:00Z")!

    private func rows(_ json: String) -> [ThreadRow] {
        decodeThreads(Data(json.utf8))!
    }

    func testIdleWhenNothingNeedsAnything() {
        let threads = rows(#"[{"id":"a","title":"Old","status":"idle"},{"id":"b"}]"#)
        let snap = snapshot(threads: threads, capture: nil, notes: nil, share: nil, now: now)
        XCTAssertEqual(snap.mood, .idle)
        XCTAssertTrue(snap.runs.isEmpty)
    }

    func testRunningChatThinks() {
        let threads = rows(#"[{"id":"a","title":"Build","status":"running"}]"#)
        let snap = snapshot(threads: threads, capture: nil, notes: nil, share: nil, now: now)
        XCTAssertEqual(snap.mood, .thinking)
        XCTAssertEqual(snap.runs, [RunItem(id: "a", title: "Build", status: .working)])
        XCTAssertEqual(snap.busy, 1)
    }

    func testBlockedOnAnotherThreadIsNotWorking() {
        let threads = rows(#"[{"id":"a","status":"running","blockedOnThreadWait":true}]"#)
        XCTAssertEqual(snapshot(threads: threads, capture: nil, notes: nil, share: nil, now: now).mood, .idle)
    }

    func testApprovalAndQuestionNeedYouAndOutrankWork() {
        let threads = rows("""
        [{"id":"w","status":"running"},
         {"id":"q","status":"waiting","pendingRuntimeRequest":{"kind":"user_input","createdAt":"2026-12-04T11:00:00Z"}},
         {"id":"p","status":"running","pendingRuntimeRequest":{"kind":"command_approval"}},
         {"id":"auth","status":"idle","pendingRuntimeRequest":{"kind":"auth_refresh"}}]
        """)
        let snap = snapshot(threads: threads, capture: nil, notes: nil, share: nil, now: now)
        XCTAssertEqual(snap.mood, .needsYou)
        XCTAssertEqual(snap.needs, 2)
        XCTAssertEqual(snap.runs.map(\.status), [.input, .approval, .working])
    }

    func testARunningThreadWaitingInItsDetailNeedsYou() throws {
        // The real engine list: running, no pendingRuntimeRequest. The detail has the approval.
        let threads = rows(#"[{"id":"a","title":"Deploy","status":"running","pendingRuntimeRequest":null}]"#)
        let detail = try JSONDecoder().decode(ThreadWaits.self, from: Data("""
        {"status":"running","pendingApprovals":[{"kind":"command","prompt":"touch x","requestId":"r1","options":[]}],"pendingQuestions":[]}
        """.utf8))
        XCTAssertEqual(detail.status, .approval)
        let snap = snapshot(threads: threads, asking: ["a": .approval], capture: nil, notes: nil, share: nil, now: now)
        XCTAssertEqual(snap.mood, .needsYou)
        XCTAssertEqual(snap.runs, [RunItem(id: "a", title: "Deploy", status: .approval)])
        let question = try JSONDecoder().decode(ThreadWaits.self, from: Data(#"{"pendingApprovals":[],"pendingQuestions":[{"requestId":"q","questions":[{"id":"1"}]}]}"#.utf8))
        XCTAssertEqual(question.status, .input)
        XCTAssertNil(try JSONDecoder().decode(ThreadWaits.self, from: Data(#"{"pendingApprovals":[],"pendingQuestions":[]}"#.utf8)).status)
        XCTAssertNil(try JSONDecoder().decode(ThreadWaits.self, from: Data(#"{"id":"old daemon"}"#.utf8)).status)
    }

    func testUnreadResultCelebratesAndOldResultDoesNot() {
        let unread = rows(#"[{"id":"a","status":"idle","lastVisitedAt":"2026-12-04T10:00:00Z","latestRun":{"status":"completed","completedAt":"2026-12-04T11:00:00Z"}}]"#)
        XCTAssertEqual(snapshot(threads: unread, capture: nil, notes: nil, share: nil, now: now).mood, .celebrate)
        let seen = rows(#"[{"id":"a","status":"idle","lastVisitedAt":"2026-12-04T11:30:00Z","latestRun":{"status":"completed","completedAt":"2026-12-04T11:00:00Z"}}]"#)
        XCTAssertEqual(snapshot(threads: seen, capture: nil, notes: nil, share: nil, now: now).mood, .idle)
        // Never visited: old news, like the sidebar.
        let never = rows(#"[{"id":"a","status":"idle","latestRun":{"status":"completed","completedAt":"2026-12-04T11:00:00Z"}}]"#)
        XCTAssertEqual(snapshot(threads: never, capture: nil, notes: nil, share: nil, now: now).mood, .idle)
    }

    func testUnseenFailureNeedsYou() {
        let threads = rows(#"[{"id":"a","status":"failed","latestRun":{"status":"failed","completedAt":"2026-12-04T11:00:00Z"}}]"#)
        let snap = snapshot(threads: threads, capture: nil, notes: nil, share: nil, now: now)
        XCTAssertEqual(snap.mood, .needsYou)
        XCTAssertEqual(snap.runs.first?.status, .failed)
    }

    func testSubagentsArchivedAndSnoozedThreadsStayOut() {
        let threads = rows("""
        [{"id":"child","status":"running","lineage":{"relationshipToParent":"subagent"}},
         {"id":"old","status":"running","archived":true},
         {"id":"later","status":"idle","snoozedUntil":"2026-12-05T00:00:00Z","snoozedAt":"2026-12-04T09:00:00Z",
          "lastVisitedAt":"2026-12-04T08:00:00Z","latestRun":{"status":"completed","completedAt":"2026-12-04T08:30:00Z"}}]
        """)
        XCTAssertEqual(snapshot(threads: threads, capture: nil, notes: nil, share: nil, now: now).mood, .idle)
    }

    func testRecordingListensUnlessSomethingNeedsYou() {
        let capture = try! JSONDecoder().decode(Capture.self, from: Data(#"{"phase":"recording","elapsedMs":65000,"sessionId":"x","recoverable":false}"#.utf8))
        let busy = rows(#"[{"id":"w","status":"running"}]"#)
        let snap = snapshot(threads: busy, capture: capture, notes: nil, share: nil, now: now)
        XCTAssertEqual(snap.mood, .listening)
        XCTAssertEqual(snap.capture?.elapsedMs, 65000)
        XCTAssertNil(snap.capture?.systemAudio)
        let idle = try! JSONDecoder().decode(Capture.self, from: Data(#"{"phase":"idle","elapsedMs":0,"sessionId":null,"recoverable":true}"#.utf8))
        XCTAssertNil(snapshot(threads: [], capture: idle, notes: nil, share: nil, now: now).capture)
        let asking = rows(#"[{"id":"q","pendingRuntimeRequest":{"kind":"command_approval"}}]"#)
        XCTAssertEqual(snapshot(threads: asking, capture: capture, notes: nil, share: nil, now: now).mood, .needsYou)
        // The whole recording counts, from the click until it is saved. Only its clock stands still.
        for (phase, waiting) in [("starting", false), ("paused", true), ("recovering", true), ("stopping", false)] {
            let other = try! JSONDecoder().decode(Capture.self, from: Data(#"{"phase":"\#(phase)","elapsedMs":0,"sessionId":"x","recoverable":false,"systemAudio":null}"#.utf8))
            XCTAssertEqual(snapshot(threads: [], capture: other, notes: nil, share: nil, now: now).capture, other)
            XCTAssertEqual(other.waiting, waiting)
            XCTAssertEqual(other.starting, phase == "starting")
        }
        XCTAssertTrue(Capture.requested.starting && Capture.requested.active)
        let micOnly = try! JSONDecoder().decode(Capture.self, from: Data(#"{"phase":"recording","elapsedMs":65000,"sessionId":"x","recoverable":false,"systemAudio":false}"#.utf8))
        XCTAssertEqual(micOnly.systemAudio, false)
    }

    func testAMicrophoneWithoutSoundIsSaidBeforeAMissingOtherSide() throws {
        func hints(_ sources: String) throws -> [CaptureHint] {
            let json = #"{"phase":"recording","elapsedMs":65000,"sessionId":"x","recoverable":false\#(sources)}"#
            let capture = try JSONDecoder().decode(Capture.self, from: Data(json.utf8))
            return try XCTUnwrap(snapshot(threads: [], capture: capture, notes: nil, share: nil, now: now).capture).hints
        }
        XCTAssertEqual(try hints(#","systemAudio":false,"microphoneSilent":true"#), [.microphoneSilent, .microphoneOnly])
        XCTAssertEqual(try hints(#","systemAudio":true,"microphoneSilent":true"#), [.microphoneSilent])
        XCTAssertEqual(try hints(#","systemAudio":false,"microphoneSilent":false"#), [.microphoneOnly])
        XCTAssertEqual(try hints(#","systemAudio":true,"microphoneSilent":false"#), [])
        // A daemon that does not say, and a start that is only just asked for.
        XCTAssertEqual(try hints(""), [])
        XCTAssertEqual(Capture.requested.hints, [])
    }

    func testNotesWaitForApprovalOnlyUntilApproved() throws {
        let created = now.timeIntervalSince1970 * 1000 - 3_600_000
        let meetings = try JSONDecoder().decode([MeetingRow].self, from: Data("""
        [{"id":"m1","createdAt":\(created),"phase":"complete","title":"Weekly","tldr":"Ship it"},
         {"id":"m0","createdAt":\(created - 86_400_000 * 2),"phase":"complete","title":"Old","tldr":null},
         {"id":"m2","createdAt":\(created + 1000),"phase":"transcribing","title":null,"tldr":null}]
        """.utf8))
        let candidate = notesCandidate(meetings, now: now)
        XCTAssertEqual(candidate?.id, "m1")
        let waiting = try JSONDecoder().decode(ShareState.self, from: Data(#"{"shared":null,"recipients":["a@b.c"],"gmail":true,"slack":false,"autoSend":true}"#.utf8))
        let snap = snapshot(threads: [], capture: nil, notes: candidate, share: waiting, now: now)
        XCTAssertEqual(snap.notesReady?.id, "m1")
        XCTAssertTrue(snap.canSendNotes)
        let approved = try JSONDecoder().decode(ShareState.self, from: Data(#"{"shared":{"approvedAt":1,"subject":"s","summary":"x","emails":[]},"gmail":true}"#.utf8))
        XCTAssertNil(snapshot(threads: [], capture: nil, notes: candidate, share: approved, now: now).notesReady)
        // No share route on this daemon: nothing is offered.
        XCTAssertNil(snapshot(threads: [], capture: nil, notes: candidate, share: nil, now: now).notesReady)
        XCTAssertNil(notesCandidate(Array(meetings.dropFirst()), now: now))
    }

    func testABadRowDoesNotLoseTheList() {
        let threads = rows(#"[{"id":"a","status":"running"},{"title":"no id"},{"id":7}]"#)
        XCTAssertEqual(threads.map(\.id), ["a"])
        XCTAssertNil(decodeThreads(Data(#"{"code":"unavailable"}"#.utf8)))
    }

    func testFractionalDates() {
        XCTAssertNotNil(parseDate("2026-12-04T11:00:00.123Z"))
        XCTAssertNil(parseDate("yesterday"))
    }
}

final class ProtocolTests: XCTestCase {
    func testConfigNeedsAPortABearerAndAnAbsoluteArtFolder() {
        XCTAssertEqual(readInbound(#"{"type":"config","port":51234,"bearer":"abc123","art":"/Applications/Arca.app/Contents/Resources/notch","language":"ko"}"#),
                       .config(LaunchConfig(port: 51234, bearer: "abc123", art: "/Applications/Arca.app/Contents/Resources/notch", korean: true)))
        XCTAssertNil(readInbound(#"{"type":"config","port":0,"bearer":"x","art":"/a"}"#))
        XCTAssertNil(readInbound(#"{"type":"config","port":80,"bearer":"","art":"/a"}"#))
        XCTAssertNil(readInbound(#"{"type":"config","port":80,"bearer":"a b","art":"/a"}"#))
        XCTAssertNil(readInbound(#"{"type":"config","port":80,"bearer":"x","art":"relative"}"#))
        XCTAssertEqual(readInbound(##"{"type":"config","port":1,"bearer":"x","art":"/a","color":"#F0923C"}"##),
                       .config(LaunchConfig(port: 1, bearer: "x", art: "/a", korean: false, color: "#f0923c")))
        XCTAssertEqual(readInbound(##"{"type":"character","color":"#4a8af7"}"##), .character(color: "#4a8af7"))
        XCTAssertEqual(readInbound(##"{"type":"character","color":null}"##), .character(color: nil))
        XCTAssertNil(readInbound(##"{"type":"character","color":"red"}"##))
        XCTAssertEqual(readInbound(#"{"type":"refresh"}"#), .refresh)
        XCTAssertEqual(readInbound(#"{"type":"language","value":"en"}"#), .language(korean: false))
        XCTAssertNil(readInbound(#"{"type":"language","value":"fr"}"#))
        XCTAssertNil(readInbound("not json"))
        XCTAssertEqual(readInbound(#"{"type":"snapshot","path":"/tmp/a.png","expanded":true}"#), .snapshot(path: "/tmp/a.png", expanded: true))
        XCTAssertNil(readInbound(#"{"type":"snapshot","path":"a.png"}"#))
    }

    func testOutboundLines() {
        XCTAssertEqual(Outbound.toggleWindow.line, #"{"type":"toggle-window"}"#)
        XCTAssertEqual(Outbound.openThread("t1").line, #"{"id":"t1","type":"open-thread"}"#)
        XCTAssertEqual(Outbound.attach(["/tmp/a b.png"]).line, #"{"paths":["/tmp/a b.png"],"type":"attach"}"#)
    }

    func testGeometry() {
        let notch = NotchGeometry(screenWidth: 1512, safeTop: 32, leftWidth: 662, rightWidth: 662)
        XCTAssertEqual(notch, NotchGeometry(screenWidth: 1512, safeTop: 32, leftWidth: 662, rightWidth: 662))
        XCTAssertTrue(notch.hasNotch)
        XCTAssertEqual(notch.notchWidth, 188)
        XCTAssertEqual(notch.notchHeight, 32)
        let flat = NotchGeometry(screenWidth: 2048, safeTop: 0, leftWidth: nil, rightWidth: nil)
        XCTAssertFalse(flat.hasNotch)
        XCTAssertEqual(flat.notchWidth, 0)
    }

    func testBandKeepsCameraClearWhenTheBadgeChanges() {
        let geometry = NotchGeometry(screenWidth: 1728, safeTop: 32, leftWidth: 771, rightWidth: 772)
        for (recording, snapshotting) in [(false, false), (true, false), (true, true)] {
            let (left, right) = geometry.flanks(recording: recording, snapshotting: snapshotting)
            let origin = 864 + geometry.centerOffset - (left + geometry.notchWidth + right) / 2
            XCTAssertEqual(origin + left, 771)
            XCTAssertEqual(origin + left + geometry.notchWidth, 956)
        }
        XCTAssertEqual(geometry.topInset, 0)
        let unavailable = NotchGeometry(screenWidth: 1728, safeTop: 32, leftWidth: nil, rightWidth: nil)
        XCTAssertEqual(unavailable.topInset, 32)
        let external = NotchGeometry(screenWidth: 2048, safeTop: 0, leftWidth: nil, rightWidth: nil)
        XCTAssertEqual(external.topInset, 0)
        XCTAssertEqual(external.flanks(recording: true, snapshotting: false).left, 38)
    }

    func testCopyIsShortAndBilingual() {
        XCTAssertEqual(Copy(korean: true).status(.working), "작업 중")
        XCTAssertEqual(Copy(korean: false).status(.approval), "Needs approval")
        XCTAssertEqual(Copy(korean: true).needs(2), "2개 확인")
    }

    /// Values taken from apps/desktop characterTables(hex) so the notch and the app tint alike.
    func testCharacterTablesMatchTheApp() {
        let orange = characterTables("#f0923c")!
        XCTAssertEqual(orange.r.count, 16)
        for (got, want) in [(orange.r[0], 0.0824), (orange.r[7], 0.9484), (orange.r[15], 0.9957),
                            (orange.g[0], 0.0540), (orange.g[7], 0.6248), (orange.g[15], 0.9689),
                            (orange.b[0], 0.0281), (orange.b[7], 0.3288), (orange.b[15], 0.9443)] {
            XCTAssertEqual(got, want, accuracy: 0.0002)
        }
        XCTAssertNil(characterTables("nope"))
    }
}
