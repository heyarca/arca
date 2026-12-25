import Foundation
import Testing
@testable import ArcaVoiceCore
import ArcaVoiceKit

/// What one attempt at a final pass leaves for the next.
@Suite struct OwedPassTests {
    private func note(summary: String = "A summary.", decisions: [String] = ["Ship it"],
                      items: [MeetingNotes.ActionItem] = [.init(text: "Send the draft", assigneeName: "Jiwoo", dueText: "Friday")])
        throws -> SessionNote {
        let note = SessionNote(roughMarkdown: "typed while recording")
        note.summaryMarkdown = summary
        note.decisionsJSON = try JSONEncoder().encode(decisions)
        note.actionItemsJSON = try JSONEncoder().encode(items)
        return note
    }

    @Test func itIsKeptBesideTheAudioAndGoesWhenNothingIsOwed() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("arca-owed-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        #expect(OwedPass.load(from: folder) == OwedPass())
        let owed = OwedPass(hints: TranscriptHints(vocabulary: ["Haneul"], languageCodes: ["ko"], keyterms: ["Arca", "Codex"]),
                            notes: "digest", awaitsCloud: true)
        owed.save(to: folder)
        #expect(OwedPass.load(from: folder) == owed)
        OwedPass.settle(in: folder)
        #expect(try FileManager.default.contentsOfDirectory(atPath: folder.path).isEmpty)
        #expect(OwedPass.load(from: folder) == OwedPass())
    }

    @Test func notesNobodyTouchedCanBeReplaced() throws {
        let written = try note()
        let owed = OwedPass(notes: OwedPass.digest(of: written))
        #expect(!owed.wereEdited(written))
        // Filing the to-dos links them, and evidence is the app's own.
        written.actionItemsJSON = try JSONEncoder().encode([
            MeetingNotes.ActionItem(id: UUID(), text: "Send the draft", assigneeName: "Jiwoo", dueText: "Friday",
                                    todoTaskUID: UUID().uuidString, calendarEventID: "event", evidence: [1, 2], needsOwner: true),
        ])
        written.roughMarkdown = "typed while recording, and later"
        #expect(!owed.wereEdited(written))
        // Written before anything was kept to compare with.
        #expect(!OwedPass().wereEdited(written))
        #expect(!owed.wereEdited(nil))
    }

    @Test func everyKindOfEditCounts() throws {
        let owed = OwedPass(notes: OwedPass.digest(of: try note()))
        typealias Item = MeetingNotes.ActionItem
        let edited: [SessionNote] = [
            try note(summary: "A better summary."),
            try note(decisions: []),
            try note(decisions: ["Ship it", "On Monday"]),
            try note(items: []),
            try note(items: [Item(text: "Send the final", assigneeName: "Jiwoo", dueText: "Friday")]),
            try note(items: [Item(text: "Send the draft", assigneeName: "Haneul", dueText: "Friday")]),
            try note(items: [Item(text: "Send the draft", assigneeName: "Jiwoo", dueText: "Friday", dueDay: "2026-12-25")]),
            try note(items: [Item(text: "Send the draft", assigneeName: "Jiwoo", dueText: "Friday", dueCleared: true)]),
        ]
        for note in edited { #expect(owed.wereEdited(note)) }
    }

    /// Digests lie beside recordings from earlier versions. With another value,
    /// every note in them counts as edited and is never replaced.
    @Test func theDigestIsTheSameInEveryVersion() throws {
        let full = try note(items: [.init(text: "Send the draft", assigneeName: "Jiwoo", due: Date(timeIntervalSince1970: 1_798_156_800),
                                          dueText: "Friday", dueDay: "2026-12-25", dueCleared: false),
                                    .init(text: "Book the room")])
        #expect(OwedPass.digest(of: full) == "853858c6e0b01c72d89a703e07c8cb3e19c15ef61a8aa05aae54a95734e1ba64")
        #expect(OwedPass.digest(of: SessionNote()) == "fbcce52c4af16e12e42a8b848d0a2eda1311d5845083f165d090837c9fa93180")
    }

    /// The pass that follows must know, also without anything to compare with.
    @Test func anEditSomebodySawBeingMadeIsRemembered() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("arca-owed-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let written = try note()
        OwedPass.notesWereEdited(in: folder)
        #expect(OwedPass.load(from: folder).wereEdited(written))
        // With a digest, that decides: an edit can also be taken back.
        OwedPass(notes: OwedPass.digest(of: written)).save(to: folder)
        OwedPass.notesWereEdited(in: folder)
        #expect(!OwedPass.load(from: folder).wereEdited(written))
    }

    /// Two people can have the same task. Both came back with the link of
    /// whoever was last.
    @MainActor @Test func everyLinkGoesToOneTask() throws {
        typealias Item = MeetingNotes.ActionItem
        let filed = [Item(id: UUID(), text: "Send the draft", assigneeName: "Jiwoo", todoTaskUID: "task-jiwoo"),
                     Item(id: UUID(), text: "Send the draft", assigneeName: "Haneul", todoTaskUID: "task-haneul"),
                     Item(id: UUID(), text: "Book the room", assigneeName: "Speaker 2", calendarEventID: "event")]
        let again = SessionResummarizer.relinked(
            [Item(text: "Send the draft", assigneeName: "Haneul"), Item(text: "Send the draft", assigneeName: "Jiwoo"),
             Item(text: "Send the draft", assigneeName: "Minseo"),
             // The better transcript knows who that was.
             Item(text: "Book the room", assigneeName: "Haneul"), Item(text: "Bring the samples")],
            to: try JSONEncoder().encode(filed))
        #expect(again.map(\.todoTaskUID) == ["task-haneul", "task-jiwoo", nil, nil, nil])
        #expect(again.map(\.calendarEventID) == [nil, nil, nil, "event", nil])
        #expect(again.map(\.id) == [filed[1].id, filed[0].id, nil, filed[2].id, nil])
        #expect(again.map(\.assigneeName) == ["Haneul", "Jiwoo", "Minseo", "Haneul", nil])
    }
}

/// The month in which ARCA Cloud has no minutes left.
@Suite struct CloudMonthlyLimitTests {
    private func at(_ text: String) -> Date { ISO8601DateFormatter().date(from: text)! }

    private func withLimit(_ body: (CloudMonthlyLimit, UserDefaults) throws -> Void) rethrows {
        let suite = "arca-month-\(UUID().uuidString)"
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let defaults = UserDefaults(suiteName: suite)!
        try body(CloudMonthlyLimit(defaults: defaults), defaults)
    }

    @Test func itEndsWithTheMonthInKorea() {
        withLimit { limit, _ in
            #expect(!limit.isReached(now: at("2026-12-10T00:00:00Z")))
            limit.reached(asked: at("2026-12-10T00:00:00Z"))
            #expect(limit.isReached(now: at("2026-12-31T14:59:59Z")))
            #expect(!limit.isReached(now: at("2026-12-31T15:00:00Z")))
        }
    }

    /// The refusal came after midnight, for audio sent before it. Marking the
    /// month it came in closed the new month for everybody with a draft.
    @Test func aLateRefusalDoesNotCloseTheNextMonth() {
        withLimit { limit, _ in
            limit.reached(asked: at("2026-12-31T14:59:30Z"))
            #expect(!limit.isReached(now: at("2026-12-31T15:00:30Z")))
        }
    }

    /// The answer to an upload from last month came after this month was
    /// closed, and opened it again.
    @Test func aLateRefusalDoesNotReopenThisMonth() {
        withLimit { limit, _ in
            let january = at("2027-01-05T00:00:00Z")
            limit.reached(asked: january, now: january)
            limit.reached(asked: at("2026-12-31T14:59:30Z"), now: january)
            #expect(limit.isReached(now: january))
        }
    }

    @Test func itCanBeLiftedAndBelongsToOneAccount() {
        withLimit { limit, defaults in
            let now = at("2026-12-10T00:00:00Z")
            limit.reached(asked: now)
            defaults.set("second", forKey: AccountStore.currentAccountIdKey)
            #expect(!limit.isReached(now: now))
            defaults.removeObject(forKey: AccountStore.currentAccountIdKey)
            #expect(limit.isReached(now: now))
            limit.lift()
            #expect(!limit.isReached(now: now))
        }
    }
}
