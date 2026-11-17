import Testing
import Foundation
import ArcaVoiceCore

/// The Action Button / "Arca Record" Control / Back Tap is one button that
/// toggles. It must never open a second capture, never start right after a
/// stop (a double press), and its stop must be the user's stop.
@Suite struct ActionButtonToggleTests {
    let now = Date(timeIntervalSince1970: 1_800_000_000)

    @Test func pressWhileIdleStarts() {
        #expect(RecordingControl.decide(.toggle, phase: .idle, lastStopAt: nil, now: now) == .start)
    }

    @Test func pressWhileRecordingStops() {
        #expect(RecordingControl.decide(.toggle, phase: .recording, lastStopAt: nil, now: now) == .stop)
    }

    @Test func pressWhileOpeningOrStoppingDoesNothing() {
        for phase in [RecordingControl.Phase.starting, .stopping] {
            #expect(RecordingControl.decide(.toggle, phase: phase, lastStopAt: nil, now: now) == .ignore)
        }
    }

    @Test func doublePressAfterStopDoesNotRestart() {
        let justStopped = now.addingTimeInterval(-0.5)
        #expect(RecordingControl.decide(.toggle, phase: .idle, lastStopAt: justStopped, now: now) == .ignore)
        let longAgo = now.addingTimeInterval(-(RecordingControl.restartCooldown + 0.1))
        #expect(RecordingControl.decide(.toggle, phase: .idle, lastStopAt: longAgo, now: now) == .start)
    }

    @Test func toggleNeverClearsAStuckActivityOrStopsWhileOpening() {
        // Only the explicit stop button may end a start in flight or clean up.
        for phase in [RecordingControl.Phase.idle, .starting, .recording, .stopping] {
            let d = RecordingControl.decide(.toggle, phase: phase, lastStopAt: nil, now: now)
            #expect(d != .cleanUpOnly && d != .stopAfterStart)
        }
    }

    // MARK: - Hands-free talk turn

    @Test func talkStopsAfterAPauseFollowingWords() {
        let start = now.addingTimeInterval(-5)
        #expect(!VoiceReply.listeningDone(heard: "내일 일정", startedAt: start, lastChangeAt: now.addingTimeInterval(-1), now: now))
        #expect(VoiceReply.listeningDone(heard: "내일 일정", startedAt: start, lastChangeAt: now.addingTimeInterval(-2), now: now))
    }

    @Test func talkGivesUpOnSilenceAndHasAHardCap() {
        #expect(!VoiceReply.listeningDone(heard: " ", startedAt: now.addingTimeInterval(-6), lastChangeAt: now, now: now))
        #expect(VoiceReply.listeningDone(heard: "", startedAt: now.addingTimeInterval(-7), lastChangeAt: now, now: now))
        #expect(VoiceReply.listeningDone(heard: "계속 말하는 중", startedAt: now.addingTimeInterval(-30), lastChangeAt: now, now: now))
    }
}
