import Foundation
import SwiftData
import Testing
import ArcaVoiceKit

/// Working out the speakers of a transcript that is already stored. The rows can
/// be read and edited in the meantime, and what the user typed stands.
@MainActor @Suite struct StoredSpeakersTests {
    private struct Voices: VoiceDiarizer {
        var segments: [VoiceSegment]
        var meanwhile: @MainActor @Sendable () -> Void = {}
        func diarize(fileURL: URL) async throws -> VoiceDiarization {
            await meanwhile()
            return VoiceDiarization(segments: segments, prints: [:])
        }
        func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
    }

    /// Answers with one name per line, in turn.
    private struct Conversation: SpeakerAttributor {
        var names: [String]
        var meanwhile: @MainActor @Sendable () -> Void = {}
        func speakers(for transcript: AttributedTranscript, context: SpeakerContext) async throws -> [String] {
            await meanwhile()
            return transcript.turns.indices.map { names[$0 % names.count] }
        }
    }

    private static let two = [VoiceSegment(voice: "S1", start: 0, end: 4), VoiceSegment(voice: "S2", start: 5, end: 9)]
    private let file = URL(fileURLWithPath: "/dev/null")

    /// Two people in one block, the way a final pass stores its words first.
    private func recording(isFinal: Bool = true) throws -> (RecordingSession, ModelContainer) {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self])
        let container = try ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        let record = RecordingSession(title: "Fictional review", source: .voiceMemo, directoryName: "fixture")
        container.mainContext.insert(record)
        record.segments = isFinal
            ? [StoredSegment(text: "Can you send it? Yes, tomorrow.", start: 0, end: 9, channel: .microphone, isFinal: true)]
            : [StoredSegment(text: "Can you send it?", start: 0, end: 4, channel: .microphone),
               StoredSegment(text: "Yes, tomorrow. Before noon.", start: 5, end: 9, channel: .microphone)]
        try container.mainContext.save()
        return (record, container)
    }

    private func lines(_ record: RecordingSession) -> [String] {
        SessionResummarizer.orderedSegments(record).map { "\($0.speakerKey ?? "-"): \($0.text)" }
    }

    private func pass(_ voices: Voices) -> MeetingSpeakerPass { MeetingSpeakerPass(diarizer: voices, ownerPrint: nil) }

    @Test func aBlockIsSplitBetweenTheVoicesInIt() async throws {
        let (record, container) = try recording()
        defer { withExtendedLifetime(container) {} }
        #expect(StoredSpeakers.areUnnamed(record.segments))
        let split = try await StoredSpeakers.splitVoices(
            of: record, micFile: file, ownerName: "Jiwoo", with: pass(Voices(segments: Self.two)), oneVoiceIsOwner: false)
        #expect(split.micVoices == 2)
        #expect(lines(record) == ["Speaker 1: Can you send it?", "Speaker 2: Yes, tomorrow."])
        #expect(record.segments.allSatisfy { $0.isFinal })
        #expect(!StoredSpeakers.areUnnamed(record.segments))
    }

    /// The app was closed twice during the voices, or they found only one. The
    /// owner's name on everything made the other person's promises the owner's.
    @Test func oneVoiceIsNobodyYetUnlessTheUserAsked() async throws {
        let one = Voices(segments: [VoiceSegment(voice: "S1", start: 0, end: 9)])
        let (record, container) = try recording()
        defer { withExtendedLifetime(container) {} }
        _ = try await StoredSpeakers.splitVoices(of: record, micFile: file, ownerName: "Jiwoo", with: pass(one),
                                                 oneVoiceIsOwner: false)
        #expect(lines(record) == ["-: Can you send it? Yes, tomorrow."])
        #expect(try await StoredSpeakers.attribute(record, ownerName: "Jiwoo",
                                                   with: Conversation(names: ["Jiwoo", "Haneul"])))
        #expect(lines(record) == ["Jiwoo: Can you send it?", "Haneul: Yes, tomorrow."])

        let (asked, other) = try recording()
        defer { withExtendedLifetime(other) {} }
        _ = try await StoredSpeakers.splitVoices(of: asked, micFile: file, ownerName: "Jiwoo", with: pass(one),
                                                 oneVoiceIsOwner: true)
        #expect(lines(asked) == ["Jiwoo: Can you send it? Yes, tomorrow."])
    }

    @Test func rowsFromWhileRecordingStayTheRowsTheyAre() async throws {
        let (record, container) = try recording(isFinal: false)
        defer { withExtendedLifetime(container) {} }
        #expect(try await StoredSpeakers.attribute(record, ownerName: "Jiwoo",
                                                   with: Conversation(names: ["Jiwoo", "Haneul"])))
        #expect(lines(record) == ["Jiwoo: Can you send it?", "Haneul: Yes, tomorrow. Before noon."])
        #expect(!record.segments.contains { $0.isFinal })
    }

    /// One side of a call has its final words, the other still the ones from
    /// while recording. The block splits, and the draft stays a draft.
    @Test func aDraftNextToFinalWordsStaysADraft() async throws {
        func half() throws -> (RecordingSession, ModelContainer) {
            let (record, container) = try recording()
            record.segments.append(StoredSegment(text: "Hello from the call.", start: 10, end: 12, channel: .systemAudio))
            return (record, container)
        }
        func drafts(_ record: RecordingSession) -> [String] {
            record.segments.filter { !$0.isFinal }.map(\.text)
        }
        let (named, container) = try half()
        defer { withExtendedLifetime(container) {} }
        #expect(try await StoredSpeakers.attribute(named, ownerName: "Jiwoo",
                                                   with: Conversation(names: ["Jiwoo", "Haneul", "Minseo"])))
        #expect(lines(named) == ["Jiwoo: Can you send it?", "Haneul: Yes, tomorrow.", "Minseo: Hello from the call."])
        #expect(drafts(named) == ["Hello from the call."])

        let (split, other) = try half()
        defer { withExtendedLifetime(other) {} }
        _ = try await StoredSpeakers.splitVoices(of: split, micFile: file, ownerName: "Jiwoo",
                                                 with: pass(Voices(segments: Self.two)), oneVoiceIsOwner: true)
        #expect(split.segments.count == 3)
        #expect(drafts(split) == ["Hello from the call."])
    }

    @Test func aNameTypedInTheMeantimeStands() async throws {
        let (record, container) = try recording()
        defer { withExtendedLifetime(container) {} }
        nonisolated(unsafe) let row = try #require(record.segments.first)
        let rename: @MainActor @Sendable () -> Void = { row.speakerKey = "Typed by hand" }

        await #expect(throws: StoredSpeakers.SplitError.changedMeanwhile) {
            try await StoredSpeakers.splitVoices(
                of: record, micFile: file, ownerName: "Jiwoo",
                with: pass(Voices(segments: Self.two, meanwhile: rename)), oneVoiceIsOwner: true)
        }
        #expect(lines(record) == ["Typed by hand: Can you send it? Yes, tomorrow."])

        row.speakerKey = nil
        let named = try await StoredSpeakers.attribute(
            record, ownerName: "Jiwoo", with: Conversation(names: ["Jiwoo", "Haneul"], meanwhile: rename))
        #expect(!named)
        #expect(lines(record) == ["Typed by hand: Can you send it? Yes, tomorrow."])
        // And a later attempt leaves it alone from the start.
        #expect(try await !StoredSpeakers.attribute(record, ownerName: "Jiwoo", with: Conversation(names: ["X"])))
    }

    @Test func aNameFromAnotherDeviceCountsAsNamed() throws {
        let row = StoredSegment(text: "Hello.", start: 0, end: 1, channel: .microphone, isFinal: true)
        #expect(StoredSpeakers.areUnnamed([row]))
        row.relaySpeakerName = "Jiwoo"
        #expect(!StoredSpeakers.areUnnamed([row]))
        #expect(!StoredSpeakers.areUnnamed([]))
    }

    @Test func voicesThatCannotBeHeardSayWhy() async throws {
        struct Deaf: VoiceDiarizer {
            func diarize(fileURL: URL) async throws -> VoiceDiarization { throw URLError(.notConnectedToInternet) }
            func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
        }
        let (record, container) = try recording()
        defer { withExtendedLifetime(container) {} }
        await #expect(throws: StoredSpeakers.SplitError.self) {
            try await StoredSpeakers.splitVoices(
                of: record, micFile: file, ownerName: "Jiwoo",
                with: MeetingSpeakerPass(diarizer: Deaf(), ownerPrint: nil), oneVoiceIsOwner: true)
        }
        #expect(lines(record) == ["-: Can you send it? Yes, tomorrow."])
    }

    @Test func whoeverIsLeftIsNamedByChannel() throws {
        let (record, container) = try recording()
        defer { withExtendedLifetime(container) {} }
        record.segments.append(StoredSegment(text: "Hello from the call.", start: 10, end: 12, channel: .systemAudio, isFinal: true))
        record.segments.append(StoredSegment(text: "Hi.", start: 13, end: 14, channel: .microphone,
                                             speakerKey: "Haneul", isFinal: true))
        StoredSpeakers.nameByChannel(record, ownerName: "Jiwoo")
        #expect(lines(record) == ["Jiwoo: Can you send it? Yes, tomorrow.", "Other: Hello from the call.", "Haneul: Hi."])
    }

    /// Deleting a recording cancels what is running on it. The answer still
    /// comes back, and must not be written to a row that is gone.
    @Test func notesThatWereCancelledAreNotWritten() async throws {
        struct Slow: Summarizer {
            func summarize(_ transcript: AttributedTranscript, userNotes: String?, style: NoteStyle) async throws -> MeetingNotes {
                while !Task.isCancelled { await Task.yield() }
                return MeetingNotes(title: "Late", summaryMarkdown: "Too late.")
            }
        }
        let (record, container) = try recording()
        defer { withExtendedLifetime(container) {} }
        let work = Task { @MainActor in _ = try await SessionResummarizer.resummarize(record, using: Slow()) }
        await Task.yield()
        work.cancel()
        await #expect(throws: CancellationError.self) { try await work.value }
        #expect(record.note == nil)
    }
}
