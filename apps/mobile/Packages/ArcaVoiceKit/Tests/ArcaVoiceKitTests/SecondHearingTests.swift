import AVFoundation
import Foundation
import Synchronization
import Testing
@testable import ArcaVoiceCore
@testable import ArcaVoiceKit
@testable import Capture
@testable import Intelligence
@testable import Transcribe

/// Where Scribe wasn't sure of its words the recording is transcribed once
/// more, and Claude compares the two.
@Suite struct SecondHearingTests {
    /// Ten words, `unsure` of them doubtful.
    private static func answer(unsure: Int) -> String {
        let words = (0..<10).map {
            #"{"text":"word\#($0)","start":\#($0),"end":\#($0).5,"type":"word","speaker_id":"speaker_0","logprob":\#($0 < unsure ? -0.4 : -0.001)}"#
        }
        return #"{"words":[\#(words.joined(separator: ","))]}"#
    }

    private func recording(_ seconds: Double) throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("arca-second-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let url = folder.appendingPathComponent("microphone.caf")
        let format = AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1)!
        let file = try AVAudioFile(forWriting: url, settings: ChannelWriter.fileSettings,
                                   commonFormat: .pcmFormatFloat32, interleaved: false)
        let frames = Int(seconds * 16_000)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames))!
        buffer.frameLength = AVAudioFrameCount(frames)
        for i in 0..<frames { buffer.floatChannelData![0][i] = sin(Float(i % 100_000) * 0.05) * 0.3 }
        try file.write(from: buffer)
        file.close()
        return url
    }

    private func scribe(_ endpoint: URL, auth: OpenAIDiarizedTranscriber.Auth = .elevenLabsKey,
                        listensTwice: Bool = true) -> OpenAIDiarizedTranscriber {
        OpenAIDiarizedTranscriber(apiKey: "test", endpoint: endpoint, auth: auth, backend: .scribe,
                                  urlSession: URLSession(configuration: .ephemeral), listensTwice: listensTwice)
    }

    // MARK: - When

    @Test func doubtIsTheShareOfWordsItWasNotSureOf() throws {
        func doubt(_ json: String) throws -> Double? {
            try OpenAIDiarizedTranscriber.decodeTranscript(from: Data(json.utf8), channel: .microphone).doubt
        }
        #expect(try doubt(Self.answer(unsure: 3)) == 0.3)
        #expect(try doubt(Self.answer(unsure: 0)) == 0)
        // ARCA Cloud and whisper don't say.
        #expect(try doubt(#"{"segments":[{"text":"hi","start":0,"end":1}]}"#) == nil)
        #expect(try doubt(#"{"words":[{"text":"hi","start":0,"end":1,"type":"word"}]}"#) == nil)
    }

    @Test func onlyAPartThatWasHardToHearIsHeardTwice() async throws {
        let file = try recording(12)
        defer { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
        for (unsure, auth, twice, requests) in [
            (3, OpenAIDiarizedTranscriber.Auth.elevenLabsKey, true, 2), (0, .elevenLabsKey, true, 1),
            (3, .elevenLabsKey, false, 1), (3, .arcaCloud, true, 1),
        ] {
            let server = try LocalServer(status: 200, body: Self.answer(unsure: unsure))
            defer { server.stop() }
            let transcript = try await scribe(try await server.start(), auth: auth, listensTwice: twice)
                .transcribe(fileURL: file, channel: .microphone, hints: TranscriptHints())
            #expect(server.requests == requests)
            #expect(transcript.secondHearings.count == requests - 1)
            #expect(!transcript.segments.isEmpty)
        }
    }

    @Test func theOtherSideOfACallIsHeardOnce() async throws {
        let file = try recording(12)
        defer { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
        let server = try LocalServer(status: 200, body: Self.answer(unsure: 5))
        defer { server.stop() }
        let transcript = try await scribe(try await server.start())
            .transcribe(fileURL: file, channel: .systemAudio, hints: TranscriptHints())
        #expect(server.requests == 1)
        #expect(transcript.secondHearings.isEmpty)
    }

    @Test func theSecondRequestAsksTheOlderModel() {
        let direct = scribe(URL(string: "https://example.com")!)
        #expect(direct.requestFields(language: nil, prompt: nil, keyterms: [], seconds: 1).first?.1 == "scribe_v3")
        #expect(OpenAIDiarizedTranscriber.secondScribeModel == "scribe_v2")
    }

    /// What was heard twice while recording isn't paid for again at the end.
    @Test func aPartHeardWhileRecordingKeepsItsSecondHearing() async throws {
        let file = try recording(340)
        let folder = file.deletingLastPathComponent()
        defer { try? FileManager.default.removeItem(at: folder) }
        let server = try LocalServer(status: 200, body: Self.answer(unsure: 5))
        defer { server.stop() }
        let engine = scribe(try await server.start())
        let part = try #require(try await engine.next(in: [file], channel: .microphone, hints: TranscriptHints(),
                                                      after: HeardParts()))
        #expect(part.second?.start == 0)
        #expect(part.second?.end == part.duration)
        #expect(server.requests == 2)
        HeardParts(parts: [part]).save(to: folder, channel: .microphone)

        let transcript = try await engine.transcribe(fileURL: file, channel: .microphone, hints: TranscriptHints())
        #expect(server.requests == 4)
        #expect(transcript.secondHearings.map(\.start) == [0, part.duration])
        // Written by the version before this one.
        let old = Data(#"{"parts":[{"duration":300,"segments":[]}]}"#.utf8)
        #expect(try JSONDecoder().decode(HeardParts.self, from: old).parts.first?.second == nil)
    }

    // MARK: - What is asked

    private func turn(_ start: Double, _ text: String, _ who: String = "Speaker 1",
                      channel: CaptureChannel = .microphone) -> SpeakerTurn {
        SpeakerTurn(speakerKey: who, text: text, start: start, end: start + 1, channel: channel, voice: who,
                    words: [SpokenWord(text: text, start: start, end: start + 1)])
    }

    private func heard(_ start: Double, _ text: String) -> Transcript.Segment {
        Transcript.Segment(text: text, start: start, end: start + 1, speakerLabel: "1/speaker_0")
    }

    @Test func onlyTheHardPartIsAskedAboutInShortStretches() {
        let turns = (0..<200).map { turn(Double($0) * 5, "line \($0)") }
        let hearing = SecondHearing(start: 300, end: 600, segments: (60..<120).map { heard(Double($0) * 5, "b") })
        let stretches = ClaudeWordChecker.stretches(turns, [hearing])
        #expect(stretches.first?.lines.lowerBound == 60)
        #expect(stretches.last?.lines.upperBound == 120)
        #expect(zip(stretches, stretches.dropFirst()).allSatisfy { $0.lines.upperBound == $1.lines.lowerBound })
        #expect(stretches.allSatisfy { turns[$0.lines.upperBound - 1].start - turns[$0.lines.lowerBound].start <= 125 })
        #expect(stretches.flatMap(\.second).count >= 60)
        // Nothing to compare with.
        #expect(ClaudeWordChecker.stretches(turns, [SecondHearing(start: 0, end: 300, segments: [])]).isEmpty)
        #expect(ClaudeWordChecker.stretches([], [hearing]).isEmpty)
    }

    // MARK: - What becomes of the answer

    private func apply(_ json: String, to turns: [SpeakerTurn], second: [Transcript.Segment],
                       mayAdd: Bool = true) throws -> WordCheck {
        let answer = try JSONDecoder().decode(ClaudeWordChecker.Answer.self, from: Data(json.utf8))
        return ClaudeWordChecker.apply([(.init(lines: turns.indices, second: second), answer)], to: turns, mayAdd: mayAdd)
    }

    @Test func wordsChangeAndVoicesStay() throws {
        let turns = [turn(0, "금요일 같이 보내요"), turn(2, "네", "Speaker 2"), turn(4, "zzz"), turn(6, "좋아요", "Speaker 2")]
        let second = [heard(0, "금요일까지 보내요"), heard(3, "확인할게요"), heard(6, "좋아요")]
        let check = try apply(#"{"lines":[{"n":0,"text":"금요일까지 보내요"},{"n":9,"text":"no such line"},{"n":3,"text":" "}],"add":[{"start":3,"end":3.8,"spk":"Speaker 2","text":"확인할게요"},{"start":900,"end":901,"spk":"Speaker 1","text":"nobody heard this"}],"drop":[2]}"#,
                              to: turns, second: second)
        #expect(check.turns.map(\.text) == ["금요일까지 보내요", "네", "확인할게요", "좋아요"])
        #expect(check.turns.map(\.speakerKey) == ["Speaker 1", "Speaker 2", "Speaker 2", "Speaker 2"])
        #expect(check.turns[0].words.isEmpty)       // the times of the old words
        #expect(!check.turns[1].words.isEmpty)
        #expect((check.changed, check.added, check.dropped) == (1, 1, 1))
    }

    @Test func aVoiceThatIsNotThereBecomesTheNearestOne() throws {
        let turns = [turn(0, "one"), turn(10, "two", "Min")]
        let check = try apply(#"{"lines":[],"add":[{"start":9,"end":9.5,"spk":"N1","text":"hello"}],"drop":[]}"#,
                              to: turns, second: [heard(0, "one"), heard(9, "hello")])
        #expect(check.turns.map(\.speakerKey) == ["Speaker 1", "Min", "Min"])
    }

    @Test func anAnswerCannotEmptyTheTranscript() throws {
        let turns = [turn(0, "one"), turn(2, "two"), turn(4, "three")]
        let check = try apply(#"{"lines":[],"add":[],"drop":[0,1,2]}"#, to: turns, second: [heard(0, "one")])
        #expect(check.turns.count == 3)
        #expect(check.dropped == 0)
    }

    @Test func nothingIsAddedWhereLinesWereTakenOutOnPurpose() throws {
        let check = try apply(#"{"lines":[],"add":[{"start":1,"end":2,"spk":"Speaker 1","text":"echo"}],"drop":[]}"#,
                              to: [turn(0, "one")], second: [heard(0, "one"), heard(1, "echo")], mayAdd: false)
        #expect(check.turns.map(\.text) == ["one"])
    }

    // MARK: - In the pipeline

    private struct Words: FinalTranscriber {
        var hearings: [SecondHearing]
        func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
            Transcript(channel: channel, segments: [
                .init(text: "\(channel.rawValue) one.", start: channel == .microphone ? 0 : 5, end: 1),
            ], secondHearings: hearings)
        }
    }

    private final class Checker: WordChecker {
        struct Refused: Error {}
        let fails: Bool
        let asked = Mutex<[[String]]>([])
        init(fails: Bool = false) { self.fails = fails }
        func check(_ turns: [SpeakerTurn], against hearings: [SecondHearing], terms: [String],
                   mayAdd: Bool) async throws -> WordCheck {
            asked.withLock { $0.append(turns.map(\.text)) }
            if fails { throw Refused() }
            var check = WordCheck(turns: turns.map { var turn = $0; turn.text = "checked."; return turn })
            check.changed = turns.count
            return check
        }
    }

    private func run(_ checker: Checker, hearings: [SecondHearing]) async throws -> ProcessingPipeline.Output {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("arca-check-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        var files: [CaptureChannel: URL] = [:]
        for channel in [CaptureChannel.microphone, .systemAudio] {
            files[channel] = folder.appendingPathComponent("\(channel.rawValue).m4a")
            try Data(repeating: 0x41, count: 8_192).write(to: files[channel]!)
        }
        return try await ProcessingPipeline(finalTranscriber: Words(hearings: hearings), summarizer: nil, wordChecker: checker)
            .process(files: files, ownerName: "Min")
    }

    private let hearing = [SecondHearing(start: 0, end: 60, segments: [.init(text: "one", start: 0, end: 1)])]

    @Test func onlyTheMicrophoneIsCompared() async throws {
        let checker = Checker()
        let output = try await run(checker, hearings: hearing)
        #expect(checker.asked.withLock { $0 } == [["microphone one."]])
        #expect(output.transcript.turns.map(\.text) == ["checked.", "systemAudio one."])
        #expect(output.wordCheck == "1 min heard twice, 1 lines changed, 0 added, 0 dropped")
    }

    @Test func withoutAHardPartNobodyIsAsked() async throws {
        let checker = Checker()
        let output = try await run(checker, hearings: [])
        #expect(checker.asked.withLock { $0 }.isEmpty)
        #expect(output.wordCheck == nil)
    }

    @Test func aFailureKeepsTheTranscript() async throws {
        let output = try await run(Checker(fails: true), hearings: hearing)
        #expect(output.transcript.turns.map(\.text) == ["microphone one.", "systemAudio one."])
        #expect(output.wordCheck?.contains("not compared") == true)
    }
}
