import Foundation
import SwiftData
import Testing
@testable import ArcaVoiceKit
@testable import Intelligence

@Suite @MainActor struct MeetingNoteEditTests {
    private func encode<T: Encodable>(_ value: T) -> Data { try! JSONEncoder().encode(value) }

    private let summary = "## Recap\nYunseong will send the recap.\n- Rowan thanked Yunseong.\n\n- Budget next week."

    private func note(summary: String? = nil,
                      decisions: [String] = ["Yunseong owns the launch date.", "Ship in May."],
                      items: [MeetingNotes.ActionItem] = [MeetingNotes.ActionItem(text: "Ask Yunseong for the deck")])
        -> MeetingNoteSnapshot {
        MeetingNoteSnapshot(summaryMarkdown: summary ?? self.summary, decisionsJSON: encode(decisions),
                            actionItemsJSON: encode(items))
    }

    private func decoded(_ data: Data?) -> [String] { try! JSONDecoder().decode([String].self, from: data!) }
    private func items(_ data: Data?) -> [MeetingNotes.ActionItem] {
        try! JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data!)
    }

    /// The tag of line `number` of `section` in `snapshot`.
    private func tag(_ snapshot: MeetingNoteSnapshot, _ section: MeetingNoteSection, _ number: Int) -> String {
        Hashline.tag(number, snapshot.lines(section)[number - 1])
    }

    private func json(_ edits: [[String: Any]]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: ["edits": edits]), as: UTF8.self)
    }

    /// As in the canonical engine: `lines: ""` is one blank line, `null` or
    /// `[]` deletes.
    @Test func anEmptyStringIsABlankLineAndNullDeletes() {
        let before = MeetingNoteSnapshot(summaryMarkdown: "One\nTwo\nThree", decisionsJSON: nil, actionItemsJSON: nil)
        let blank = FakeStore(before)
        _ = MeetingNoteEditTool.run(inputJSON: json([["section": "summary", "op": "replace",
                                                       "pos": tag(before, .summary, 2), "lines": ""]]), store: blank)
        #expect(blank.note?.summaryMarkdown == "One\n\nThree")
        let deleted = FakeStore(before)
        _ = MeetingNoteEditTool.run(inputJSON: json([["section": "summary", "op": "replace",
                                                       "pos": tag(before, .summary, 2), "lines": NSNull()]]), store: deleted)
        #expect(deleted.note?.summaryMarkdown == "One\nThree")
    }

    /// Each changed section has its own header in the result, so the tags of
    /// one section are never read as part of the one before.
    @Test func theResultSeparatesChangedSections() {
        let before = note()
        let store = FakeStore(before)
        let outcome = MeetingNoteEditTool.run(inputJSON: json([
            ["section": "summary", "op": "replace", "pos": tag(before, .summary, 2), "lines": ["Taeyang will send the recap."]],
            ["section": "decisions", "op": "replace", "pos": tag(before, .decisions, 1), "lines": ["Taeyang owns the launch date."]],
        ]), store: store)
        #expect(outcome.ok)
        #expect(outcome.result.contains("\n\n[summary]\n1#"))
        #expect(outcome.result.contains("\n\n[decisions]\n1#"))
    }

    /// A replace whose `pos` is blank is the one line at `end`, and counts.
    @Test func aReplaceWithOnlyEndCountsTowardsTheCap() {
        let lines = (1...60).map { "line \($0)" }
        let before = MeetingNoteSnapshot(summaryMarkdown: lines.joined(separator: "\n"), decisionsJSON: nil, actionItemsJSON: nil)
        let range: [String: Any] = ["section": "summary", "op": "replace", "pos": tag(before, .summary, 1),
                                    "end": tag(before, .summary, 40), "lines": ["x"]]
        let endOnly: [String: Any] = ["section": "summary", "op": "replace", "pos": " ", "end": tag(before, .summary, 50),
                                      "lines": ["y"]]
        let store = FakeStore(before)
        #expect(!MeetingNoteEditTool.run(inputJSON: json([range, endOnly]), store: store).ok)
        #expect(store.note?.summaryMarkdown == before.summaryMarkdown)
        #expect(MeetingNoteEditTool.run(inputJSON: json([range]), store: store).ok)
    }

    // MARK: - Sections

    @Test func sectionsAreNumberedSeparately() {
        let snapshot = note()
        #expect(snapshot.lines(.summary) == ["## Recap", "Yunseong will send the recap.", "- Rowan thanked Yunseong.", "",
                                             "- Budget next week."])
        #expect(snapshot.lines(.decisions) == ["Yunseong owns the launch date.", "Ship in May."])
        #expect(snapshot.lines(.actionItems) == ["Ask Yunseong for the deck"])
        #expect(snapshot.taggedLines(.decisions)
                == "1#\(Hashline.lineHash(1, "Yunseong owns the launch date."))|Yunseong owns the launch date.\n"
                + "2#\(Hashline.lineHash(2, "Ship in May."))|Ship in May.")
        let empty = MeetingNoteSnapshot(summaryMarkdown: nil, decisionsJSON: nil, actionItemsJSON: nil)
        #expect(empty.lines(.summary).isEmpty && empty.lines(.decisions).isEmpty && empty.lines(.actionItems).isEmpty)
    }

    @Test func aNameCorrectionAcrossSectionsKeepsItemFields() throws {
        let item = MeetingNotes.ActionItem(id: UUID(), text: "Ask Yunseong for the deck", assigneeName: "Rowan",
                                           due: Date(timeIntervalSince1970: 1_800_000_000), dueText: "Fri",
                                           todoTaskUID: "task-1", calendarEventID: "event-1")
        let before = note(items: [item, MeetingNotes.ActionItem(text: "Book the room", assigneeName: "Yunseong")])
        let edits: [MeetingNoteEdit.Edit] = [
            .init(section: .summary, op: .replace, pos: tag(before, .summary, 2), end: tag(before, .summary, 3),
                  lines: ["Taeyang will send the recap.", "- Rowan thanked Taeyang."]),
            .init(section: .decisions, op: .replace, pos: tag(before, .decisions, 1), lines: ["Taeyang owns the launch date."]),
            .init(section: .actionItems, op: .replace, pos: tag(before, .actionItems, 1), lines: ["Ask Taeyang for the deck"]),
        ]
        let (after, changes) = try MeetingNoteEdit.apply(edits, to: before).get()
        #expect(after.summaryMarkdown == "## Recap\nTaeyang will send the recap.\n- Rowan thanked Taeyang.\n\n- Budget next week.")
        #expect(decoded(after.decisionsJSON) == ["Taeyang owns the launch date.", "Ship in May."])
        let edited = items(after.actionItemsJSON)
        #expect(edited.count == 2)
        #expect(edited[0].text == "Ask Taeyang for the deck")
        #expect(edited[0].id == item.id && edited[0].assigneeName == "Rowan" && edited[0].due == item.due
                && edited[0].dueText == "Fri" && edited[0].todoTaskUID == "task-1" && edited[0].calendarEventID == "event-1")
        // An assignee is never changed, even when it is the corrected name.
        #expect(edited[1].text == "Book the room" && edited[1].assigneeName == "Yunseong")
        #expect(changes.count(in: .summary) == 2 && changes.count(in: .decisions) == 1 && changes.count(in: .actionItems) == 1)
        #expect(changes.lines[0] == .init(section: .summary, before: "Yunseong will send the recap.",
                                          after: "Taeyang will send the recap."))
    }

    @Test func summaryTakesInsertsAndDeletes() throws {
        let before = note()
        let (after, changes) = try MeetingNoteEdit.apply([
            .init(section: .summary, op: .append, pos: tag(before, .summary, 3), lines: ["- The launch moves to May."]),
            .init(section: .summary, op: .replace, pos: tag(before, .summary, 5), lines: []),
            .init(section: .summary, op: .prepend, lines: ["Fictional kickoff."]),
        ], to: before).get()
        #expect(after.summaryMarkdown
                == "Fictional kickoff.\n## Recap\nYunseong will send the recap.\n- Rowan thanked Yunseong.\n- The launch moves to May.\n")
        #expect(changes.lines == [
            .init(section: .summary, before: nil, after: "Fictional kickoff."),
            .init(section: .summary, before: nil, after: "- The launch moves to May."),
            .init(section: .summary, before: "- Budget next week.", after: nil),
        ])
        let emptySummary = MeetingNoteSnapshot(summaryMarkdown: nil, decisionsJSON: nil, actionItemsJSON: nil)
        let (first, _) = try MeetingNoteEdit.apply([.init(section: .summary, op: .append, lines: ["First line."])],
                                                   to: emptySummary).get()
        #expect(first.summaryMarkdown == "First line.")
    }

    @Test func untouchedSectionsKeepTheirExactBytes() throws {
        let decisionsBytes = Data(#"["Keep   this  spacing"]"#.utf8)
        let itemsBytes = Data(#"[{"text":"Untouched","assigneeName":"Rowan"}]"#.utf8)
        let before = MeetingNoteSnapshot(summaryMarkdown: "윤성님이 요약을 보내요.\n둘째 줄",
                                         decisionsJSON: decisionsBytes, actionItemsJSON: itemsBytes)
        let (after, _) = try MeetingNoteEdit.apply(
            [.init(section: .summary, op: .replace, pos: tag(before, .summary, 1), lines: ["태양님이 요약을 보내요."])],
            to: before).get()
        #expect(after.summaryMarkdown == "태양님이 요약을 보내요.\n둘째 줄")
        #expect(after.decisionsJSON == decisionsBytes)
        #expect(after.actionItemsJSON == itemsBytes)
        // A decision edit leaves the summary string and the items bytes alone.
        let (second, _) = try MeetingNoteEdit.apply(
            [.init(section: .decisions, op: .replace, pos: tag(before, .decisions, 1), lines: ["Keep this spacing"])],
            to: before).get()
        #expect(second.summaryMarkdown == before.summaryMarkdown)
        #expect(second.actionItemsJSON == itemsBytes)
    }

    @Test func decisionsAndItemsOnlyTakeAOneLineReplace() {
        let before = note()
        let d1 = tag(before, .decisions, 1), d2 = tag(before, .decisions, 2), a1 = tag(before, .actionItems, 1)
        let refused: [MeetingNoteEdit.Edit] = [
            .init(section: .decisions, op: .append, pos: d1, lines: ["New decision"]),
            .init(section: .decisions, op: .prepend, lines: ["New decision"]),
            .init(section: .decisions, op: .replace, pos: d1, lines: []),
            .init(section: .decisions, op: .replace, pos: d1, end: d2, lines: ["Merged"]),
            .init(section: .decisions, op: .replace, pos: d1, lines: ["Two", "lines"]),
            .init(section: .decisions, op: .replace, pos: d1, lines: ["   "]),
            .init(section: .actionItems, op: .append, lines: ["New item"]),
            .init(section: .actionItems, op: .replace, pos: a1, lines: []),
        ]
        for edit in refused {
            #expect(throws: MeetingNoteEdit.Refusal.notAllowed(section: edit.section, edit: 1), "\(edit)") {
                try MeetingNoteEdit.apply([edit], to: before).get()
            }
        }
        // `end` equal to `pos` and an echoed tag prefix are still one line.
        #expect(throws: Never.self) {
            try MeetingNoteEdit.apply([.init(section: .decisions, op: .replace, pos: d1, end: d1,
                                             lines: ["1#ZZ|Taeyang owns the launch date."])], to: before).get()
        }
    }

    @Test func oneBadEditRefusesTheWholeCall() {
        let before = note()
        let good = MeetingNoteEdit.Edit(section: .summary, op: .replace, pos: tag(before, .summary, 2), lines: ["Changed."])
        let stale = MeetingNoteEdit.Edit(section: .decisions, op: .replace,
                                         pos: "1#\(Hashline.lineHash(1, "Someone else owns it."))", lines: ["x"])
        let result = MeetingNoteEdit.apply([good, stale], to: before)
        guard case .failure(.tagMismatch(let message)) = result else {
            Issue.record("\(result)")
            return
        }
        #expect(message.hasPrefix(#"In section "decisions": 1 line has changed since last read."#))
        #expect(message.contains(">>> \(tag(before, .decisions, 1))|Yunseong owns the launch date."))
        let outside = MeetingNoteEdit.Edit(section: .actionItems, op: .replace, pos: "4#ZZ", lines: ["x"])
        #expect(throws: MeetingNoteEdit.Refusal.outOfRange(
            message: #"In section "action_items": Line number 4 out of bounds (there are 1 lines)"#)) {
            try MeetingNoteEdit.apply([good, outside], to: before).get()
        }
        let backwards = MeetingNoteEdit.Edit(section: .summary, op: .replace, pos: tag(before, .summary, 3),
                                             end: tag(before, .summary, 1), lines: ["x"])
        #expect(throws: MeetingNoteEdit.Refusal.invalidEdit(
            message: #"In section "summary": Invalid range: start line 3 cannot be greater than end line 1"#)) {
            try MeetingNoteEdit.apply([backwards], to: before).get()
        }
    }

    @Test func boundsAtTheLimits() throws {
        let lines = (1...12).map { "Line \($0)" }
        let base = MeetingNoteSnapshot(summaryMarkdown: lines.joined(separator: "\n"), decisionsJSON: nil, actionItemsJSON: nil)
        let ten = (1...MeetingNoteEdit.maxEdits).map {
            MeetingNoteEdit.Edit(section: .summary, op: .replace, pos: Hashline.tag($0, "Line \($0)"), lines: ["L\($0)"])
        }
        #expect(throws: Never.self) { try MeetingNoteEdit.apply(ten, to: base).get() }
        let eleven = ten + [.init(section: .summary, op: .replace, pos: Hashline.tag(11, "Line 11"), lines: ["L11"])]
        #expect(throws: MeetingNoteEdit.Refusal.tooManyEdits(count: 11)) { try MeetingNoteEdit.apply(eleven, to: base).get() }
        // 4,000 characters of new text across the call pass; 4,001 do not.
        let halves = [String(repeating: "a", count: 1_999), String(repeating: "b", count: 2_000)]
        let atLimit = MeetingNoteEdit.Edit(section: .summary, op: .replace, pos: Hashline.tag(1, "Line 1"), lines: halves)
        #expect(halves.joined(separator: "\n").count == MeetingNoteEdit.maxNewText)
        #expect(throws: Never.self) { try MeetingNoteEdit.apply([atLimit], to: base).get() }
        var over = atLimit
        over.lines[0] += "a"
        #expect(throws: MeetingNoteEdit.Refusal.tooLarge(characters: 4_001)) { try MeetingNoteEdit.apply([over], to: base).get() }
    }

    @Test func anEditThatLeavesTheNoteAsItWasIsAlreadyTheSame() {
        let before = note()
        #expect(throws: MeetingNoteEdit.Refusal.noChange) {
            try MeetingNoteEdit.apply([.init(section: .decisions, op: .replace, pos: tag(before, .decisions, 2),
                                             lines: ["Ship in May."])], to: before).get()
        }
        #expect(throws: MeetingNoteEdit.Refusal.invalidEdit(message: "edits is empty.")) {
            try MeetingNoteEdit.apply([], to: before).get()
        }
    }

    @Test func lineChangesPairReplacementsAndKeepInsertsAndDeletes() {
        let diff = MeetingNoteEdit.lineChanges(from: ["a", "b", "c", "d"], to: ["a", "B", "c", "new", "d", "e"], in: .summary)
        #expect(diff.changes == [.init(section: .summary, before: "b", after: "B"),
                                 .init(section: .summary, before: nil, after: "new"),
                                 .init(section: .summary, before: nil, after: "e")])
        #expect(diff.addedIndexes == [1, 3, 5])
        #expect(MeetingNoteEdit.lineChanges(from: ["a", "b"], to: ["b"], in: .summary)
                .changes == [.init(section: .summary, before: "a", after: nil)])
    }

    @Test func receiptRowsShowFocusedExcerpts() {
        // A change inside a long line: two rows with the changed part and context.
        let long = "The recap, the deck and the budget note all go to Fictional Yunseong this week."
        let new = long.replacingOccurrences(of: "Fictional Yunseong", with: "Fictional Taeyang")
        let rows = MeetingNoteEdit.Changes(lines: [.init(section: .summary, before: long, after: new)]).receiptRows().rows
        #expect(rows.count == 1 && rows[0].contains("\n"))
        #expect(rows[0].hasPrefix("− ") && rows[0].contains("+ "))
        #expect(rows[0].contains("Yunseong") && rows[0].contains("Taeyang"))
        #expect(!rows[0].contains("The recap, the deck"))
        // A small change in a short line stays one "before → after" row.
        let small = MeetingNoteEdit.Changes(lines: [.init(section: .summary, before: "Ship in May", after: "Ship in June")]).receiptRows().rows
        #expect(small == ["Ship in May → Ship in June"])
    }

    @Test func receiptRowsStripMarkersNameBlanksAndSpacing() {
        let changes = MeetingNoteEdit.Changes(lines: [
            .init(section: .summary, before: nil, after: "- 예산은 다음 주에 정해요"),
            .init(section: .summary, before: "> 인용 문장", after: nil),
            .init(section: .summary, before: "", after: nil),
            .init(section: .decisions, before: "  - 들여쓴 결정", after: "- 들여쓴 결정"),
            .init(section: .actionItems, before: "2. 두 번째 항목", after: nil),
        ])
        let (rows, more) = changes.receiptRows()
        let blank = L("(빈 줄)", "(blank line)")
        let spacing = L("(공백만 바뀜)", "(spacing only)")
        #expect(rows == ["+ 예산은 다음 주에 정해요", "− 인용 문장", "− \(blank)", "들여쓴 결정 \(spacing)"])
        #expect(more == 1)
    }

    @Test func orderedListDatesKeepTheirMarkerAndHeadingsDoNot() {
        let rows = MeetingNoteEdit.Changes(lines: [
            .init(section: .summary, before: "1. 첫 항목", after: nil),
            .init(section: .summary, before: "2026. 11. 17. 출시", after: nil),
            .init(section: .summary, before: "##### 작은 제목", after: nil),
            .init(section: .summary, before: "* 별표 항목", after: nil),
        ]).receiptRows().rows
        #expect(rows == ["− 1. 첫 항목", "− 2026. 11. 17. 출시", "− 작은 제목", "− 별표 항목"])
        let spacing = MeetingNoteEdit.Changes(lines: [.init(section: .summary, before: "둘째  줄", after: "둘째 줄")]).receiptRows().rows
        #expect(spacing == ["둘째 줄 \(L("(공백만 바뀜)", "(spacing only)"))"])
    }

    @Test func aLineReplacedByABlankShowsTheBlankMarkerOnTheAfterSide() {
        let rows = MeetingNoteEdit.Changes(lines: [
            .init(section: .summary, before: "Gone line", after: ""),
            .init(section: .summary, before: "   ", after: "Kept line"),
        ]).receiptRows().rows
        let blank = L("(빈 줄)", "(blank line)")
        #expect(rows.count == 2)
        #expect(rows[0].hasSuffix("→ \(blank)"))
        #expect(rows[1].contains("→ Kept line") || rows[1].hasPrefix("\(blank) → "))
    }

    @Test func eachSideOfARowIsAtMostSixtyCharacters() {
        let hugeBefore = String(repeating: "가", count: 588)
        let hugeAfter = String(repeating: "나", count: 588)
        for changes in [MeetingNoteEdit.Changes(lines: [.init(section: .summary, before: hugeBefore, after: hugeAfter)]),
                        MeetingNoteEdit.Changes(lines: [.init(section: .summary, before: hugeBefore, after: nil)]),
                        MeetingNoteEdit.Changes(lines: [.init(section: .summary, before: nil, after: hugeAfter)])] {
            let (rows, _) = changes.receiptRows()
            #expect(!rows.isEmpty)
            for row in rows {
                for line in row.split(separator: "\n") {
                    if line.contains(" → ") {
                        for side in line.split(separator: " → ") {
                            #expect(side.count <= 60, "\(side.count)")
                        }
                    } else if line.hasPrefix("− ") || line.hasPrefix("+ ") {
                        #expect(line.dropFirst(2).count <= 60, "\(line.dropFirst(2).count)")
                    }
                }
            }
        }
    }

    private func cappedBase() -> (MeetingNoteSnapshot, (Int, Int) -> MeetingNoteEdit.Edit) {
        let lines = (1...45).map { "Line \($0)" }
        let base = MeetingNoteSnapshot(summaryMarkdown: lines.joined(separator: "\n"),
                                       decisionsJSON: encode(["One decision."]), actionItemsJSON: nil)
        return (base, { from, to in
            .init(section: .summary, op: .replace, pos: Hashline.tag(from, lines[from - 1]),
                  end: Hashline.tag(to, lines[to - 1]), lines: ["R\(from)"])
        })
    }

    @Test func capFirst() throws {
        let (base, rangeEdit) = cappedBase()
        #expect(throws: Never.self) { try MeetingNoteEdit.apply([rangeEdit(1, 20), rangeEdit(21, 40)], to: base).get() }
    }

    @Test func capSecond() {
        let (base, rangeEdit) = cappedBase()
        #expect(throws: MeetingNoteEdit.Refusal.tooManyReplacedLines(count: 41)) {
            try MeetingNoteEdit.apply([rangeEdit(1, 41)], to: base).get()
        }
    }

    @Test func capThird() {
        let (base, rangeEdit) = cappedBase()
        #expect(throws: MeetingNoteEdit.Refusal.tooManyReplacedLines(count: 41)) {
            try MeetingNoteEdit.apply([rangeEdit(1, 30), rangeEdit(31, 40),
                                       .init(section: .decisions, op: .replace, pos: tag(base, .decisions, 1), lines: ["x"])],
                                      to: base).get()
        }
    }

    @Test func capFourth() throws {
        let (base, rangeEdit) = cappedBase()
        #expect(throws: Never.self) {
            try MeetingNoteEdit.apply([.init(section: .summary, op: .append, pos: Hashline.tag(1, "Line 1"), lines: ["x"]),
                                       rangeEdit(2, 41)], to: base).get()
        }
    }

    /// B2: model-supplied line numbers must never overflow the count.
    @Test func absurdLineNumbersRefuseInsteadOfCrashing() {
        let (base, _) = cappedBase()
        let store = FakeStore(base)
        let crashing: [[String: Any]] = [
            ["section": "summary", "op": "replace", "pos": "0#ZZ", "end": "9223372036854775807#ZZ", "lines": ["x"]],
            ["section": "summary", "op": "replace", "pos": "1#ZZ", "end": "9999999999999999999999999#ZZ", "lines": ["x"]],
            ["section": "summary", "op": "replace", "pos": "2#ZZ", "end": "9999999999999999999999999#ZZ", "lines": ["x"]],
        ]
        for edit in crashing {
            let outcome = MeetingNoteEditTool.run(inputJSON: json([edit]), store: store)
            #expect(!outcome.ok, "\(edit)")
            #expect(outcome.result.hasPrefix("Nothing changed"))
            #expect(store.saves == 0)
        }
    }

    /// A replace with only `end` is one line and counts toward the cap.
    @Test func anEndOnlyReplaceCountsTowardTheCap() throws {
        let (base, rangeEdit) = cappedBase()
        let lines = (1...45).map { "Line \($0)" }
        let endOnly = MeetingNoteEdit.Edit(section: .summary, op: .replace, pos: nil, end: Hashline.tag(45, "Line 45"), lines: ["R45"])
        // 40 from the range plus the end-only line: over the cap.
        #expect(throws: MeetingNoteEdit.Refusal.tooManyReplacedLines(count: 41)) {
            try MeetingNoteEdit.apply([rangeEdit(1, 40), endOnly], to: base).get()
        }
        // As a parsed tool call, only `end` is one line: 39 + 1 passes.
        let less = MeetingNoteEdit.Edit(section: .summary, op: .replace, pos: Hashline.tag(1, "Line 1"),
                                        end: Hashline.tag(39, "Line 39"), lines: ["R1"])
        #expect(throws: Never.self) { try MeetingNoteEdit.apply([less, endOnly], to: base).get() }
        #expect(lines.count == 45)
    }

    /// Thousands of calls with extreme numbers must only ever return.
    @Test func extremeNumbersOnlyReturn() {
        let store = FakeStore(note())
        let numbers = ["0", "1", "2", "6", String(Int.max), "9999999999999999999",
                       "1234567890123456789012345", "017", "0000", "9223372036854775806"]
        let tags = numbers.map { "\($0)#ZZ" }
        var seed: UInt64 = 0x9E37_79B9_7F4A_7C15
        func rnd(_ bound: Int) -> Int {
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int(seed >> 33) % bound
        }
        let sections = ["summary", "decisions", "action_items"]
        let ops = ["replace", "append", "prepend"]
        for _ in 0..<3_000 {
            var edit: [String: Any] = ["section": sections[rnd(3)], "op": ops[rnd(3)]]
            if rnd(4) > 0 { edit["lines"] = rnd(6) == 0 ? NSNull() : ["x"] }
            if rnd(4) > 0 { edit["pos"] = tags[rnd(tags.count)] }
            if rnd(4) > 0 { edit["end"] = tags[rnd(tags.count)] }
            let outcome = MeetingNoteEditTool.run(inputJSON: json([edit]), store: store)
            #expect(outcome.result.count <= MeetingNoteEditTool.maxResult)
        }
    }

    @Test func capToolRefusal() {
        let (base, rangeEdit) = cappedBase()
        let store = FakeStore(base)
        let outcome = MeetingNoteEditTool.run(inputJSON: json([["section": "summary", "op": "replace",
                                                                "pos": Hashline.tag(1, "Line 1"),
                                                                "end": Hashline.tag(41, "Line 41"), "lines": ["x"]]]),
                                              store: store)
        #expect(!outcome.ok && outcome.result.contains("would replace 41 lines together"))
        #expect(outcome.result.contains("or ask the user"))
        #expect(store.saves == 0)
    }

    @Test func aLongResultListsAWindowAroundTheChangedLines() throws {
        let line = "The fictional team reviews the draft, the budget and the launch plan in detail. "
        var summary = ""
        for index in 1...130 { summary += "Line \(index) start. " + line + "\n" }
        summary += "Last line."
        let before = MeetingNoteSnapshot(summaryMarkdown: String(summary.dropLast()), decisionsJSON: nil, actionItemsJSON: nil)
        let lines = before.lines(.summary)
        #expect(before.taggedLines(.summary).count > 6_000)
        func edit(_ index: Int) -> MeetingNoteEdit.Edit {
            .init(section: .summary, op: .replace, pos: Hashline.tag(index, lines[index - 1]),
                  lines: [lines[index - 1].replacingOccurrences(of: "reviews", with: "revises")])
        }
        let edits = [edit(105), edit(125)]
        let newLines = edits.map { $0.lines[0] }
        let store = FakeStore(before)
        let outcome = MeetingNoteEditTool.run(inputJSON: json(edits.map { edit -> [String: Any] in
            ["section": "summary", "op": "replace", "pos": edit.pos!, "lines": edit.lines]
        }), store: store)
        #expect(outcome.ok)
        #expect(outcome.result.count <= MeetingNoteEditTool.maxResult)
        for (number, newLine) in zip([105, 125], newLines) {
            #expect(outcome.result.contains(Hashline.tag(number, newLine)))
        }
        #expect(outcome.result.contains("may differ from what you read"))
        #expect(!outcome.result.contains("moved by"))
        #expect(outcome.result.contains("    ..."))
        #expect(outcome.result.contains("Tell the user in one short line what changed"))
    }

    /// Three big changed sections: windows for all, every line cut, inside the budget.
    /// Three big changed sections: windows for all, every line cut, inside the budget.
    @Test func aBigThreeSectionResultStaysWithinTheBudget() throws {
        let paragraph = String(repeating: "요약 문장입니다. ", count: 16) // 96 chars
        let summary = (1...70).map { "Block \($0) " + paragraph }.joined(separator: "\n")
        let decisions = (1...90).map { "결정 \($0): " + String(repeating: "근거 문장. ", count: 12) }
        let items = (1...90).map { MeetingNotes.ActionItem(text: "할 일 \($0): " + String(repeating: "내용 문장. ", count: 12)) }
        let before = MeetingNoteSnapshot(summaryMarkdown: summary, decisionsJSON: encode(decisions), actionItemsJSON: encode(items))
        #expect(before.taggedLines(.summary).count > 6_000)
        #expect(before.taggedLines(.decisions).count > 6_000)
        #expect(before.taggedLines(.actionItems).count > 6_000)
        let summaryLines = before.lines(.summary)
        let edits: [MeetingNoteEdit.Edit] = [
            .init(section: .summary, op: .replace, pos: Hashline.tag(30, summaryLines[29]), lines: ["Changed summary line."]),
            .init(section: .decisions, op: .replace, pos: Hashline.tag(20, before.lines(.decisions)[19]), lines: ["Changed decision."]),
            .init(section: .actionItems, op: .replace, pos: Hashline.tag(10, before.lines(.actionItems)[9]), lines: ["Changed item."]),
        ]
        let store = FakeStore(before)
        let outcome = MeetingNoteEditTool.run(inputJSON: json(edits.map { edit in
            ["section": edit.section.rawValue, "op": "replace", "pos": edit.pos!, "lines": edit.lines]
        }), store: store)
        #expect(outcome.ok)
        #expect(outcome.result.count <= MeetingNoteEditTool.maxResult)
        for line in outcome.result.split(separator: "\n") where line.contains("|") {
            let body = line.split(separator: "|", maxSplits: 1)[1]
            #expect(body.count <= MeetingNoteEditTool.windowLineTextLimit, "\(body.count)")
        }
        #expect(outcome.result.contains("[summary]"))
        #expect(outcome.result.contains("[decisions]"))
        #expect(outcome.result.contains("[action_items]"))
        #expect(outcome.result.contains("may differ from what you read"))
        #expect(outcome.result.contains("Tell the user in one short line what changed"))
    }

    /// A window that alone exceeds the budget is dropped, with a sentence that
    /// points at the >>> message for the missing tags.
    @Test func windowsThatDoNotFitAreDroppedWithAHint() throws {
        let paragraph = String(repeating: "문단입니다. ", count: 50) // 300 chars
        let summary = (1...200).map { "Line \($0) " + paragraph }.joined(separator: "\n")
        let before = MeetingNoteSnapshot(summaryMarkdown: summary, decisionsJSON: nil, actionItemsJSON: nil)
        let lines = before.lines(.summary)
        let changed = (1...10).map { $0 * 20 } // 20, 40, … 200: ten far-apart changes
        let edits = changed.map { index in
            MeetingNoteEdit.Edit(section: .summary, op: .replace, pos: Hashline.tag(index, lines[index - 1]), lines: ["Changed \(index)."])
        }
        #expect(edits.count == MeetingNoteEdit.maxEdits)
        let store = FakeStore(before)
        let outcome = MeetingNoteEditTool.run(inputJSON: json(edits.map { edit in
            ["section": "summary", "op": "replace", "pos": edit.pos!, "lines": edit.lines]
        }), store: store)
        #expect(outcome.ok)
        #expect(outcome.result.count <= MeetingNoteEditTool.maxResult)
        #expect(outcome.result.contains("More lines changed than are listed"))
        #expect(outcome.result.contains(">>>"))
        #expect(outcome.result.contains("Tell the user in one short line what changed"))
    }

    @Test func aDeleteOnlyCallShowsTheLinesAroundTheDeletion() throws {
        let paragraph = String(repeating: "문단입니다. ", count: 50)
        let summary = (1...300).map { "Line \($0) " + paragraph }.joined(separator: "\n")
        let before = MeetingNoteSnapshot(summaryMarkdown: summary, decisionsJSON: nil, actionItemsJSON: nil)
        let lines = before.lines(.summary)
        let store = FakeStore(before)
        let outcome = MeetingNoteEditTool.run(inputJSON: json([[
            "section": "summary", "op": "replace", "pos": Hashline.tag(150, lines[149]), "lines": NSNull()]]), store: store)
        #expect(outcome.ok)
        let after = try #require(store.note)
        let afterLines = after.lines(.summary)
        // The neighbours of the deleted line, with their fresh tags.
        #expect(outcome.result.contains(Hashline.tag(150, afterLines[149])))
        #expect(outcome.result.contains(Hashline.tag(149, afterLines[148])))
        #expect(outcome.result.contains("may differ from what you read"))
    }

    @Test func aLongParagraphLineIsCutInAWindow() throws {
        let long = String(repeating: "문장. ", count: 120) // 480 chars
        var summary = (1...100).map { "Paragraph \($0) " + String(repeating: "내용. ", count: 80) }.joined(separator: "\n")
        summary += "\n" + long
        let before = MeetingNoteSnapshot(summaryMarkdown: summary, decisionsJSON: nil, actionItemsJSON: nil)
        let lines = before.lines(.summary)
        let store = FakeStore(before)
        let outcome = MeetingNoteEditTool.run(inputJSON: json([[
            "section": "summary", "op": "replace", "pos": Hashline.tag(100, lines[99]),
            "lines": [lines[99].replacingOccurrences(of: "Paragraph 100", with: "Paragraph changed")]]]), store: store)
        #expect(outcome.ok)
        let marked = outcome.result.split(separator: "\n").first { $0.contains("|") && $0.contains("Paragraph changed") }
        let body = marked!.split(separator: "|", maxSplits: 1)[1]
        #expect(body.hasSuffix("…") && body.count <= MeetingNoteEditTool.windowLineTextLimit)
    }

    @Test func shortSectionsAreStillListedInFull() throws {
        let before = note()
        let store = MeetingNoteEditTests.FakeStore(before)
        let outcome = MeetingNoteEditTool.run(inputJSON: rename(before), store: store)
        #expect(outcome.ok)
        let after = try #require(store.note)
        #expect(outcome.result.contains("[summary]\n" + after.taggedLines(.summary)))
    }

    // MARK: - Tool entry    // MARK: - Tool entry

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

    private func rename(_ snapshot: MeetingNoteSnapshot) -> String {
        json([["section": "summary", "op": "replace", "pos": tag(snapshot, .summary, 2),
               "lines": ["Taeyang will send the recap."]],
              ["section": "decisions", "op": "replace", "pos": tag(snapshot, .decisions, 1),
               "lines": "Taeyang owns the launch date."]])
    }

    @Test func toolAppliesReturnsFreshTagsAndUndoRestoresExactly() throws {
        let original = note()
        let store = FakeStore(original)
        let outcome = MeetingNoteEditTool.run(inputJSON: rename(original), store: store)
        #expect(outcome.ok)
        #expect(store.saves == 1)
        let after = try #require(store.note)
        #expect(after.lines(.summary)[1] == "Taeyang will send the recap.")
        #expect(outcome.result.hasPrefix("Changed the note: summary 1 line, decisions 1 line."))
        #expect(outcome.result.contains("[summary]\n" + after.taggedLines(.summary)))
        #expect(outcome.result.contains("[decisions]\n" + after.taggedLines(.decisions)))
        #expect(!outcome.result.contains("[action_items]"))
        #expect(outcome.summary == L("노트 2줄을 고쳤어요", "Changed 2 lines in the note"))
        var receipt = try #require(outcome.receipt)
        #expect(receipt.canUndo(current: store.note))
        #expect(MeetingNoteEditTool.undo(&receipt, store: store))
        #expect(store.note == original)
        guard case .undone(let changes) = receipt.state else { Issue.record("\(receipt.state)"); return }
        #expect(changes.lines.count == 2)
        #expect(!receipt.canUndo(current: store.note))
    }

    /// The fresh tags of one call are what a second call in the same reply uses.
    @Test func aSecondCallUsesTheFreshTags() throws {
        let store = FakeStore(note())
        #expect(MeetingNoteEditTool.run(inputJSON: json([["section": "summary", "op": "prepend",
                                                          "lines": ["Fictional kickoff."]]]), store: store).ok)
        let stale = MeetingNoteEditTool.run(inputJSON: rename(note()), store: store)
        #expect(!stale.ok)
        #expect(stale.result.contains("a tag did not match"))
        #expect(stale.result.contains(">>> "))
        guard case .refused(.tagMismatch) = try #require(stale.receipt).state else { Issue.record("not a mismatch"); return }
        #expect(MeetingNoteEditTool.run(inputJSON: rename(try #require(store.note)), store: store).ok)
        #expect(store.saves == 2)
    }

    @Test func refusalsNeverSave() throws {
        let store = FakeStore(note())
        let notAllowed = MeetingNoteEditTool.run(
            inputJSON: json([["section": "decisions", "op": "append", "lines": ["x"]]]), store: store)
        #expect(!notAllowed.ok && notAllowed.result.contains("not allowed in section \"decisions\""))
        #expect(try #require(notAllowed.receipt).state == .refused(.notAllowed(section: .decisions, edit: 1)))
        let same = MeetingNoteEditTool.run(
            inputJSON: json([["section": "decisions", "op": "replace", "pos": tag(note(), .decisions, 2),
                              "lines": ["Ship in May."]]]), store: store)
        #expect(!same.ok && same.result.contains("already the same"))
        let noNote = MeetingNoteEditTool.run(inputJSON: rename(note()), store: FakeStore(nil))
        #expect(!noNote.ok && noNote.receipt == nil)
        store.failNextSave = true
        let failedSave = MeetingNoteEditTool.run(inputJSON: rename(note()), store: store)
        #expect(!failedSave.ok && failedSave.receipt == nil)
        #expect(store.saves == 0)
        #expect(store.note == note())
    }

    @Test func oneMalformedEditRejectsTheWholeCall() {
        let store = FakeStore(note())
        let good = #"{"section":"summary","op":"replace","pos":"\#(tag(note(), .summary, 2))","lines":["x"]}"#
        let cases: [(String, String)] = [
            (#"{"edits":[\#(good),{"section":"summary","op":"replace","pos":"1#ZZ"}]}"#, "edit 2 has no lines"),
            (#"{"edits":[\#(good),{"section":"notes","op":"replace","pos":"1#ZZ","lines":["x"]}]}"#, "edit 2 has no section"),
            (#"{"edits":[\#(good),{"section":"summary","op":"insert","lines":["x"]}]}"#, "edit 2 has no op"),
            (#"{"edits":[\#(good),{"section":"summary","op":"replace","pos":3,"lines":["x"]}]}"#, "pos that is not a string"),
            (#"{"edits":[\#(good),{"section":"summary","op":"replace","pos":"1#ZZ","lines":[1]}]}"#, "not all strings"),
            (#"{"edits":[\#(good),{"section":"summary","op":"replace","pos":"1#ZZ","lines":{"a":1}}]}"#, "not a list"),
            (#"{"edits":[\#(good),"x"]}"#, "edit 2 is not an object"),
            (#"{"edits":[]}"#, "edits is empty"),
            (#"{"replacements":[{"find":"Yunseong","replace":"Taeyang"}]}"#, "edits is missing"),
        ]
        for (input, problem) in cases {
            let outcome = MeetingNoteEditTool.run(inputJSON: input, store: store)
            #expect(!outcome.ok, "\(input)")
            #expect(outcome.receipt == nil)
            #expect(outcome.result.hasPrefix("Nothing changed: "))
            #expect(outcome.result.contains(problem), "\(outcome.result)")
        }
        #expect(store.saves == 0)
        #expect(store.note == note())
    }

    @Test func linesAcceptAStringAndNull() throws {
        let store = FakeStore(note())
        let outcome = MeetingNoteEditTool.run(inputJSON: json([
            ["section": "summary", "op": "replace", "pos": tag(note(), .summary, 5), "lines": NSNull()],
            ["section": "summary", "op": "append", "pos": tag(note(), .summary, 1), "lines": "First\nSecond"],
        ]), store: store)
        #expect(outcome.ok)
        #expect(store.note?.summaryMarkdown
                == "## Recap\nFirst\nSecond\nYunseong will send the recap.\n- Rowan thanked Yunseong.\n")
    }

    @Test func atMostThreeAppliedCallsPerReply() throws {
        let store = FakeStore(MeetingNoteSnapshot(summaryMarkdown: "One\nTwo\nThree\nFour", decisionsJSON: nil, actionItemsJSON: nil))
        var turn: [MeetingNoteEditReceipt] = []
        func call(_ line: Int, _ text: String, _ new: String) -> MeetingNoteEditTool.Outcome {
            let outcome = MeetingNoteEditTool.run(
                inputJSON: json([["section": "summary", "op": "replace", "pos": Hashline.tag(line, text), "lines": [new]]]),
                store: store, earlierThisTurn: turn)
            if let receipt = outcome.receipt { turn.append(receipt) }
            return outcome
        }
        #expect(call(1, "One", "1").ok)
        // A refused call does not use up the reply's budget.
        #expect(!call(9, "Nine", "9").ok)
        #expect(call(2, "Two", "2").ok)
        #expect(call(3, "Three", "3").ok)
        let fourth = call(4, "Four", "4")
        #expect(!fourth.ok)
        #expect(fourth.result.contains("Stop changing the note now"))
        #expect(fourth.result.contains("ask them before changing more"))
        #expect(try #require(fourth.receipt).state == .refused(.turnLimit(applied: 3)))
        #expect(store.note?.summaryMarkdown == "1\n2\n3\nFour")
        #expect(store.saves == 3)
        // The next reply starts with a fresh budget.
        #expect(MeetingNoteEditTool.run(inputJSON: json([["section": "summary", "op": "replace",
                                                          "pos": Hashline.tag(4, "Four"), "lines": ["4"]]]), store: store).ok)
    }

    @Test func undoRefusesOnceTheNoteChangedAgainAndComesBack() throws {
        let original = MeetingNoteSnapshot(summaryMarkdown: "Yunseong met Rowan.\nBudget later.", decisionsJSON: nil, actionItemsJSON: nil)
        let store = FakeStore(original)
        var first = try #require(MeetingNoteEditTool.run(inputJSON: json([[
            "section": "summary", "op": "replace", "pos": Hashline.tag(1, "Yunseong met Rowan."), "lines": ["Taeyang met Rowan."]]]),
            store: store).receipt)
        var second = try #require(MeetingNoteEditTool.run(inputJSON: json([[
            "section": "summary", "op": "replace", "pos": Hashline.tag(2, "Budget later."), "lines": ["Budget now."]]]),
            store: store).receipt)
        #expect(!first.canUndo(current: store.note))
        #expect(!MeetingNoteEditTool.undo(&first, store: store))
        #expect(MeetingNoteEditTool.undo(&second, store: store))
        #expect(first.canUndo(current: store.note))
        #expect(MeetingNoteEditTool.undo(&first, store: store))
        #expect(store.note == original)
    }

    @Test func toolDescriptionFollowsTheReferenceAndStatesTheBounds() {
        let text = MeetingNoteEditTool.spec.description
        for part in ["SECTIONS:", "WORKFLOW:", "<must>", "OPERATION CHOICE:", "CONTENT FORMAT:", "RULES:", "EXAMPLES",
                     "RECOVERY:", "summary:", "decisions:", "action_items:",
                     #"op: "replace", pos: "2#YB", lines:"#, #"end: "3#PJ""#, "lines: null",
                     #"op: "append", pos: "5#JQ""#, #"op: "prepend", pos: "5#JQ""#,
                     #"op: "append", lines:"#, #"op: "prepend", lines:"#,
                     "Tag mismatch (>>>)", "at most 10 edits per call", "at most 4000 characters", "cover at most 40 lines together",
                     "At most 3 changes per reply", "stop and ask the user", "Never show them to the user",
                     "replace ONE line with exactly ONE non-empty line", "never a blank line"] {
            #expect(text.contains(part), "\(part)")
        }
        // The example tags are the real tags of the example lines.
        let example = ["## 논의", "- Yunseong sends the recap on Friday.", "- The budget is set later.", "", "- Launch in May."]
        #expect(text.contains(Hashline.format(example).split(separator: "\n").map { "  \($0)" }.joined(separator: "\n")))
        #expect(text.contains(Hashline.tag(1, "Yunseong owns the launch date.")))
        #expect(text.contains(Hashline.tag(2, "Send the deck to Yunseong")))
        #expect(!text.contains("find"))
        #expect(MeetingNoteEditTool.spec.schemaJSON.contains(#""required":["section","op","lines"]"#))
    }

    @Test func instructionMatchesWhetherTheToolIsOffered() {
        #expect(MeetingNoteEditTool.instruction(toolOffered: true).contains(MeetingNoteEditTool.name))
        let fallback = MeetingNoteEditTool.instruction(toolOffered: false)
        #expect(!fallback.contains(MeetingNoteEditTool.name))
        #expect(fallback.contains("cannot change the meeting note"))
        #expect(fallback.contains("Never say"))
    }

    @Test func fallbackAfterAnEditInThisTurnListsTheChangedLines() throws {
        let store = FakeStore(note())
        let applied = try #require(MeetingNoteEditTool.run(inputJSON: json([
            ["section": "summary", "op": "replace", "pos": tag(note(), .summary, 2), "lines": ["Taeyang will send the recap."]],
            ["section": "summary", "op": "append", "lines": ["- Follow-up on Friday."]],
        ]), store: store).receipt)
        let refused = try #require(MeetingNoteEditTool.run(
            inputJSON: json([["section": "decisions", "op": "append", "lines": ["Minji decides"]]]), store: store).receipt)
        let text = MeetingNoteEditTool.instruction(toolOffered: false, madeThisTurn: [refused, applied])
        #expect(text.contains("WAS changed"))
        #expect(text.contains(#"- summary: "Yunseong will send the recap." -> "Taeyang will send the recap.""#))
        #expect(text.contains(#"- summary: added "- Follow-up on Friday.""#))
        #expect(!text.contains("Minji"))
        #expect(!text.contains("Never say"))
        #expect(!text.contains(MeetingNoteEditTool.name))
        #expect(MeetingNoteEditTool.instruction(toolOffered: false, madeThisTurn: [refused])
                == MeetingNoteEditTool.instruction(toolOffered: false))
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
            inputJSON: #"{"edits":[{"section":"summary","op":"replace","pos":"\#(Hashline.tag(1, "Yunseong will send the recap."))","lines":["Taeyang will send the recap."]}]}"#,
            store: store)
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
