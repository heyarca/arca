import Testing
import Foundation
@testable import Transcribe
import ArcaVoiceCore

/// Session 302 (2026-11-01): English pitch videos playing in the room came
/// back from whisper-1 (pinned to Korean) translated, then "그리고 우리는
/// 웹브라우저를 공부합니다." looped ~180 times over 107–918 s and was stored.
@Suite struct WhisperLoopGuardTests {
    static let loopSentence = "그리고 우리는 웹브라우저를 공부합니다. "
    static let lead = "많은 사업가들은 정말 부담스러운 웹브라우저를 가지고 있습니다. 이런 웹브라우저들은 많은 인간의 접근법이나 모니터링이 필요합니다. 우리는 그들을 소프트웨어 엔지니어링을 공부하고 있습니다. "
    static let looped = lead + String(repeating: loopSentence, count: 150)

    @Test func oneSegmentLoopIsRejected() throws {
        let segments = [Transcript.Segment(text: Self.looped, start: 107, end: 300)]
        #expect(OpenAIDiarizedTranscriber.isRepetitionLoop(segments))
        let json = try JSONSerialization.data(withJSONObject: [
            "language": "korean", "segments": [["text": Self.looped, "start": 0, "end": 193]]])
        #expect(throws: OpenAITranscriptionError.self) {
            try OpenAIDiarizedTranscriber.decodeTranscript(from: json, channel: .microphone, rejectLoops: true)
        }
    }

    @Test func loopSplitAtShiftingBoundariesIsRejected() {
        // Whisper cut the loop mid-sentence at a different place each time,
        // so no two segments match — the case the old collapse missed.
        let characters = Array(Self.looped)
        var segments: [Transcript.Segment] = []
        var index = 0, cut = 23
        while index < characters.count {
            let end = min(characters.count, index + cut)
            segments.append(.init(text: String(characters[index..<end]), start: Double(segments.count), end: Double(segments.count) + 1))
            index = end
            cut = cut == 23 ? 31 : 23
        }
        let collapsed = OpenAIDiarizedTranscriber.dropHallucinatedRepeats(segments)
        #expect(collapsed.map(\.text).joined().components(separatedBy: "공부합니다").count > 100)
        #expect(OpenAIDiarizedTranscriber.isRepetitionLoop(segments))
    }

    @Test func realSpeechWithFillersIsKept() {
        let lines = ["그 폼을 한 번 볼 수 있나, 뭐 원하는지?", "네.", "네.", "네.",
                     "그럼 이거 기반으로 스크립트가 다시 나올 거 같은데 최종적으로 그냥 여기에 대고 말하는 거 같은 영상을 찍으면 좋을 거 같은데",
                     "내일 만나서 두 가지 버전 다 테스트해보면 좋을 거 같아요.", "좋다 좋다 좋다",
                     "Hi YC, I'm Minsung and I'm Junho. We are the founders of ARCA.",
                     "오늘 집 가서 고민해봐야 될 거는 이거 크리에이터에 대한 피치를 내가 맥락을 한 번 잡아볼게."]
        let segments = lines.enumerated().map { Transcript.Segment(text: $0.element, start: Double($0.offset), end: Double($0.offset) + 1) }
        #expect(!OpenAIDiarizedTranscriber.isRepetitionLoop(segments))
    }

    @Test func scribeLeadsEvenWithOwnOpenAIKey() {
        let url = URL(string: "https://arca.example/api/arca/transcribe")!
        let direct = OpenAIDiarizedTranscriber.cloudEngines(openAIKey: "sk-own", elevenLabsKey: "el-own",
                                                            inviteToken: "invite", arcaCloudURL: url)
        #expect(direct.scribe?.backend == .scribe)
        #expect(direct.scribe?.auth == .elevenLabsKey)
        #expect(direct.whisper?.auth == .openAIKey)

        let cloud = OpenAIDiarizedTranscriber.cloudEngines(openAIKey: "sk-own", elevenLabsKey: "",
                                                           inviteToken: "invite", arcaCloudURL: url)
        #expect(cloud.scribe?.auth == .arcaCloud)
        #expect(cloud.whisper?.auth == .openAIKey)

        let whisperOnly = OpenAIDiarizedTranscriber.cloudEngines(openAIKey: "sk-own", elevenLabsKey: nil,
                                                                 inviteToken: nil, arcaCloudURL: url)
        #expect(whisperOnly.scribe == nil)
        #expect(whisperOnly.whisper?.backend == .whisper)
    }

    @Test func directScribeRequestAndWordDecoding() throws {
        let fields = OpenAIDiarizedTranscriber.formFields(model: "scribe_v2", language: nil, prompt: nil,
                                                          engine: "scribe", scribeDirect: true, keyterms: ["ARCA"])
        #expect(fields.map(\.0) == ["model_id", "diarize", "timestamps_granularity", "tag_audio_events", "keyterms"])
        let json = #"{"language_code":"eng","words":[{"text":"Hi","start":0,"end":0.3,"type":"word","speaker_id":"speaker_0"},{"text":" ","start":0.3,"end":0.35,"type":"spacing","speaker_id":"speaker_0"},{"text":"YC.","start":0.35,"end":0.7,"type":"word","speaker_id":"speaker_0"},{"text":" ","type":"spacing"},{"text":"네","start":0.9,"end":1.1,"type":"word","speaker_id":"speaker_1"}]}"#
        let transcript = try OpenAIDiarizedTranscriber.decodeTranscript(from: Data(json.utf8), channel: .microphone)
        #expect(transcript.segments.map(\.text) == ["Hi YC.", "네"])
        #expect(transcript.segments.map(\.speakerLabel) == ["speaker_0", "speaker_1"])
        #expect(transcript.languageCode == "eng")
    }
}
