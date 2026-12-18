import Testing
import Foundation
import ArcaVoiceKit
import ArcaVoiceCore
import Transcribe

/// The server's free-tier limits (`app/api/arca/transcribe` monthly cap,
/// `app/api/arca/cloud/enroll` grant length) only work if the app reacts the
/// right way: a capped chunk must go on-device at once rather than be retried,
/// and a free grant must be renewed before it lapses.
@Suite struct FreeTierLimitTests {
    private struct Stub: FinalTranscriber {
        let result: Result<Transcript, Error>
        func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
            try result.get()
        }
    }

    @Test func monthlyCapIsNotRetried() {
        // 402 = the cap. Not transient, so withTransientRetry gives up at once.
        #expect(!OpenAITranscriptionError.api(status: 402, message: "cap").isTransient)
        // 429 stays transient: that's why the cap is not a 429.
        #expect(OpenAITranscriptionError.api(status: 429, message: "slow down").isTransient)
    }

    @Test func monthlyCapFallsBackOnDevice() async throws {
        let onDevice = Transcript(channel: .microphone,
                                  segments: [Transcript.Segment(text: "기기에서 받아쓴 문장", start: 0, end: 2)])
        let chain = FallbackTranscriber(
            primary: Stub(result: .failure(OpenAITranscriptionError.api(status: 402, message: "이번 달 무료 클라우드 받아쓰기 10시간을 다 썼어요."))),
            fallback: Stub(result: .success(onDevice)))
        let result = try await chain.transcribe(fileURL: URL(fileURLWithPath: "/dev/null"), channel: .microphone,
                                                hints: TranscriptHints())
        #expect(result.segments.map(\.text) == ["기기에서 받아쓴 문장"])
    }

    @Test func freeGrantRenewsInItsLastThirtyDays() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        func code(daysLeft: Double) -> String {
            "dev-abc@arca.device.\(Int(now.timeIntervalSince1970 + daysLeft * 86_400)).abcdefghijklmnopqrstuvwxyz"
        }
        #expect(!ArcaCloud.freeGrantNeedsRenewal(code(daysLeft: 200), now: now))
        #expect(ArcaCloud.freeGrantNeedsRenewal(code(daysLeft: 29), now: now))
        #expect(ArcaCloud.freeGrantNeedsRenewal(code(daysLeft: -5), now: now))
        #expect(!ArcaCloud.freeGrantExpired(code(daysLeft: 1), now: now))
        #expect(ArcaCloud.freeGrantExpired(code(daysLeft: -1), now: now))
        #expect(!ArcaCloud.freeGrantNeedsRenewal("not-a-code", now: now))
    }
}
