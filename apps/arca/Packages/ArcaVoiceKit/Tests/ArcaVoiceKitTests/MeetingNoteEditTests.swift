import Foundation
import SwiftData
import Testing
@testable import ArcaVoiceKit
@testable import Intelligence

@Suite @MainActor struct MeetingNoteEditTests {
    private func encode<T: Encodable>(_ value: T) -> Data { try! JSONEncoder().encode(value) }

    private func note(summary: String? = "Yunseong will send the recap. Rowan thanked Yunseong.",
                      decisions: [String] = ["Yunseong owns the launch date."],
                      items: [MeetingNotes.ActionItem] = []) -> MeetingNoteSnapshot {
        MeetingNoteSnapshot(summaryMarkdown: summary, decisionsJSON: encode(decisions),
                            actionItemsJSON: encode(items))
    }

    private func decoded(_ data: Data?) -> [String] { try! JSONDecoder().decode([String].self, from: data!) }
    private func items(_ data: Data?) -> [MeetingNotes.ActionItem] {
        try! JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data!)
    }

    @Test func nameCorrectionReplacesEveryOccurrence() throws {
        let item = MeetingNotes.ActionItem(id: UUID(), text: "Ask Yunseong for the deck", assigneeName: "Rowan",
                                           due: Date(timeIntervalSince1970: 1_800_000_000), dueText: "Fri",
                                           todoTaskUID: "task-1", calendarEventID: "event-1")
        let before = note(items: [item])
        let (after, counts) = try MeetingNoteEdit.apply(
            [.init(find: "Yunseong", replace: "Taeyang", all: true)], to: before).get()
        #expect(after.summaryMarkdown == "Taeyang will send the recap. Rowan thanked Taeyang.")
        #expect(decoded(after.decisionsJSON) == ["Taeyang owns the launch date."])
        let edited = items(after.actionItemsJSON)[0]
        #expect(edited.text == "Ask Taeyang for the deck")
        #expect(edited.id == item.id && edited.assigneeName == "Rowan" && edited.due == item.due
                && edited.dueText == "Fri" && edited.todoTaskUID == "task-1" && edited.calendarEventID == "event-1")
        #expect(counts == .init(summary: 2, decisions: 1, actionItems: 1))
        #expect(counts.total == 4)
    }

    @Test func singleMatchNeedsNoAllFlag() throws {
        let (after, counts) = try MeetingNoteEdit.apply(
            [.init(find: "send the recap", replace: "send the recap on Monday")], to: note()).get()
        #expect(after.summaryMarkdown == "Yunseong will send the recap on Monday. Rowan thanked Yunseong.")
        #expect(counts.total == 1)
    }

    @Test func untouchedFieldsKeepTheirExactBytes() throws {
        let decisionsBytes = Data(#"["Keep   this  spacing"]"#.utf8)
        let itemsBytes = Data(#"[{"text":"Untouched","assigneeName":"Rowan"}]"#.utf8)
        let before = MeetingNoteSnapshot(summaryMarkdown: "윤성님이 요약을 보내요.",
                                         decisionsJSON: decisionsBytes, actionItemsJSON: itemsBytes)
        let (after, _) = try MeetingNoteEdit.apply([.init(find: "윤성", replace: "태양")], to: before).get()
        #expect(after.summaryMarkdown == "태양님이 요약을 보내요.")
        #expect(after.decisionsJSON == decisionsBytes)
        #expect(after.actionItemsJSON == itemsBytes)
    }

    @Test func ambiguousWithoutAllChangesNothing() {
        let result = MeetingNoteEdit.apply([.init(find: "Yunseong", replace: "Taeyang")], to: note())
        #expect(throws: MeetingNoteEdit.Refusal.ambiguous(find: "Yunseong", count: 3)) { try result.get() }
    }

    @Test func notFoundChangesNothingAndNamesAssigneeMatches() {
        let item = MeetingNotes.ActionItem(text: "Send the deck", assigneeName: "Minji")
        let result = MeetingNoteEdit.apply([.init(find: "Minji", replace: "Mina", all: true)],
                                           to: note(items: [item]))
        #expect(throws: MeetingNoteEdit.Refusal.notFound(find: "Minji", assigneeMatches: 1)) { try result.get() }
        let empty = MeetingNoteEdit.apply([.init(find: "", replace: "x")], to: note())
        #expect(throws: MeetingNoteEdit.Refusal.emptyFind) { try empty.get() }
    }

    @Test func severalReplacementsAreAllOrNothing() throws {
        let failing = MeetingNoteEdit.apply([.init(find: "Rowan", replace: "Robin"),
                                             .init(find: "Nobody", replace: "x")], to: note())
        #expect(throws: MeetingNoteEdit.Refusal.self) { try failing.get() }
        let (after, counts) = try MeetingNoteEdit.apply([.init(find: "Rowan", replace: "Robin"),
                                                         .init(find: "launch date", replace: "launch week")],
                                                        to: note()).get()
        #expect(after.summaryMarkdown == "Yunseong will send the recap. Robin thanked Yunseong.")
        #expect(decoded(after.decisionsJSON) == ["Yunseong owns the launch week."])
        #expect(counts == .init(summary: 1, decisions: 1, actionItems: 0))
    }

    @Test func replacementContainingTheFoundTextDoesNotLoop() throws {
        let (after, counts) = try MeetingNoteEdit.apply(
            [.init(find: "Yunseong", replace: "Yunseong Kim", all: true)], to: note(decisions: [])).get()
        #expect(after.summaryMarkdown == "Yunseong Kim will send the recap. Rowan thanked Yunseong Kim.")
        #expect(counts.total == 2)
    }

    // MARK: - Tool entry

    @MainActor final class FakeStore: MeetingNoteStore {
        var note: MeetingNoteSnapshot?
        var saves = 0
        var failNextSave = false
        init(_ note: MeetingNoteSnapshot?) { self.note = note }
        func load() -> MeetingNoteSnapshot? { note }
        func save(_ note: MeetingNoteSnapshot) throws {
            if failNextSave { failNextSave = false; throw CocoaError(.fileWriteUnknown) }
            saves += 1
            self.note = note
        }
    }

    private let rename = #"{"replacements":[{"find":"Yunseong","replace":"Taeyang","all":true}]}"#

    @Test func toolAppliesSavesOnceAndUndoRestoresExactly() throws {
        let original = note()
        let store = FakeStore(original)
        let outcome = MeetingNoteEditTool.run(inputJSON: rename, store: store)
        #expect(outcome.ok)
        #expect(store.saves == 1)
        #expect(store.note?.summaryMarkdown == "Taeyang will send the recap. Rowan thanked Taeyang.")
        #expect(outcome.result.contains("summary 2, decisions 1, action items 0"))
        var receipt = try #require(outcome.receipt)
        #expect(receipt.state == .applied(.init(summary: 2, decisions: 1)))
        #expect(receipt.canUndo(current: store.note))
        #expect(MeetingNoteEditTool.undo(&receipt, store: store))
        #expect(store.note == original)
        #expect(receipt.state == .undone(.init(summary: 2, decisions: 1)))
        #expect(!receipt.canUndo(current: store.note))
    }

    @Test func refusalsNeverSave() throws {
        let store = FakeStore(note())
        let missing = MeetingNoteEditTool.run(
            inputJSON: #"{"replacements":[{"find":"Minji","replace":"Mina"}]}"#, store: store)
        #expect(!missing.ok)
        #expect(missing.result.hasPrefix("Nothing changed"))
        #expect(missing.result.contains("transcript is the verbatim record"))
        #expect(try #require(missing.receipt).state == .refused(.notFound(find: "Minji", assigneeMatches: 0)))
        let ambiguous = MeetingNoteEditTool.run(
            inputJSON: #"{"replacements":[{"find":"Yunseong","replace":"Taeyang"}]}"#, store: store)
        #expect(!ambiguous.ok && ambiguous.result.contains("appears 3 times"))
        let malformed = MeetingNoteEditTool.run(inputJSON: #"{"find":"Yunseong"}"#, store: store)
        #expect(!malformed.ok && malformed.receipt == nil)
        let noNote = MeetingNoteEditTool.run(inputJSON: rename, store: FakeStore(nil))
        #expect(!noNote.ok && noNote.receipt == nil)
        store.failNextSave = true
        let failedSave = MeetingNoteEditTool.run(inputJSON: rename, store: store)
        #expect(!failedSave.ok && failedSave.receipt == nil)
        #expect(store.saves == 0)
        #expect(store.note == note())
    }

    @Test func undoRefusesOnceTheNoteChangedAgain() throws {
        let store = FakeStore(note())
        var first = try #require(MeetingNoteEditTool.run(inputJSON: rename, store: store).receipt)
        let reverse = #"{"replacements":[{"find":"Taeyang","replace":"Yunseong","all":true}]}"#
        let back = MeetingNoteEditTool.run(inputJSON: reverse, store: store)
        #expect(back.ok)
        #expect(store.note == note())
        #expect(!MeetingNoteEditTool.undo(&first, store: store))
        #expect(!first.canUndo(current: store.note))
        #expect(store.note == note())
        #expect(store.saves == 2)
    }

    /// Reviewer's probe q3b: edit 1, edit 2, Undo on edit 1 is refused, Undo on
    /// edit 2 works, and then edit 1 offers Undo again and it works.
    @Test func olderUndoComesBackWhenALaterEditIsUndone() throws {
        let original = MeetingNoteSnapshot(summaryMarkdown: "Yunseong met Rowan.", decisionsJSON: nil, actionItemsJSON: nil)
        let store = FakeStore(original)
        var first = try #require(MeetingNoteEditTool.run(
            inputJSON: #"{"replacements":[{"find":"Yunseong","replace":"Taeyang"}]}"#, store: store).receipt)
        var second = try #require(MeetingNoteEditTool.run(
            inputJSON: #"{"replacements":[{"find":"Rowan","replace":"Robin"}]}"#, store: store).receipt)
        #expect(!first.canUndo(current: store.note))
        #expect(!MeetingNoteEditTool.undo(&first, store: store))
        #expect(store.note?.summaryMarkdown == "Taeyang met Robin.")
        #expect(MeetingNoteEditTool.undo(&second, store: store))
        #expect(store.note?.summaryMarkdown == "Taeyang met Rowan.")
        #expect(first.canUndo(current: store.note))
        #expect(MeetingNoteEditTool.undo(&first, store: store))
        #expect(store.note == original)
    }

    @Test func oneMalformedEntryRejectsTheWholeCall() {
        let store = FakeStore(note())
        for input in [#"{"replacements":[{"find":"Rowan","replace":"Robin"},{"find":"launch"}]}"#,
                      #"{"replacements":[{"find":"Rowan","replace":"Robin"},{"find":7,"replace":"x"}]}"#,
                      #"{"replacements":[{"find":"Rowan","replace":"Robin"},"Rowan"]}"#,
                      #"{"replacements":[{"find":"Rowan","replace":"Robin"},{"find":"","replace":"x"}]}"#,
                      #"{"replacements":[{"find":"Rowan","replace":"Robin","all":1}]}"#,
                      #"{"replacements":[]}"#,
                      #"{"replacements":{"find":"Rowan","replace":"Robin"}}"#] {
            let outcome = MeetingNoteEditTool.run(inputJSON: input, store: store)
            #expect(!outcome.ok, "\(input)")
            #expect(outcome.receipt == nil)
            #expect(outcome.result.hasPrefix("Nothing changed: "))
        }
        let second = MeetingNoteEditTool.run(
            inputJSON: #"{"replacements":[{"find":"Rowan","replace":"Robin"},{"find":"launch"}]}"#, store: store)
        #expect(second.result.contains("entry 2 has no string replace"))
        #expect(store.saves == 0)
        #expect(store.note == note())
    }

    @Test func limitsAtTheBoundaries() throws {
        let long = String(repeating: "a", count: MeetingNoteEdit.maxFindLength)
        let base = MeetingNoteSnapshot(summaryMarkdown: long + " Rowan", decisionsJSON: nil, actionItemsJSON: nil)
        // Exactly at the limits: applied.
        #expect(throws: Never.self) {
            try MeetingNoteEdit.apply([.init(find: long, replace: String(repeating: "b", count: MeetingNoteEdit.maxReplaceLength))],
                                      to: base).get()
        }
        let ten = (0..<MeetingNoteEdit.maxReplacements).map { _ in MeetingNoteEdit.Replacement(find: "Rowan", replace: "Rowan!") }
        let (tenApplied, tenCounts) = try MeetingNoteEdit.apply(ten, to: base).get()
        #expect(tenApplied.summaryMarkdown == long + " Rowan" + String(repeating: "!", count: 10))
        #expect(tenCounts.total == 10)
        // One past each limit: refused, nothing changes.
        #expect(throws: MeetingNoteEdit.Refusal.tooManyReplacements(count: 11)) {
            try MeetingNoteEdit.apply(ten + [.init(find: "Rowan", replace: "Robin")], to: base).get()
        }
        #expect(throws: MeetingNoteEdit.Refusal.findTooLong(find: long + "a")) {
            try MeetingNoteEdit.apply([.init(find: long + "a", replace: "x")], to: base).get()
        }
        #expect(throws: MeetingNoteEdit.Refusal.replaceTooLong(find: "Rowan")) {
            try MeetingNoteEdit.apply([.init(find: "Rowan",
                                             replace: String(repeating: "b", count: MeetingNoteEdit.maxReplaceLength + 1))],
                                      to: base).get()
        }
        // A limit anywhere in the batch refuses it before anything is applied.
        #expect(throws: MeetingNoteEdit.Refusal.noChange(find: "Rowan")) {
            try MeetingNoteEdit.apply([.init(find: long, replace: "x"), .init(find: "Rowan", replace: "Rowan")], to: base).get()
        }
    }

    @Test func anEmptyListOfReplacementsIsRefused() {
        #expect(throws: MeetingNoteEdit.Refusal.emptyFind) {
            try MeetingNoteEdit.apply([], to: note()).get()
        }
    }

    @Test func limitRefusalsTellTheModelToMakeItSmaller() throws {
        let store = FakeStore(note())
        let same = MeetingNoteEditTool.run(
            inputJSON: #"{"replacements":[{"find":"Rowan","replace":"Rowan"}]}"#, store: store)
        #expect(!same.ok && same.result.contains("nothing to change"))
        #expect(try #require(same.receipt).state == .refused(.noChange(find: "Rowan")))
        let entries = (0...MeetingNoteEdit.maxReplacements).map { _ in #"{"find":"Rowan","replace":"Robin"}"# }
        let many = MeetingNoteEditTool.run(inputJSON: #"{"replacements":["# + entries.joined(separator: ",") + "]}",
                                           store: store)
        #expect(!many.ok && many.result.contains("Make the change smaller"))
        #expect(store.saves == 0)
        #expect(store.note == note())
    }

    @Test func aChainThatEndsWhereItStartedIsAlreadyTheSame() throws {
        let store = FakeStore(note())
        let swapBack = MeetingNoteEditTool.run(inputJSON: #"{"replacements":[{"find":"Yunseong","replace":"Taeyang","all":true},{"find":"Taeyang","replace":"Yunseong","all":true}]}"#, store: store)
        #expect(!swapBack.ok)
        #expect(swapBack.result.contains("nothing to change"))
        #expect(try #require(swapBack.receipt).state == .refused(.noChange(find: "Yunseong")))
        #expect(store.saves == 0)
        #expect(store.note == note())
        // A chain that does end somewhere else still applies.
        let (after, _) = try MeetingNoteEdit.apply([.init(find: "Rowan", replace: "Robin"),
                                                    .init(find: "Robin", replace: "Robin Lee")], to: note()).get()
        #expect(after.summaryMarkdown == "Yunseong will send the recap. Robin Lee thanked Yunseong.")
    }

    @Test func findNeedsALetterOrDigit() throws {
        let base = MeetingNoteSnapshot(summaryMarkdown: "Rowan met Yun.\n\n- a, b\n- 3 items", decisionsJSON: nil, actionItemsJSON: nil)
        for find in ["\n", " ", ", ", "- ", "\n\n", "…", "·"] {
            #expect(throws: MeetingNoteEdit.Refusal.findHasNoWords(find: find)) {
                try MeetingNoteEdit.apply([.init(find: find, replace: "", all: true)], to: base).get()
            }
        }
        // One letter or one digit is enough, in any script.
        #expect(throws: Never.self) { try MeetingNoteEdit.apply([.init(find: "a,", replace: "c,")], to: base).get() }
        #expect(throws: Never.self) { try MeetingNoteEdit.apply([.init(find: "3", replace: "4")], to: base).get() }
        let korean = MeetingNoteSnapshot(summaryMarkdown: "윤성 님", decisionsJSON: nil, actionItemsJSON: nil)
        #expect(throws: Never.self) { try MeetingNoteEdit.apply([.init(find: "윤성", replace: "태양")], to: korean).get() }
    }

    @Test func findTextsOfOneCallAreBoundedTogether() throws {
        // Finds of 400, 400 and 200 characters: exactly 1,000 together. Each matches once.
        let parts = ["a", "b", "c"].map { String(repeating: $0, count: 400) }
        let summary = parts[0] + " " + parts[1] + " " + String(parts[2].prefix(201)) + "d"
        let base = MeetingNoteSnapshot(summaryMarkdown: summary, decisionsJSON: nil, actionItemsJSON: nil)
        let atLimit = [MeetingNoteEdit.Replacement(find: parts[0], replace: "A"),
                       .init(find: parts[1], replace: "B"),
                       .init(find: String(parts[2].prefix(199)) + "d", replace: "C")]
        #expect(atLimit.reduce(0) { $0 + $1.find.count } == MeetingNoteEdit.maxTotalFindLength)
        #expect(throws: Never.self) { try MeetingNoteEdit.apply(atLimit, to: base).get() }
        let overLimit = atLimit.dropLast() + [.init(find: String(parts[2].prefix(200)) + "d", replace: "C")]
        #expect(throws: MeetingNoteEdit.Refusal.findsTooLong(total: 1_001)) {
            try MeetingNoteEdit.apply(Array(overLimit), to: base).get()
        }
    }

    @Test func atMostThreeAppliedEditsPerReply() throws {
        let store = FakeStore(MeetingNoteSnapshot(summaryMarkdown: "One two three four five.", decisionsJSON: nil, actionItemsJSON: nil))
        var turn: [MeetingNoteEditReceipt] = []
        func call(_ find: String, _ replace: String) -> MeetingNoteEditTool.Outcome {
            let outcome = MeetingNoteEditTool.run(
                inputJSON: #"{"replacements":[{"find":"\#(find)","replace":"\#(replace)"}]}"#, store: store,
                earlierThisTurn: turn)
            if let receipt = outcome.receipt { turn.append(receipt) }
            return outcome
        }
        #expect(call("One", "1").ok)
        // A refused attempt does not use up the reply's budget.
        #expect(!call("Six", "6").ok)
        #expect(call("two", "2").ok)
        #expect(call("three", "3").ok)
        let fourth = call("four", "4")
        #expect(!fourth.ok)
        #expect(fourth.result.contains("Stop changing the note now"))
        #expect(fourth.result.contains("ask them before changing more"))
        #expect(try #require(fourth.receipt).state == .refused(.turnLimit(applied: 3)))
        #expect(store.note?.summaryMarkdown == "1 2 3 four five.")
        #expect(store.saves == 3)
        // The next reply starts with a fresh budget.
        #expect(MeetingNoteEditTool.run(inputJSON: #"{"replacements":[{"find":"four","replace":"4"}]}"#, store: store).ok)
    }

    @Test func toolDescriptionStatesTheBounds() {
        let text = MeetingNoteEditTool.spec.description
        for bound in ["at most 10 replacements", "up to 400 characters", "at least one letter or digit",
                      "up to 1000 characters", "up to 800 characters", "At most 3 changes per reply",
                      "stop and ask the user"] {
            #expect(text.contains(bound), "\(bound)")
        }
    }

    @Test func instructionMatchesWhetherTheToolIsOffered() {
        #expect(MeetingNoteEditTool.instruction(toolOffered: true).contains(MeetingNoteEditTool.name))
        let fallback = MeetingNoteEditTool.instruction(toolOffered: false)
        #expect(!fallback.contains(MeetingNoteEditTool.name))
        #expect(fallback.contains("cannot change the meeting note"))
        #expect(fallback.contains("Never say"))
    }

    @Test func fallbackAfterAnEditInThisTurnReportsItInsteadOfDenyingIt() throws {
        let store = FakeStore(note())
        let applied = try #require(MeetingNoteEditTool.run(
            inputJSON: #"{"replacements":[{"find":"Yunseong","replace":"Taeyang","all":true}]}"#, store: store).receipt)
        let refused = try #require(MeetingNoteEditTool.run(
            inputJSON: #"{"replacements":[{"find":"Minji","replace":"Mina"}]}"#, store: store).receipt)
        let text = MeetingNoteEditTool.instruction(toolOffered: false, madeThisTurn: [refused, applied])
        #expect(text.contains("WAS changed"))
        #expect(text.contains(#""Yunseong" -> "Taeyang""#))
        #expect(!text.contains("Minji"))
        #expect(!text.contains("Never say"))
        #expect(!text.contains(MeetingNoteEditTool.name))
        // Only refused attempts: nothing changed, so the plain fallback line.
        #expect(MeetingNoteEditTool.instruction(toolOffered: false, madeThisTurn: [refused])
                == MeetingNoteEditTool.instruction(toolOffered: false))
        // The Claude path is not affected by earlier edits.
        #expect(MeetingNoteEditTool.instruction(toolOffered: true, madeThisTurn: [applied])
                == MeetingNoteEditTool.instruction(toolOffered: true))
    }

    @Test func recordingStoreWritesTheSessionNoteOnly() throws {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self])
        let container = try ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        let context = ModelContext(container)
        let record = RecordingSession(title: "Fictional review", source: .voiceMemo, directoryName: "fixture")
        let stored = SessionNote(roughMarkdown: "Ask Yunseong")
        stored.summaryMarkdown = "Yunseong will send the recap."
        record.note = stored
        record.segments = [StoredSegment(text: "Yunseong speaking.", start: 0, end: 1, channel: .microphone,
                                         speakerKey: "Yunseong", isFinal: true)]
        context.insert(record)
        try context.save()
        record.updatedAt = Date(timeIntervalSince1970: 0)

        let store = RecordingNoteStore(record: record)
        let outcome = MeetingNoteEditTool.run(
            inputJSON: #"{"replacements":[{"find":"Yunseong","replace":"Taeyang","all":true}]}"#, store: store)
        #expect(outcome.ok)
        #expect(record.note?.summaryMarkdown == "Taeyang will send the recap.")
        #expect(record.note?.roughMarkdown == "Ask Yunseong")
        #expect(record.segments[0].text == "Yunseong speaking.")
        #expect(record.segments[0].speakerKey == "Yunseong")
        #expect(record.updatedAt > Date(timeIntervalSince1970: 0))
        #expect(!context.hasChanges)

        var receipt = try #require(outcome.receipt)
        #expect(MeetingNoteEditTool.undo(&receipt, store: store))
        #expect(record.note?.summaryMarkdown == "Yunseong will send the recap.")
        #expect(record.note?.decisionsJSON == nil && record.note?.actionItemsJSON == nil)
    }

    @Test func routerKeepsNoteEditsInTheChatOnlyWhenAsked() async throws {
        let probe = RouterText()
        let router = ChatRouter(transport: { body in
            await probe.set((body["messages"] as? [[String: Any]])?.first?["content"] as? String ?? "")
            return Data(#"{"content":[{"type":"tool_use","input":{"mode":"answer"}}]}"#.utf8)
        })
        _ = try await router.route("It is not Yunseong, it is Taeyang", running: [], editsNote: true)
        #expect(await probe.text.contains("edit the note"))
        _ = try await router.route("Draft the recap", running: [])
        #expect(await !probe.text.contains("edit the note"))
    }
}

private actor RouterText {
    var text = ""
    func set(_ value: String) { text = value }
}
