import Testing
import Foundation
@testable import ArcaVoiceKit
@testable import Intelligence
@testable import Transcribe

/// The whole cloud pass against a real ARCA Cloud: chunked whisper through the
/// invite-authenticated proxy, Claude speaker attribution, Claude notes.
///
/// Runs only when pointed at a server, because it spends real API money:
///
///     ARCA_LIVE_BASE=http://localhost:4190 ARCA_LIVE_INVITE=<code> \
///     ARCA_LIVE_AUDIO=/path/meeting.caf swift test --filter LiveCloudPass
@Suite(.enabled(if: ProcessInfo.processInfo.environment["ARCA_LIVE_BASE"] != nil))
struct LiveCloudPassTests {
    private let env = ProcessInfo.processInfo.environment

    @Test func cloudPassTranscribesAttributesAndSummarizes() async throws {
        let base = try #require(env["ARCA_LIVE_BASE"].flatMap(URL.init(string:)))
        let invite = try #require(env["ARCA_LIVE_INVITE"])
        let audio = URL(fileURLWithPath: try #require(env["ARCA_LIVE_AUDIO"]))
        let owner = env["ARCA_LIVE_OWNER"] ?? "민성"
        let language = env["ARCA_LIVE_LANG"] ?? "ko"
        let messages = base.appendingPathComponent("api/arca/cloud/messages")

        let pipeline = ProcessingPipeline(
            finalTranscriber: OpenAIDiarizedTranscriber(
                apiKey: invite, endpoint: base.appendingPathComponent("api/arca/transcribe"), auth: .arcaCloud),
            summarizer: ClaudeSummarizer(apiKey: invite, endpoint: messages),
            speakerAttributor: ClaudeSpeakerAttributor(apiKey: invite, endpoint: messages))

        let output = try await pipeline.process(
            files: [.microphone: audio], ownerName: owner,
            hints: TranscriptHints(vocabulary: [owner], languageCodes: [language]))

        print("---- transcript (\(output.transcript.turns.count) turns, attributed: \(output.speakersAttributed))")
        for turn in output.transcript.turns {
            print("[\(ClaudeSummarizer.timecode(turn.start))] \(turn.speakerKey): \(turn.text)")
        }
        if let summaryError = output.summaryError { print("---- summary error: \(summaryError)") }
        if let attributionError = output.attributionError { print("---- attribution error: \(attributionError)") }
        if let notes = output.notes {
            print("---- \(notes.title)\n\(notes.summaryMarkdown)")
            print("---- decisions:\n" + notes.decisions.map { "- \($0)" }.joined(separator: "\n"))
            print("---- actions:\n" + notes.actionItems.map {
                "- \($0.text) — \($0.assigneeName ?? "?") \($0.due.map { "\($0)" } ?? $0.dueText ?? "")"
            }.joined(separator: "\n"))
        }

        #expect(output.transcriptSource == .finalPass)
        #expect(output.channelErrors.isEmpty)
        #expect(output.speakersAttributed)
        #expect(Set(output.transcript.turns.map(\.speakerKey)).count >= 2)
        let starts = output.transcript.turns.map(\.start)
        #expect(starts == starts.sorted(), "turns out of order across chunk boundaries")
        #expect(output.notes?.actionItems.isEmpty == false)
    }

    /// The app's default cloud chain since the Scribe swap: Scribe through the
    /// proxy, Haiku correction, then attribution and notes over its voices.
    ///
    ///     ARCA_LIVE_BASE=… ARCA_LIVE_INVITE=… ARCA_LIVE_AUDIO=bench/asr/data/clips/c9.wav \
    ///     ARCA_LIVE_MIN_VOICES=3 ARCA_LIVE_SCRIPTS=ja,zh swift test --filter scribePass
    @Test func scribePassKeepsScriptsAndVoices() async throws {
        let base = try #require(env["ARCA_LIVE_BASE"].flatMap(URL.init(string:)))
        let invite = try #require(env["ARCA_LIVE_INVITE"])
        let audio = URL(fileURLWithPath: try #require(env["ARCA_LIVE_AUDIO"]))
        let owner = env["ARCA_LIVE_OWNER"] ?? "민성"
        let messages = base.appendingPathComponent("api/arca/cloud/messages")
        let hints = TranscriptHints(vocabulary: [owner], keyterms: ["ARCA", "TestFlight", "Notion"])

        let scribe = OpenAIDiarizedTranscriber(
            apiKey: invite, endpoint: base.appendingPathComponent("api/arca/transcribe"),
            auth: .arcaCloud, backend: .scribe)
        let raw = try await scribe.transcribe(fileURL: audio, channel: .microphone, hints: hints)
        let corrected = try await CorrectingTranscriber(
            base: Fixed(transcript: raw),
            corrector: ClaudeTranscriptCorrector(apiKey: invite, endpoint: messages),
            log: { print($0) }
        ).transcribe(fileURL: audio, channel: .microphone, hints: hints)

        let changed = zip(raw.segments, corrected.segments).filter { $0.text != $1.text }
        print("---- scribe: \(raw.segments.count) segments, language \(raw.languageCode ?? "?"), corrected \(changed.count)")
        for (before, after) in changed { print("  \(before.text)\n→ \(after.text)") }

        let voices = Set(raw.segments.compactMap(\.speakerLabel))
        let text = corrected.segments.map(\.text).joined(separator: " ")
        print("---- voices: \(voices.sorted())")
        #expect(voices.count >= Int(env["ARCA_LIVE_MIN_VOICES"] ?? "2") ?? 2)
        let scripts = Set((env["ARCA_LIVE_SCRIPTS"] ?? "").split(separator: ",").map(String.init))
        let has = { (range: ClosedRange<UInt32>) in text.unicodeScalars.contains { range.contains($0.value) } }
        if scripts.contains("ja") { #expect(has(0x3040...0x30FF), "Japanese kana lost") }
        if scripts.contains("zh") { #expect(has(0x4E00...0x9FFF), "Chinese characters lost") }
        #expect(has(0xAC00...0xD7A3), "Korean lost")

        let output = try await ProcessingPipeline(
            finalTranscriber: Fixed(transcript: corrected),
            summarizer: ClaudeSummarizer(apiKey: invite, endpoint: messages),
            speakerAttributor: ClaudeSpeakerAttributor(apiKey: invite, endpoint: messages)
        ).process(files: [.microphone: audio], ownerName: owner, hints: hints)
        let names = Set(output.transcript.turns.map { output.transcript.speakerNames[$0.speakerKey] ?? $0.speakerKey })
        print("---- attributed: \(output.speakersAttributed), speakers: \(names.sorted())")
        for turn in output.transcript.turns.prefix(40) {
            print("[\(ClaudeSummarizer.timecode(turn.start))] \(turn.speakerKey): \(turn.text)")
        }
        if let notes = output.notes { print("---- \(notes.title)\n\(notes.summaryMarkdown)") }
        #expect(output.speakersAttributed)
        #expect(names.count >= Int(env["ARCA_LIVE_MIN_VOICES"] ?? "2") ?? 2)
        #expect(output.notes != nil)
    }
}

private struct Fixed: FinalTranscriber {
    let transcript: Transcript
    func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
        transcript
    }
}
