import Testing
import Foundation
@testable import ArcaVoiceKit
@testable import Intelligence
@testable import Transcribe

/// The Scribe final pass: request shape, voice labels through the pipeline,
/// and the correction slot's guard and fail-open behavior.
@Suite struct ScribeSwapTests {
    @Test func scribeFieldsSendEngineAndKeytermsButNoLanguage() {
        let fields = OpenAIDiarizedTranscriber.formFields(
            model: "scribe_v2", language: nil, prompt: nil, engine: "scribe",
            keyterms: ["ARCA", "TestFlight"], audioSeconds: 300)
        #expect(fields.map(\.0) == ["model", "engine", "audioSeconds", "keyterms", "keyterms"])
        #expect(fields.first { $0.0 == "engine" }?.1 == "scribe")
        #expect(!fields.contains { $0.0 == "language" || $0.0 == "prompt" })
    }

    @Test func keytermsPutNamesFirstDedupeAndFitScribeLimits() {
        let hints = TranscriptHints(vocabulary: [" 준호 ", "ARCA"],
                                    keyterms: ["ARCA", String(repeating: "x", count: 50)]
                                        + (0..<150).map { "term\($0)" })
        let terms = OpenAIDiarizedTranscriber.keyterms(hints)
        #expect(Array(terms.prefix(3)) == ["준호", "ARCA", "term0"])
        #expect(terms.count == 100)
        #expect(terms.allSatisfy { $0.count < 50 })
    }

    @Test func decodesScribeShapeWithSpeakersAndOriginalScript() throws {
        let json = #"{"language":"kor","segments":[{"text":"다음 주 파일럿 시작해요.","start":0,"end":2,"speaker":"speaker_0"},{"text":"来週から始めましょう。","start":2.2,"end":4,"speaker":"speaker_1"}]}"#
        let transcript = try OpenAIDiarizedTranscriber.decodeTranscript(from: Data(json.utf8), channel: .microphone)
        #expect(transcript.segments.map(\.speakerLabel) == ["speaker_0", "speaker_1"])
        #expect(transcript.segments[1].text == "来週から始めましょう。")
    }

    @Test func voicesSurviveTheMergeAndKeepGroupingApart() {
        let transcript = Transcript(channel: .microphone, segments: [
            .init(text: "시작할게요.", start: 0, end: 1, speakerLabel: "1/speaker_0"),
            .init(text: "네 좋아요.", start: 1.2, end: 2, speakerLabel: "1/speaker_1"),
            .init(text: "그럼 첫 안건.", start: 2.2, end: 3, speakerLabel: "1/speaker_0"),
        ])
        let turns = ProcessingPipeline.turns(from: transcript, channel: .microphone, grouped: true)
        #expect(turns.map(\.voice) == ["1/speaker_0", "1/speaker_1", "1/speaker_0"])
        #expect(Set(turns.map(\.speakerKey)) == ["microphone:S1"])
        let merged = TranscriptMerger.merge(ownerName: "민성", channelTurns: [.microphone: turns])
        #expect(merged.turns.allSatisfy { $0.speakerKey == "owner" })
        #expect(merged.turns.map(\.voice) == ["1/speaker_0", "1/speaker_1", "1/speaker_0"])
        let lines = ClaudeSpeakerAttributor.numberedLines(merged.turns)
        #expect(lines.hasPrefix("1 [voice 1/speaker_0] 시작할게요."))
    }

    @Test func guardAcceptsRestoredSpellingAndRejectsInventionAndNumbers() {
        #expect(CorrectionGuard.accepts(original: "테스트 플라이트 빌드 올렸어요", corrected: "TestFlight 빌드 올렸어요"))
        #expect(!CorrectionGuard.accepts(original: "오후 4시에 만나요", corrected: "오후 5시에 만나요"))
        #expect(CorrectionGuard.accepts(original: "1,000명 정도", corrected: "1000명 정도"))
        #expect(!CorrectionGuard.accepts(original: "네", corrected: "네 그럼 다음 주에 계약서 보내드리겠습니다"))
        // Same as bench/asr/correct.py: digits don't count as restored script,
        // so spelled-out numbers stay spelled out.
        #expect(!CorrectionGuard.accepts(original: "이십 퍼센트 할인", corrected: "20% 할인"))
        #expect(CorrectionGuard.accepts(original: "스타트업 유튜브 채널", corrected: "스타트업 YouTube 채널"))
    }

    @Test func correctionFailureKeepsTheTranscript() async throws {
        let base = StubTranscriber(segments: ["유튜브 영상", "노션 정리"])
        let failing = CorrectingTranscriber(base: base, corrector: StubCorrector(result: .failure))
        #expect(try await failing.transcribe(fileURL: URL(fileURLWithPath: "/x"), channel: .microphone,
                                             hints: TranscriptHints()).segments.map(\.text) == ["유튜브 영상", "노션 정리"])
        let working = CorrectingTranscriber(base: base, corrector: StubCorrector(result: .rewrite))
        #expect(try await working.transcribe(fileURL: URL(fileURLWithPath: "/x"), channel: .microphone,
                                             hints: TranscriptHints()).segments.map(\.text) == ["YouTube 영상", "Notion 정리"])
    }

    @Test func emptyScribeResultIsFinalWhenFallbackOnEmptyIsOff() async throws {
        let chain = FallbackTranscriber(primary: StubTranscriber(segments: []),
                                        fallback: StubTranscriber(segments: ["감사합니다"]),
                                        fallbackOnEmpty: false)
        #expect(try await chain.transcribe(fileURL: URL(fileURLWithPath: "/x"), channel: .systemAudio,
                                           hints: TranscriptHints()).segments.isEmpty)
    }

    @Test func correctorParsesToolReplyAndAppliesGuardPerSegment() throws {
        let reply = #"{"content":[{"type":"tool_use","name":"corrected_segments","input":{"segments":[{"id":0,"text":"YouTube 영상"},{"id":1,"text":"오후 5시"}]}}]}"#
        let decoded = try ClaudeTranscriptCorrector.decode(Data(reply.utf8))
        #expect(decoded == [0: "YouTube 영상", 1: "오후 5시"])
        #expect(!CorrectionGuard.accepts(original: "오후 4시", corrected: decoded[1]!))
    }
}

private struct StubTranscriber: FinalTranscriber {
    let segments: [String]
    func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
        Transcript(channel: channel, segments: segments.enumerated().map {
            .init(text: $0.element, start: Double($0.offset), end: Double($0.offset) + 1)
        })
    }
}

private struct StubCorrector: TranscriptCorrector {
    enum Result { case failure, rewrite }
    struct Boom: Error {}
    let result: Result
    func correct(_ transcript: Transcript, hints: TranscriptHints) async throws -> Transcript {
        guard result == .rewrite else { throw Boom() }
        var out = transcript
        for i in out.segments.indices {
            out.segments[i].text = out.segments[i].text
                .replacingOccurrences(of: "유튜브", with: "YouTube")
                .replacingOccurrences(of: "노션", with: "Notion")
        }
        return out
    }
}
