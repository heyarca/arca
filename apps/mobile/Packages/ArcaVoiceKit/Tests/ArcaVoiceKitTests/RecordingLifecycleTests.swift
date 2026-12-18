import Testing
import Foundation
import ArcaVoiceCore

/// 11-05 23:29, from the phone's own capture trace: a stop on the island,
/// then six more taps in nine seconds. The island button was a toggle, so
/// taps that landed after the stop started new recordings, two of them at
/// once; one capture was never referenced again and kept the mic open, and
/// the Lock Screen kept a counting "recording" face from an activity iOS had
/// already ended.
@Suite struct RecordingLifecycleTests {
    let now = Date(timeIntervalSince1970: 1_793_888_951)

    // MARK: - Stop buttons only stop

    @Test func stopButtonNeverStartsARecording() {
        for phase in [RecordingControl.Phase.idle, .starting, .recording, .stopping] {
            let decision = RecordingControl.decide(.stop, phase: phase, lastStopAt: nil, now: now)
            #expect(decision != .start, "stop in \(phase) must not start")
        }
    }

    @Test func stopWithNothingRecordingClearsTheStuckActivity() {
        #expect(RecordingControl.decide(.stop, phase: .idle, lastStopAt: nil, now: now) == .cleanUpOnly)
    }

    @Test func stopWhileTheMicIsOpeningClosesItOnceOpen() {
        #expect(RecordingControl.decide(.stop, phase: .starting, lastStopAt: nil, now: now) == .stopAfterStart)
    }

    @Test func stopWhileRecordingStops() {
        #expect(RecordingControl.decide(.stop, phase: .recording, lastStopAt: nil, now: now) == .stop)
        #expect(RecordingControl.decide(.toggle, phase: .recording, lastStopAt: nil, now: now) == .stop)
    }

    // MARK: - No second capture

    @Test func noSecondStartWhileOneIsOpeningOrRunning() {
        for phase in [RecordingControl.Phase.starting, .recording, .stopping] {
            #expect(RecordingControl.decide(.start, phase: phase, lastStopAt: nil, now: now) == .ignore)
            #expect(RecordingControl.decide(.toggle, phase: phase, lastStopAt: nil, now: now) != .start)
        }
    }

    @Test func aTapRightAfterAStopIsNotANewRecording() {
        let justStopped = now.addingTimeInterval(-0.8)
        #expect(RecordingControl.decide(.start, phase: .idle, lastStopAt: justStopped, now: now) == .ignore)
        #expect(RecordingControl.decide(.toggle, phase: .idle, lastStopAt: justStopped, now: now) == .ignore)
        // A deliberate new recording a little later still works.
        let earlier = now.addingTimeInterval(-(RecordingControl.restartCooldown + 0.1))
        #expect(RecordingControl.decide(.start, phase: .idle, lastStopAt: earlier, now: now) == .start)
        #expect(RecordingControl.decide(.start, phase: .idle, lastStopAt: nil, now: now) == .start)
    }

    /// Replays the 23:29 tap burst through the rules: stop, then taps every
    /// ~1.2 s on the same stop button. Nothing may start.
    @Test func replayOfTheElevenFiveTapBurstStartsNothing() {
        var phase = RecordingControl.Phase.recording
        var lastStop: Date?
        var starts = 0
        let taps = [0.0, 1.9, 3.3, 4.1, 5.0, 5.9, 9.0]
        for offset in taps {
            let at = now.addingTimeInterval(offset)
            switch RecordingControl.decide(.stop, phase: phase, lastStopAt: lastStop, now: at) {
            case .stop, .stopAfterStart:
                phase = .idle
                lastStop = at
            case .start:
                starts += 1
                phase = .recording
            case .cleanUpOnly, .ignore:
                break
            }
        }
        #expect(starts == 0)
        #expect(phase == .idle)
    }

    // MARK: - Live Activity reconciliation

    typealias Snap = LiveActivityPlanner.Snapshot

    @Test func stopEndsEveryRecordingActivity() {
        let plan = LiveActivityPlanner.reconcile([
            Snap(id: "rec", isAlive: true, isRecording: true),
            Snap(id: "rec-2", isAlive: true, isRecording: true),
        ], actuallyRecording: false)
        #expect(plan.keep == nil)
        #expect(Set(plan.end) == ["rec", "rec-2"])
        #expect(plan.needsRequest)
    }

    @Test func anActivityIOSAlreadyEndedIsNeverAdopted() {
        // The old code adopted the first activity in the list, ended or not,
        // and every update to it was silently dropped.
        let plan = LiveActivityPlanner.reconcile([
            Snap(id: "ended-recording", isAlive: false, isRecording: true),
        ], actuallyRecording: true)
        #expect(plan.keep == nil)
        #expect(plan.end == ["ended-recording"])
        #expect(plan.needsRequest)
    }

    @Test func launchCleanupEndsOrphansFromAPreviousRun() {
        let plan = LiveActivityPlanner.reconcile([
            Snap(id: "old-recording", isAlive: true, isRecording: true),
            Snap(id: "companion", isAlive: true, isRecording: false),
            Snap(id: "older-companion", isAlive: true, isRecording: false),
        ], actuallyRecording: false)
        #expect(plan.keep == "companion")
        #expect(Set(plan.end) == ["old-recording", "older-companion"])
    }

    @Test func aResumedRecordingKeepsItsActivity() {
        let plan = LiveActivityPlanner.reconcile([
            Snap(id: "companion", isAlive: true, isRecording: false),
            Snap(id: "rec", isAlive: true, isRecording: true),
        ], actuallyRecording: true)
        #expect(plan.keep == "rec")
        #expect(plan.end == ["companion"])
    }

    @Test func atMostOneActivitySurvives() {
        let many = (0..<5).map { Snap(id: "a\($0)", isAlive: true, isRecording: $0 % 2 == 0) }
        for recording in [true, false] {
            let plan = LiveActivityPlanner.reconcile(many, actuallyRecording: recording)
            #expect(plan.end.count == many.count - (plan.keep == nil ? 0 : 1))
            #expect(!plan.end.contains(plan.keep ?? "-"))
        }
    }

    @Test func aRecordingFaceGoesStaleQuicklyWithoutTheApp() {
        let stale = LiveActivityPlanner.staleDate(recording: true, now: now)
        #expect(stale.timeIntervalSince(now) <= 15 * 60)
        // The heartbeat re-ups well before that.
        #expect(LiveActivityPlanner.recordingHeartbeat * 2 < LiveActivityPlanner.recordingStaleAfter)
        #expect(LiveActivityPlanner.staleDate(recording: false, now: now).timeIntervalSince(now) == 8 * 3600)
    }
}
