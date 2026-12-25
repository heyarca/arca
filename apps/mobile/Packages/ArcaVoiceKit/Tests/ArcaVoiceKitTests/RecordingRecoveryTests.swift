import Testing
import Foundation
import ArcaVoiceKit

/// The rules that decide whether an interrupted recording ever gets finished.
/// Each case here is a way a session became permanently invisible in the field.
@Suite struct SessionRecoveryTests {
    @Test(arguments: [
        ("녹음에 소리가 전혀 들어오지 않았어요. 맥의 입력 장치가 가상 장치(BlackHole·Zoom/Teams 오디오 등)로 잡혀 있었을 가능성이 커요 — 시스템 설정 › 사운드 › 입력을 확인해주세요. 이 녹음은 복구할 수 없어요.", true),
        ("No sound reached this recording. The Mac's input device was most likely a virtual one (BlackHole, a Zoom/Teams audio device) — check System Settings › Sound › Input. This recording can't be recovered.", true),
        ("녹음에 소리가 들어오지 않았어요. 이 녹음은 복구할 수 없어요. 시스템 설정 › 사운드 › 입력에서 BlackHole이나 Zoom/Teams 같은 가상 장치가 골라져 있는지 확인해주세요.", true),
        ("No sound reached this recording, and it can't be recovered. In System Settings › Sound › Input, check whether a virtual device like BlackHole or Zoom/Teams audio is selected.", true),
        ("받아쓰기는 끝났고 요약만 아직이에요 (회의록을 쓰는 중). 곧 다시 시도해요.", false),
        ("The transcript is done; only the summary is still pending (writing the notes). I'll retry soon.", false),
        ("High-quality pass failed: the network went away", false),
        ("고품질 패스 실패", false),
        ("저장 전에 앱이 꺼져서 이 녹음의 오디오가 남지 않았어요.", false),
        ("Email send failed", false),
    ])
    func recognizesStoredSilentRecordingWording(_ message: String, expected: Bool) {
        #expect(SessionRecovery.isStoredSilentRecordingError(message) == expected)
    }

    @Test func retriesSessionStrandedInProcessingWithNoErrorText() {
        // The app was killed mid-pass, so it never got to write down why. The
        // old error-string match saw nothing here and the session sat forever.
        #expect(SessionRecovery.needsFinalPass(
            state: .processing, processingError: nil, hasAudio: true))
    }

    @Test func retriesSessionThatRecordedAnError() {
        #expect(SessionRecovery.needsFinalPass(
            state: .ready,
            processingError: "High-quality pass failed: the network went away",
            hasAudio: true))
        #expect(SessionRecovery.needsFinalPass(
            state: .ready, processingError: "고품질 패스 실패", hasAudio: true))
    }

    @Test func retriesFailedSessions() {
        #expect(SessionRecovery.needsFinalPass(
            state: .failed, processingError: nil, hasAudio: true))
    }

    @Test func leavesFinishedAndAudiolessSessionsAlone() {
        #expect(!SessionRecovery.needsFinalPass(
            state: .ready, processingError: nil, hasAudio: true))
        // No audio on disk means nothing to redo the pass from.
        #expect(!SessionRecovery.needsFinalPass(
            state: .processing, processingError: nil, hasAudio: false))
        #expect(!SessionRecovery.needsFinalPass(
            state: .ready, processingError: "Email send failed", hasAudio: true))
    }

    @Test func recordingStateIsOnlyTrustedForTheActiveRecording() {
        #expect(SessionRecovery.isStrandedRecording(
            state: .recording, directoryName: "abc", activeDirectoryName: nil))
        #expect(SessionRecovery.isStrandedRecording(
            state: .recording, directoryName: "abc", activeDirectoryName: "xyz"))
        #expect(!SessionRecovery.isStrandedRecording(
            state: .recording, directoryName: "abc", activeDirectoryName: "abc"))
        #expect(!SessionRecovery.isStrandedRecording(
            state: .processing, directoryName: "abc", activeDirectoryName: nil))
    }

    @Test func findsAudioDirectoriesNoRowPointsAt() {
        let orphans = SessionRecovery.orphanDirectories(
            onDisk: ["kept", "lost-b", "lost-a"], known: ["kept", "gone-from-disk"])
        #expect(orphans == ["lost-a", "lost-b"])
    }

    /// Notes from the draft can only be improved by the cloud. Asking it again
    /// after a refusal used to send the whole recording every time.
    @Test(arguments: [
        // notes, only notes owed, cloud picked, cloud usable
        (false, false, true, false, true),
        (true, false, true, false, false),
        (true, false, true, true, true),
        // The words are there and what is left needs no minutes.
        (true, true, true, false, true),
        // Picked "on this device" in the meantime.
        (true, false, false, false, true),
    ])
    func retriesOnlyWhatAnotherPassCanImprove(_ hasNotes: Bool, _ owesOnlyNotes: Bool, _ usesCloud: Bool,
                                              _ cloudIsUsable: Bool, _ expected: Bool) {
        #expect(SessionRecovery.isWorthRetrying(hasNotes: hasNotes, owesOnlyNotes: owesOnlyNotes,
                                                usesCloud: usesCloud, cloudIsUsable: cloudIsUsable) == expected)
    }

    @Test func silenceIsJudgedByEachFilesOwnLength() {
        func isSilent(_ files: (bytes: Int, seconds: TimeInterval)...) -> Bool {
            SessionRecovery.isDigitallySilent(files.map { .init(bytes: $0.bytes, seconds: $0.seconds) })
        }
        // An hour of zeros on both channels, at what AAC spends on silence.
        #expect(isSilent((1_150_000, 3_600), (1_000_000, 3_600)))
        // One channel heard something.
        #expect(!isSilent((1_150_000, 3_600), (14_400_000, 3_600)))
        // Ten minutes of speech from a recording that ran for an hour on the
        // clock, alone and beside a channel with nothing in it.
        #expect(!isSilent((2_400_000, 600)))
        #expect(!isSilent((1_150_000, 3_600), (2_400_000, 600)))
        // Too short to tell, and nothing at all.
        #expect(!isSilent((900, 2)))
        #expect(!isSilent((0, 3_600)))
        #expect(!isSilent())
    }

    @Test func liveTranscriptStandsInOnlyWhenItCoversTheRecording() {
        // Covers the whole meeting — re-running the same on-device model over the
        // file would be duplicated work.
        #expect(SessionRecovery.liveTranscriptCovers(
            duration: 600, lastSegmentEnd: 590, hasText: true))
        // Died a minute in: the file pass has real work left to do.
        #expect(!SessionRecovery.liveTranscriptCovers(
            duration: 600, lastSegmentEnd: 60, hasText: true))
        #expect(!SessionRecovery.liveTranscriptCovers(
            duration: 600, lastSegmentEnd: 600, hasText: false))
        // Unmeasurable duration (a truncated container) can't be tested against.
        #expect(SessionRecovery.liveTranscriptCovers(
            duration: 0, lastSegmentEnd: 12, hasText: true))
    }
}
