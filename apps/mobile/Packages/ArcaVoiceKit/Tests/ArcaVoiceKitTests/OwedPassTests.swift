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
        OwedPass.remove(from: folder)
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
