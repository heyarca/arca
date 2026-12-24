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

    // MARK: Names nobody has kept yet

    /// The Mac names one voice. From then on it labels every line, and what this
    /// phone had called a voice comes back equal to its key.
    private static func fromTheMac(_ meeting: Meeting, calling voice: String, _ name: String) {
        for row in meeting.rows { row.relaySpeakerName = row.speakerKey == voice ? name : row.speakerKey }
    }

    private static let next: [Row] = [(0.6, 4.7, "Speaker 1"), (5.5, 9.6, "Speaker 2"),
                                      (10.6, 14.5, "Speaker 1"), (15.6, 19.7, "Speaker 2")]

    @Test func aNameFromTheMacFollowsItsVoice() throws {
        let meeting = try Meeting(Self.two)
        Self.fromTheMac(meeting, calling: "Speaker 2", "Haneul")
        StoredSpeakers.keepNames(on: meeting.record, ownerName: "Minseo", keptIn: meeting.folder)
        #expect(OwedPass.load(from: meeting.folder).names?.map(\.name) == ["Haneul"])
        meeting.replace(with: Self.next)
        meeting.giveBack()
        #expect(meeting.names == ["Speaker 1", "Haneul", "Speaker 1", "Haneul"])

        // This phone's own guess comes back from the Mac too. It stays a guess.
        let guessed = try Meeting([(0, 4, "Jiwoo"), (5, 9, "Speaker 2")])
        Self.fromTheMac(guessed, calling: "Speaker 2", "Haneul")
        StoredSpeakers.keepNames(on: guessed.record, ownerName: "Minseo", keptIn: guessed.folder)
        #expect(OwedPass.load(from: guessed.folder).names?.map(\.name) == ["Haneul"])

        // Corrected here: the later name is the right one.
        meeting.replace(with: Self.two)
        Self.fromTheMac(meeting, calling: "Speaker 2", "Hanuel")
        StoredSpeakers.keepNames(on: meeting.record, ownerName: "Minseo", keptIn: meeting.folder)
        StoredSpeakers.rename("Hanuel", to: "Haneul", in: meeting.record, keptIn: meeting.folder)
        StoredSpeakers.keepNames(on: meeting.record, ownerName: "Minseo", keptIn: meeting.folder)
        #expect(OwedPass.load(from: meeting.folder).names?.map(\.name) == ["Haneul"])
    }

    /// The Mac knows no voices in a draft: it can only name everybody at once.
    @Test func aNameFromTheMacForTheWholeMicrophoneNeedsOnePerson() throws {
        for (next, names) in [(Self.next, ["Speaker 1", "Speaker 2", "Speaker 1", "Speaker 2"]),
                              (Self.next.map { ($0.start, $0.end, "Speaker 1") }, Array(repeating: "Haneul", count: 4))] {
            let meeting = try Meeting(Self.two.map { ($0.start, $0.end, nil) })
            for row in meeting.rows { (row.speakerKey, row.relaySpeakerName) = ("3f9c", "Haneul") }
            StoredSpeakers.keepNames(on: meeting.record, ownerName: "Minseo", keptIn: meeting.folder)
            meeting.replace(with: next)
            meeting.giveBack()
            #expect(meeting.names == names)
        }
    }

    /// The version before wrote a typed name on the lines, and nowhere else but
    /// among the people it remembers.
    @Test func aNameTypedInAnOlderVersionFollowsItsVoice() throws {
        let rows: [Row] = [(0, 4, "Minseo"), (5, 9, "Haneul"), (10, 14, "Jiwoo"), (15, 19, "Speaker 3")]
        let meeting = try Meeting(rows)
        for name in ["Haneul", "Minseo", "Somebody else"] {
            meeting.record.modelContext?.insert(SpeakerRecord(name: name, colorHex: ""))
        }
        meeting.record.qualityPassPending = true
        StoredSpeakers.keepNames(on: meeting.record, ownerName: "Minseo", keptIn: meeting.folder)
        #expect(OwedPass.load(from: meeting.folder).names?.map(\.name) == ["Haneul"],
                "not the owner's, not a guess from the talk, and no label")
        meeting.replace(with: [(0.6, 4.7, "Speaker 1"), (5.5, 9.6, "Speaker 2"), (10.6, 14.5, "Speaker 3"), (15.6, 19.7, "Speaker 4")])
        meeting.giveBack()
        #expect(meeting.names == ["Speaker 1", "Haneul", "Speaker 3", "Speaker 4"])
    }

    /// Later on, a name on the lines can be a model's guess at somebody known.
    @Test func onlyTheFirstLookTakesNamesFromTheLines() throws {
        let meeting = try Meeting(Self.two)
        meeting.record.modelContext?.insert(SpeakerRecord(name: "Haneul", colorHex: ""))
        meeting.record.qualityPassPending = true
        StoredSpeakers.keepNames(on: meeting.record, ownerName: "Minseo", keptIn: meeting.folder)
        #expect(OwedPass.load(from: meeting.folder).names == [])
        meeting.rows[1].speakerKey = "Haneul"
        StoredSpeakers.keepNames(on: meeting.record, ownerName: "Minseo", keptIn: meeting.folder)
        #expect(OwedPass.load(from: meeting.folder).names == [])

        // Neither does it look at a recording that is finished.
        let finished = try Meeting([(0, 4, "Haneul"), (5, 9, "Speaker 2")])
        finished.record.modelContext?.insert(SpeakerRecord(name: "Haneul", colorHex: ""))
        StoredSpeakers.keepNames(on: finished.record, ownerName: "Minseo", keptIn: finished.folder)
        #expect(try FileManager.default.contentsOfDirectory(atPath: finished.folder.path).isEmpty)
    }

    @Test func aModelReadsTheNameAndNotTheKeyOfALineFromTheMac() throws {
        let meeting = try Meeting([(0, 4, "3f9c"), (5, 9, "Speaker 2")])
        meeting.rows[0].relaySpeakerName = "Haneul"
        #expect(SessionResummarizer.transcript(from: meeting.record).turns.map(\.speakerKey) == ["Haneul", "Speaker 2"])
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

    /// Corrected at once: neither name is work on the notes.
    @Test func namesGivenMeanwhileDoNotStopTheNotes() async throws {
        let meeting = try Meeting(Self.two)
        meeting.record.note = try Self.draft()
        nonisolated(unsafe) let record = meeting.record
        let folder = meeting.folder
        _ = try await SessionResummarizer.resummarize(record, using: Writer(meanwhile: {
            StoredSpeakers.rename("Speaker 2", to: "Hanuel", in: record, keptIn: folder)
            StoredSpeakers.rename("Hanuel", to: "Haneul", in: record, keptIn: folder)
        }))
        #expect(record.note?.summaryMarkdown == "Speaker 1 asks. Haneul sends the plan.")
    }

    private static func draft() throws -> SessionNote {
        let note = SessionNote()
        note.summaryMarkdown = "Speaker 2 has a plan."
        note.decisionsJSON = try JSONEncoder().encode(["Ship it (결정: Speaker 2)"])
        note.actionItemsJSON = try JSONEncoder().encode([MeetingNotes.ActionItem(text: "Send the plan", assigneeName: "Speaker 2")])
        return note
    }

    @Test func notesSomebodyCorrectsWhileNewOnesAreWrittenStay() async throws {
        typealias Item = MeetingNotes.ActionItem
        let edits: [@MainActor @Sendable (SessionNote) -> Void] = [
            { $0.summaryMarkdown = "Speaker 2 has a better plan." },
            { $0.decisionsJSON = try? JSONEncoder().encode(["Ship it on Monday"]) },
            { $0.actionItemsJSON = try? JSONEncoder().encode([Item(text: "Send the plan", assigneeName: "Haneul")]) },
        ]
        for edit in edits {
            let meeting = try Meeting(Self.two)
            let note = try Self.draft()
            meeting.record.note = note
            nonisolated(unsafe) let unsafe = note
            await #expect(throws: ResummarizeError.notesChanged) {
                try await SessionResummarizer.resummarize(meeting.record, using: Writer(meanwhile: { edit(unsafe) }))
            }
            let wanted = try Self.draft()
            edit(wanted)
            #expect(NoteContent(note) == NoteContent(wanted))
        }
    }

    /// Telling the voices apart comes first and takes minutes. The model isn't
    /// even asked when somebody has used them.
    @Test func correctionsFromBeforeTheWritingCountToo() async throws {
        let meeting = try Meeting(Self.two)
        meeting.record.note = try Self.draft()
        let before = meeting.record.notesMark
        meeting.record.note?.summaryMarkdown = "My own words."
        await #expect(throws: ResummarizeError.notesChanged) {
            try await SessionResummarizer.resummarize(meeting.record, using: Writer(meanwhile: { Issue.record("asked the model") }),
                                                      replacing: before)
        }
        #expect(meeting.record.note?.summaryMarkdown == "My own words.")
    }

    @Test func filingATaskMeanwhileIsNoCorrection() async throws {
        let meeting = try Meeting(Self.two)
        let note = try Self.draft()
        meeting.record.note = note
        nonisolated(unsafe) let unsafe = note
        _ = try await SessionResummarizer.resummarize(meeting.record, using: Writer(meanwhile: {
            unsafe.actionItemsJSON = try? JSONEncoder().encode([
                MeetingNotes.ActionItem(id: UUID(), text: "Send the plan", assigneeName: "Speaker 2", todoTaskUID: "task")])
        }))
        let items = try JSONDecoder().decode([MeetingNotes.ActionItem].self, from: #require(note.actionItemsJSON))
        #expect(items.map(\.todoTaskUID) == ["task"], "and the new notes keep the link")
        #expect(note.summaryMarkdown == "Speaker 1 asks. Speaker 2 sends the plan.")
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
