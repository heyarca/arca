import Foundation
import Testing
import ArcaVoiceKit

/// The order of a pass and what each stage may cost: the words are safe before
/// anything slow runs, nothing slow can hold the notes, and a retry doesn't
/// pay for what it already has.
@Suite struct FinalPassOrderTests {
    private final class Events: @unchecked Sendable {
        private let lock = NSLock()
        private var stored: [String] = []
        func add(_ event: String) { lock.withLock { stored.append(event) } }
        var all: [String] { lock.withLock { stored } }
    }

    private struct Words: FinalTranscriber {
        var error: OpenAITranscriptionError?
        var after: (@Sendable () async throws -> Void)?
        func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
            if let error { throw error }
            try await after?()
            return Transcript(channel: channel, segments: [
                .init(text: "first person", start: 0, end: 4), .init(text: "second person", start: 5, end: 9),
            ])
        }
    }

    private struct Notes: Summarizer {
        let events: Events
        func summarize(_ transcript: AttributedTranscript, userNotes: String?, style: NoteStyle) async throws -> MeetingNotes {
            events.add("notes for " + Set(transcript.turns.map(\.speakerKey)).sorted().joined(separator: ", "))
            return MeetingNotes(title: "A title", summaryMarkdown: "A summary")
        }
    }

    private struct TwoVoices: VoiceDiarizer {
        let events: Events
        var worksAlongside = false
        func diarize(fileURL: URL) async throws -> VoiceDiarization {
            events.add("voices")
            return VoiceDiarization(segments: [.init(voice: "S1", start: 0, end: 4), .init(voice: "S2", start: 5, end: 9)],
                                    prints: [:])
        }
        func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
    }

    /// Never answers and never notices that it was cancelled.
    private struct StuckVoices: VoiceDiarizer {
        func diarize(fileURL: URL) async throws -> VoiceDiarization {
            await withCheckedContinuation { (_: CheckedContinuation<Void, Never>) in }
            throw CancellationError()
        }
        func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
    }

    /// Stands in line behind another recording, then works for as long again.
    private struct VoicesAfterAWait: VoiceDiarizer {
        func diarize(fileURL: URL) async throws -> VoiceDiarization { VoiceDiarization(segments: [], prints: [:]) }
        func diarize(fileURL: URL, started: @escaping @Sendable () -> Void) async throws -> VoiceDiarization {
            try await Task.sleep(for: .milliseconds(2_500))
            started()
            try await Task.sleep(for: .milliseconds(2_500))
            return VoiceDiarization(segments: [.init(voice: "S1", start: 0, end: 4), .init(voice: "S2", start: 5, end: 9)],
                                    prints: [:])
        }
        func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
    }

    private func audio() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("arca-order-\(UUID().uuidString).m4a")
        try Data(repeating: 0x41, count: 8192).write(to: url)
        return url
    }

    private let draft = AttributedTranscript(turns: [
        SpeakerTurn(speakerKey: "Me", text: "the live draft", start: 0, end: 9, channel: .microphone),
    ])

    @Test func theWordsAreStoredBeforeVoicesAreToldApart() async throws {
        let url = try audio()
        defer { try? FileManager.default.removeItem(at: url) }
        let events = Events()
        let pipeline = ProcessingPipeline(
            finalTranscriber: Words(), summarizer: Notes(events: events),
            speakerPass: MeetingSpeakerPass(diarizer: TwoVoices(events: events), ownerPrint: nil))
        let output = try await pipeline.process(files: [.microphone: url], ownerName: "Me", onTranscribed: { early in
            events.add("stored " + early.turns.map(\.text).joined(separator: " "))
        })
        #expect(events.all == ["stored first person second person", "voices", "notes for Speaker 1, Speaker 2"])
        #expect(output.micVoices == 2)
        #expect(output.transcript.turns.map(\.speakerKey) == ["Speaker 1", "Speaker 2"])
    }

    /// The words here only come once the voices have been told apart, so this
    /// ends only if both run at the same time.
    @Test(.timeLimit(.minutes(1))) func voicesAreToldApartWhileTheWordsAreWritten() async throws {
        let url = try audio()
        defer { try? FileManager.default.removeItem(at: url) }
        let events = Events()
        let words = Words(after: { while events.all.isEmpty { try await Task.sleep(for: .milliseconds(5)) } })
        let pipeline = ProcessingPipeline(
            finalTranscriber: words, summarizer: nil,
            speakerPass: MeetingSpeakerPass(diarizer: TwoVoices(events: events, worksAlongside: true), ownerPrint: nil))
        let output = try await pipeline.process(files: [.microphone: url], ownerName: "Me")
        #expect(events.all == ["voices"], "once, not again afterwards")
        #expect(output.transcript.turns.map(\.speakerKey) == ["Speaker 1", "Speaker 2"])
    }

    /// Notes written days later still count "by Friday" from the recording.
    @Test func theNotesKnowTheDayOfTheRecording() async throws {
        struct Day: Summarizer {
            func summarize(_ transcript: AttributedTranscript, userNotes: String?, style: NoteStyle) async throws -> MeetingNotes {
                MeetingNotes(title: transcript.recordedAt.map { String(Int($0.timeIntervalSince1970)) } ?? "unknown", summaryMarkdown: "")
            }
        }
        let url = try audio()
        defer { try? FileManager.default.removeItem(at: url) }
        let pipeline = ProcessingPipeline(finalTranscriber: Words(), summarizer: Day())
        let output = try await pipeline.process(files: [.microphone: url], ownerName: "Me",
                                                recordedAt: Date(timeIntervalSince1970: 1_000))
        #expect(output.notes?.title == "1000")
    }

    @Test func voiceSeparationThatHangsCostsTheNamesNotTheNotes() async throws {
        let url = try audio()
        defer { try? FileManager.default.removeItem(at: url) }
        let events = Events()
        let pipeline = ProcessingPipeline(
            finalTranscriber: Words(), summarizer: Notes(events: events),
            speakerPass: MeetingSpeakerPass(diarizer: StuckVoices(), ownerPrint: nil, timeLimit: 1))
        let started = ContinuousClock.now
        let output = try await pipeline.process(files: [.microphone: url], ownerName: "Me")
        #expect(ContinuousClock.now - started < .seconds(20))
        #expect(output.notes?.title == "A title")
        #expect(output.transcript.turns.map(\.text) == ["first person second person"])
        #expect(output.attributionError != nil, "the trace log has to say why nobody was named")
    }

    /// The time limit is for the work. A recording that waited for another one
    /// used to lose its voices without having started.
    @Test func waitingForAnotherRecordingIsNotCountedAsWork() async {
        let pass = MeetingSpeakerPass(diarizer: VoicesAfterAWait(), ownerPrint: nil, timeLimit: 4)
        let turns = [SpeakerTurn(speakerKey: "a", text: "first person", start: 0, end: 4, channel: .microphone),
                     SpeakerTurn(speakerKey: "a", text: "second person", start: 5, end: 9, channel: .microphone)]
        let result = await pass.run(turns, micFile: URL(fileURLWithPath: "/dev/null"), ownerName: "Me")
        #expect(result.diarizationError == nil)
        #expect(result.kept.map(\.speakerKey) == ["Speaker 1", "Speaker 2"])
    }

    /// iOS gives the Neural Engine only to the app in front. The wait for it is
    /// no work either, also when the voices got a head start.
    @Test func waitingForTheAppIsNotCountedAsWork() async {
        struct VoicesWithTheAppAway: VoiceDiarizer {
            var worksAlongside: Bool { true }
            func diarize(fileURL: URL) async throws -> VoiceDiarization { VoiceDiarization(segments: [], prints: [:]) }
            func diarize(fileURL: URL, started: @escaping @Sendable () -> Void) async throws -> VoiceDiarization {
                for _ in 0..<8 {
                    started()
                    try await Task.sleep(for: .milliseconds(500))
                }
                return VoiceDiarization(segments: [.init(voice: "S1", start: 0, end: 4), .init(voice: "S2", start: 5, end: 9)],
                                        prints: [:])
            }
            func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
        }
        let pass = MeetingSpeakerPass(diarizer: VoicesWithTheAppAway(), ownerPrint: nil, timeLimit: 2)
        let file = URL(fileURLWithPath: "/dev/null")
        let turns = [SpeakerTurn(speakerKey: "a", text: "first person", start: 0, end: 4, channel: .microphone),
                     SpeakerTurn(speakerKey: "a", text: "second person", start: 5, end: 9, channel: .microphone)]
        let result = await pass.run(turns, micFile: file, ownerName: "Me", head: pass.headStart(micFile: file))
        #expect(result.diarizationError == nil)
        #expect(result.kept.map(\.speakerKey) == ["Speaker 1", "Speaker 2"])
    }

    /// Every retry with the cloud out of reach used to buy the same notes again.
    @Test func aRetryDoesNotPayAgainForNotesOfTheSameDraft() async throws {
        let url = try audio()
        defer { try? FileManager.default.removeItem(at: url) }
        let events = Events()
        let pipeline = ProcessingPipeline(finalTranscriber: Words(error: .api(status: 503, message: "down")),
                                          summarizer: Notes(events: events))
        let first = try await pipeline.process(files: [.microphone: url], ownerName: "Me", liveFallback: draft)
        #expect(first.notes != nil)
        let retry = try await pipeline.process(files: [.microphone: url], ownerName: "Me", liveFallback: draft,
                                               liveFallbackHasNotes: true)
        #expect(retry.notes == nil)
        #expect(retry.transcriptSource == .liveSegments)
        #expect(retry.summaryError == nil)
        #expect(!retry.monthlyLimitReached)
        #expect(events.all.count == 1)
    }

    @Test func theMonthlyLimitIsToldApartFromAnOutage() async throws {
        let url = try audio()
        defer { try? FileManager.default.removeItem(at: url) }
        let limit = Words(error: .api(status: 402, message: "used up"))
        let pipeline = ProcessingPipeline(
            finalTranscriber: FallbackTranscriber(primary: limit, fallback: limit), summarizer: nil)
        let output = try await pipeline.process(files: [.microphone: url], ownerName: "Me", liveFallback: draft)
        #expect(output.monthlyLimitReached)
        // Without a draft either, where it used to read like any other failure.
        do {
            _ = try await pipeline.process(files: [.microphone: url], ownerName: "Me")
            Issue.record("Nothing could be transcribed and it still succeeded")
        } catch PipelineError.allChannelsFailed(_, let monthlyLimitReached) {
            #expect(monthlyLimitReached)
        }
    }

    /// Notes get more time than audio, and stop holding up the next upload.
    @Test func turningToTheDraftIsReportedBeforeItsNotes() async throws {
        let url = try audio()
        defer { try? FileManager.default.removeItem(at: url) }
        let events = Events()
        let pipeline = ProcessingPipeline(finalTranscriber: Words(error: .api(status: 503, message: "down")),
                                          summarizer: Notes(events: events))
        for hasNotes in [false, true] {
            _ = try await pipeline.process(files: [.microphone: url], ownerName: "Me", liveFallback: draft,
                                           liveFallbackHasNotes: hasNotes, onLiveFallback: { events.add("draft") })
        }
        #expect(events.all == ["draft", "notes for Me"])
    }

    @Test func aDeadlineWalksAwayFromWorkThatIgnoresIt() async throws {
        let started = ContinuousClock.now
        await #expect(throws: DeadlineExceeded.self) {
            try await withDeadline(seconds: 1) {
                await withCheckedContinuation { (_: CheckedContinuation<Void, Never>) in }
            }
        }
        #expect(ContinuousClock.now - started < .seconds(20))
        #expect(try await withDeadline(seconds: 60) { 7 } == 7)
        // Work that got its time back still has to end.
        await #expect(throws: DeadlineExceeded.self) {
            try await withDeadline(seconds: 1) { restart in
                restart()
                await withCheckedContinuation { (_: CheckedContinuation<Void, Never>) in }
            }
        }
        #expect(ContinuousClock.now - started < .seconds(40))

        let waiting = Task {
            try await withDeadline(seconds: 600) {
                await withCheckedContinuation { (_: CheckedContinuation<Void, Never>) in }
            }
        }
        waiting.cancel()
        await #expect(throws: CancellationError.self) { try await waiting.value }
    }
}
