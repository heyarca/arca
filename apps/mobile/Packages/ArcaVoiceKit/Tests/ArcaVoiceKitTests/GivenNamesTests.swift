import ArcaVoiceCore
import ArcaVoiceKit
import Foundation
import SwiftData
import Testing
@testable import Store

/// Names somebody typed, and the better transcript that replaces the lines
/// they were typed on.
@MainActor @Suite struct GivenNamesTests {
    private typealias Row = (start: Double, end: Double, who: String?)

    /// A recording in a folder of its own.
    @MainActor private final class Meeting {
        let record: RecordingSession
        let folder: URL
        private let container: ModelContainer

        init(_ rows: [Row]) throws {
            let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self, SessionNote.self])
            container = try ModelContainer(for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
            record = RecordingSession(title: "Fictional review", source: .voiceMemo, directoryName: "fixture")
            container.mainContext.insert(record)
            folder = FileManager.default.temporaryDirectory.appendingPathComponent("arca-names-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            replace(with: rows)
        }
        deinit { try? FileManager.default.removeItem(at: folder) }

        func replace(with rows: [Row]) {
            record.segments = rows.map {
                StoredSegment(text: "\($0.start)", start: $0.start, end: $0.end, channel: .microphone, speakerKey: $0.who, isFinal: true)
            }
        }
        /// What a pass does once its lines are written.
        func giveBack() { StoredSpeakers.give(OwedPass.load(from: folder).names ?? [], to: record) }
        var rows: [StoredSegment] { record.segments.sorted { $0.start < $1.start } }
        var names: [String] { rows.map { $0.speakerKey ?? "-" } }
        func shown(_ who: String, sample: Int) -> ShownVoice {
            ShownVoice(all: rows.filter { record.speakerLabel(for: $0) == who }, sample: [rows[sample]])
        }
    }

    private static let two: [Row] = [(0, 4, "Speaker 1"), (5, 9, "Speaker 2"), (10, 14, "Speaker 1"), (15, 19, "Speaker 2")]

    @Test func aNameFollowsItsVoiceIntoTheNextTranscript() throws {
        let meeting = try Meeting(Self.two)
        StoredSpeakers.rename("Speaker 2", to: " Haneul ", in: meeting.record, keptIn: meeting.folder)
        #expect(meeting.names == ["Speaker 1", "Haneul", "Speaker 1", "Haneul"])
        // Other times, other numbers, and a third voice.
        meeting.replace(with: [(0.3, 4.2, "Speaker 1"), (4.8, 9.3, "Speaker 3"), (10.2, 13.8, "Speaker 1"),
                               (14.6, 19, "Speaker 3"), (20, 24, "Speaker 2")])
        meeting.giveBack()
        #expect(meeting.names == ["Speaker 1", "Haneul", "Speaker 1", "Haneul", "Speaker 2"])
    }

    @Test func twoNamesCanChangePlaces() throws {
        let meeting = try Meeting(Self.two)
        StoredSpeakers.rename("Speaker 1", to: "Jiwoo", in: meeting.record, keptIn: meeting.folder)
        StoredSpeakers.rename("Speaker 2", to: "Haneul", in: meeting.record, keptIn: meeting.folder)
        // The reading guessed the names, and has them the wrong way round.
        meeting.replace(with: [(0, 4, "Haneul"), (5, 9, "Jiwoo"), (10, 14, "Haneul"), (15, 19, "Jiwoo")])
        meeting.giveBack()
        #expect(meeting.names == ["Jiwoo", "Haneul", "Jiwoo", "Haneul"])
    }

    @Test func aVoiceThatIsNowTwoPeopleStaysUnnamed() throws {
        let meeting = try Meeting([(0, 4, "Speaker 1"), (5, 9, "Speaker 1"), (10, 12, "Speaker 2")])
        StoredSpeakers.rename("Speaker 1", to: "Jiwoo", in: meeting.record, keptIn: meeting.folder)
        meeting.replace(with: [(0, 4, "Speaker 1"), (5, 9, "Speaker 2"), (10, 12, "Speaker 3")])
        meeting.giveBack()
        #expect(meeting.names == ["Speaker 1", "Speaker 2", "Speaker 3"])
    }

    /// Nobody had told the voices apart: everything on the microphone said "Me".
    @Test func onlyWhoeverSaidTheSampleGetsAnEarlyName() throws {
        let early: [Row] = [(0, 4, nil), (5, 9, nil), (10, 14, nil)]
        let split: [Row] = [(0, 4, "Speaker 1"), (5, 9, "Speaker 2"), (10, 14, "Speaker 1")]
        let meeting = try Meeting(early)
        let label = meeting.record.speakerLabel(for: meeting.rows[0])
        StoredSpeakers.rename(label, to: "Haneul", in: meeting.record, shown: meeting.shown(label, sample: 1), keptIn: meeting.folder)
        #expect(meeting.names == ["Haneul", "Haneul", "Haneul"], "as it always looked, until the voices are known")
        meeting.replace(with: split)
        meeting.giveBack()
        #expect(meeting.names == ["Speaker 1", "Haneul", "Speaker 1"])

        // The detailed page asks without a sample. Then only one person fits.
        let other = try Meeting(early)
        StoredSpeakers.rename(label, to: "Haneul", in: other.record, keptIn: other.folder)
        other.replace(with: split)
        other.giveBack()
        #expect(other.names == ["Speaker 1", "Speaker 2", "Speaker 1"])
        other.replace(with: early.map { ($0.start, $0.end, "Speaker 1") })
        other.giveBack()
        #expect(other.names == ["Haneul", "Haneul", "Haneul"])
    }

    @Test func aNameForOneTurnStaysOnThatTurn() throws {
        let meeting = try Meeting(Self.two)
        StoredSpeakers.rename("Speaker 1", to: "Haneul", in: meeting.record, shown: meeting.shown("Speaker 1", sample: 2),
                              onlySample: true, keptIn: meeting.folder)
        #expect(meeting.names == ["Speaker 1", "Speaker 2", "Haneul", "Speaker 2"])
        // Somebody else's "yes" in the middle of it stays theirs.
        meeting.replace(with: [(0, 4, "Speaker 1"), (5, 9, "Speaker 2"), (10, 11.8, "Speaker 1"), (11.8, 12.2, "Speaker 2"),
                               (12.2, 14, "Speaker 1"), (15, 19, "Speaker 2")])
        meeting.giveBack()
        #expect(meeting.names == ["Speaker 1", "Speaker 2", "Haneul", "Speaker 2", "Haneul", "Speaker 2"])
    }

    @Test func theCorrectedNameWins() throws {
        let meeting = try Meeting(Self.two)
        for (old, new) in [("Speaker 2", "Hanuel"), ("Hanuel", "Haneul")] {
            StoredSpeakers.rename(old, to: new, in: meeting.record, keptIn: meeting.folder)
        }
        #expect(OwedPass.load(from: meeting.folder).names?.map(\.name) == ["Haneul"])
        meeting.replace(with: Self.two)
        meeting.giveBack()
        #expect(meeting.names == ["Speaker 1", "Haneul", "Speaker 1", "Haneul"])
    }

    /// The transcript was replaced while the page asked. Its "Speaker 2" is
    /// somebody else now.
    @Test func theAnswerGoesToTheVoiceThatWasShown() throws {
        let meeting = try Meeting(Self.two)
        meeting.record.note = SessionNote()
        meeting.record.note?.summaryMarkdown = "Speaker 1 sends the plan. Speaker 2 waits."
        let shown = meeting.shown("Speaker 2", sample: 1)
        meeting.replace(with: [(0.1, 4, "Speaker 2"), (5.1, 9, "Speaker 1"), (10.1, 14, "Speaker 2"), (15.1, 19, "Speaker 1")])
        StoredSpeakers.rename("Speaker 2", to: "Haneul", in: meeting.record, shown: shown, keptIn: meeting.folder)
        #expect(meeting.names == ["Speaker 2", "Haneul", "Speaker 2", "Haneul"])
        #expect(meeting.record.note?.summaryMarkdown == "Haneul sends the plan. Speaker 2 waits.",
                "the notes belong to the transcript as it is now")
    }

    /// A name isn't work on the notes. It used to keep the draft's for good.
    @Test func aNameDoesNotCountAsAnEditOfTheNotes() throws {
        let meeting = try Meeting(Self.two)
        let note = SessionNote()
        note.summaryMarkdown = "Speaker 2 sends the plan."
        meeting.record.note = note
        OwedPass(notes: OwedPass.digest(of: note)).save(to: meeting.folder)
        StoredSpeakers.rename("Speaker 2", to: "Haneul", in: meeting.record, keptIn: meeting.folder)
        #expect(note.summaryMarkdown == "Haneul sends the plan.")
        #expect(!OwedPass.load(from: meeting.folder).wereEdited(note))
        note.summaryMarkdown = "Haneul sends the plan on Monday."
        StoredSpeakers.rename("Speaker 1", to: "Jiwoo", in: meeting.record, keptIn: meeting.folder)
        #expect(OwedPass.load(from: meeting.folder).wereEdited(note), "their own words still are one")
    }

    @Test func namesOutliveTheOwedPass() throws {
        let meeting = try Meeting(Self.two)
        OwedPass(notes: "digest", awaitsCloud: true).save(to: meeting.folder)
        StoredSpeakers.rename("Speaker 2", to: "Haneul", in: meeting.record, keptIn: meeting.folder)
        OwedPass.settle(in: meeting.folder)
        let kept = OwedPass.load(from: meeting.folder)
        #expect(kept.names?.map(\.name) == ["Haneul"])
        #expect(kept == OwedPass(names: kept.names))
    }

    @Test func typedNamesDoNotStopTheVoicesFromBeingToldApart() async throws {
        struct Voices: VoiceDiarizer {
            var meanwhile: @MainActor @Sendable () -> Void
            func diarize(fileURL: URL) async throws -> VoiceDiarization {
                await meanwhile()
                return VoiceDiarization(segments: [.init(voice: "A", start: 0, end: 4), .init(voice: "B", start: 5, end: 9)], prints: [:])
            }
            func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
        }
        let meeting = try Meeting([(0, 4, nil), (5, 9, nil)])
        let folder = meeting.folder, label = meeting.record.speakerLabel(for: meeting.rows[0])
        nonisolated(unsafe) let unsafe = meeting
        let type: @MainActor @Sendable () -> Void = {
            StoredSpeakers.rename(label, to: "Haneul", in: unsafe.record, shown: unsafe.shown(label, sample: 1), keptIn: folder)
        }
        _ = try await StoredSpeakers.splitVoices(
            of: meeting.record, micFile: URL(fileURLWithPath: "/dev/null"), ownerName: "Jiwoo",
            with: MeetingSpeakerPass(diarizer: Voices(meanwhile: type), ownerPrint: nil), oneVoiceIsOwner: false,
            given: { OwedPass.load(from: folder).names ?? [] })
        #expect(meeting.names == ["Speaker 1", "Haneul"])
        let given = OwedPass.load(from: folder).names ?? []
        #expect(!StoredSpeakers.areUnnamed(meeting.record.segments, apartFrom: given), "the voices have been told apart")
        meeting.replace(with: [(0, 4, nil), (5, 9, "Haneul")])
        #expect(StoredSpeakers.areUnnamed(meeting.record.segments, apartFrom: given))
        #expect(!StoredSpeakers.areUnnamed(meeting.record.segments))
    }

    // MARK: Notes that were being written meanwhile

    private struct Writer: Summarizer {
        var meanwhile: @MainActor @Sendable () -> Void
        func summarize(_ transcript: AttributedTranscript, userNotes: String?, style: NoteStyle) async throws -> MeetingNotes {
            await meanwhile()
            return MeetingNotes(title: "Speaker 2 and the plan", summaryMarkdown: "Speaker 1 asks. Speaker 2 sends the plan.",
                                actionItems: [.init(text: "Send the plan", assigneeName: "Speaker 2")])
        }
    }

    @Test func notesFollowANameGivenWhileTheyWereWritten() async throws {
        let meeting = try Meeting(Self.two)
        nonisolated(unsafe) let record = meeting.record
        let folder = meeting.folder
        let notes = try await SessionResummarizer.resummarize(record, using: Writer(meanwhile: {
            StoredSpeakers.rename("Speaker 2", to: "Haneul", in: record, keptIn: folder)
        }))
        #expect(notes.title == "Haneul and the plan")
        #expect(record.note?.summaryMarkdown == "Speaker 1 asks. Haneul sends the plan.")
        let items = try JSONDecoder().decode([MeetingNotes.ActionItem].self, from: #require(record.note?.actionItemsJSON))
        #expect(items.map(\.assigneeName) == ["Haneul"])
    }

    @Test func crossingNamesInNotesDoNotBecomeOnePerson() throws {
        let meeting = try Meeting([(0, 4, "Speaker 1"), (5, 9, "Speaker 2")])
        let marks = meeting.record.speakerMarks
        meeting.record.note = SessionNote()
        meeting.record.note?.summaryMarkdown = "Speaker 1 asks, Speaker 2 answers."
        for row in meeting.rows { row.speakerKey = row.speakerKey == "Speaker 1" ? "Speaker 2" : "Speaker 1" }
        let title = meeting.record.renameNotes(since: marks, in: "Speaker 1 asks")
        #expect(meeting.record.note?.summaryMarkdown == "Speaker 2 asks, Speaker 1 answers.")
        #expect(title == "Speaker 2 asks")
    }

    @Test func oneTurnGivenToSomebodyElseLeavesTheNotes() throws {
        let meeting = try Meeting(Self.two)
        let marks = meeting.record.speakerMarks
        meeting.record.note = SessionNote()
        meeting.record.note?.summaryMarkdown = "Speaker 1 asks."
        meeting.record.assign([meeting.rows[0]], to: "Haneul")
        meeting.record.renameNotes(since: marks)
        #expect(meeting.record.note?.summaryMarkdown == "Speaker 1 asks.")
    }
}
