import Foundation
import Testing
@testable import Intelligence

/// Ports of the reference hashline tests (plugsuits `cea/src/tools/utils/hashline`
/// `hash-computation.test.ts`, `validation.test.ts`, `edit-operations.test.ts`).
/// Expected ids and texts were produced by running the reference with bun.
@Suite struct HashlineTests {
    private func tag(_ lines: [String], _ number: Int) -> String { Hashline.tag(number, lines[number - 1]) }
    private func apply(_ lines: [String], _ edits: [Hashline.Edit]) throws(Hashline.Failure) -> [String] {
        try Hashline.apply(edits, to: lines).lines
    }

    // MARK: - hash-computation.test.ts

    @Test func computesTwoLetterIds() {
        #expect(Hashline.lineHash(1, "hello").count == 2)
        #expect(Hashline.lineHash(1, "hello").allSatisfy { "ZPMQVRWSNKTXJBYH".contains($0) })
    }

    @Test func usesTheLineNumberForSymbolOnlyLines() {
        #expect(Hashline.lineHash(1, "***") != Hashline.lineHash(2, "***"))
    }

    @Test func ignoresTheLineNumberForLinesWithLettersOrDigits() {
        #expect(Hashline.lineHash(1, "hello") == Hashline.lineHash(2, "hello"))
    }

    /// The same tag as the TypeScript engine for the same line.
    @Test func matchesTheReferenceIds() {
        let expected: [(Int, String, String)] = [
            (1, "hello", "WB"), (2, "hello", "WB"), (1, "***", "PM"), (2, "***", "VR"),
            (1, "", "YK"), (2, "", "QJ"), (3, "", "NS"), (4, "", "PB"),
            (1, "a", "HT"), (2, "b", "HB"), (3, "c", "KQ"),
            (5, "  indented code();", "TR"), (5, "indented code();", "TR"),
            (7, "윤성님이 요약을 보내요.", "PV"), (3, "- [ ] task one", "PZ"), (1, "# Heading", "VM"),
            (9, "| a | b |", "WQ"), (4, "café", "MS"), (6, "\t  ", "VZ"), (8, "---", "RV"),
            (2, "a\r", "HT"), (10, "Yunseong will send the recap.", "ST"), (11, "태양 님이 다음 회의를 잡아요", "WB"),
            (3, "\u{00A0}x\u{3000}y", "WT"), (3, "xy", "WT"), (1, "①", "BZ"), (2, "…", "SM"), (2, "· ·", "MQ"),
            (20, "**결정**", "ZM"), (12, "alpha 15", "VK"), (12, "foxtrot 3", "VK"),
        ]
        for (number, text, id) in expected {
            #expect(Hashline.lineHash(number, text) == id, "\(number) \(text)")
        }
        #expect(Hashline.tag(12, "alpha 15") == "12#VK")
    }

    /// Ported from "streams hashline numbering from lines": numbering from 1.
    @Test func formatsTaggedLines() {
        #expect(Hashline.format(["a", "b", "c"]) == "1#HT|a\n2#HB|b\n3#KQ|c")
        #expect(Hashline.format([]) == "")
        #expect(Hashline.lines(of: "a\nb\n") == ["a", "b", ""])
        #expect(Hashline.lines(of: "") == [])
    }

    // MARK: - validation.test.ts

    @Test func parsesTagsWithNoise() throws {
        let cases: [(String, Int, String)] = [
            (">>> 12#ZP", 12, "ZP"), ("42#VK", 42, "VK"), (">>> 42#VK", 42, "VK"), ("42 # VK", 42, "VK"),
            ("12#ZP|some content", 12, "ZP"), ("1#HK|alpha\n2#KM|bravo", 1, "HK"),
            ("+ 3#MQ", 3, "MQ"), ("- 3 #MQ|x", 3, "MQ"), ("line 3#MQ", 3, "MQ"),
        ]
        for (text, line, hash) in cases {
            #expect(try Hashline.parseRef(text) == .init(line: line, hash: hash), "\(text)")
        }
    }

    @Test func refusesInvalidTagsWithTheReferenceMessages() {
        #expect(throws: Hashline.Failure.invalidReference(
            #"Invalid line reference format: "invalid". Expected format: "{line_number}#{hash_id}""#)) {
            try Hashline.parseRef("invalid")
        }
        #expect(throws: Hashline.Failure.invalidReference(
            #"Invalid line reference format: "3#AA". Expected format: "{line_number}#{hash_id}""#)) {
            try Hashline.parseRef("3#AA")
        }
        #expect(throws: Hashline.Failure.invalidReference(
            #"Invalid line reference: "abc#VK". "abc" is not a line number. Use the actual line number from the tagged lines."#)) {
            try Hashline.parseRef("abc#VK")
        }
    }

    @Test func hintsWhereAHashIsWhenTheLineNumberIsWrong() {
        let lines = ["alpha", "bravo"]
        #expect(throws: Hashline.Failure.invalidReference(
            #"Invalid line reference: "x#SM". "x" is not a line number. Use the actual line number from the tagged lines. Did you mean "2#SM"?"#)) {
            try apply(lines, [.init(op: .replace, pos: "x#SM", lines: ["B"])])
        }
    }

    @Test func stripsEchoedTagPrefixesFromLines() {
        #expect(Hashline.stripLinePrefixes(["1#ZP|foo", "2#MQ|bar", ""]) == ["foo", "bar", ""])
        #expect(Hashline.stripLinePrefixes([">>> 1#ZP|foo", "2 # MQ|bar"]) == ["foo", "bar"])
    }

    @Test func keepsMarkdownListsAndDoublePlus() {
        #expect(Hashline.stripLinePrefixes(["- item one", "- item two", ""]) == ["- item one", "- item two", ""])
        #expect(Hashline.stripLinePrefixes(["- [ ] task one", "- [x] task two", ""]) == ["- [ ] task one", "- [x] task two", ""])
        #expect(Hashline.stripLinePrefixes(["++conflict marker", "++another", ""]) == ["++conflict marker", "++another", ""])
        #expect(Hashline.stripLinePrefixes(["+added", "+more", "plain"]) == ["added", "more", "plain"])
    }

    @Test func validatesMatchingTags() throws {
        let lines = ["a", "b", "c"]
        try Hashline.validate([.init(line: 2, hash: Hashline.lineHash(2, "b"))], in: lines)
        try Hashline.validate([.init(line: 1, hash: Hashline.lineHash(1, "a")),
                               .init(line: 2, hash: Hashline.lineHash(2, "b"))], in: lines)
    }

    @Test func collectsEveryMismatchWithRemaps() {
        let lines = ["a", "b", "c"]
        let staleB = Hashline.lineHash(2, "B")
        let staleC = Hashline.lineHash(3, "C")
        do {
            try Hashline.validate([.init(line: 2, hash: staleB), .init(line: 3, hash: staleC)], in: lines)
            Issue.record("expected a mismatch")
        } catch {
            guard case .mismatch(let changed, let remaps, _) = error else { Issue.record("\(error)"); return }
            #expect(changed == [2, 3])
            #expect(remaps.count == 2)
            #expect(remaps["2#\(staleB)"] == Hashline.tag(2, "b"))
        }
    }

    // MARK: - edit-operations.test.ts

    @Test func replacesAnAnchoredLine() throws {
        let lines = ["alpha", "bravo", "charlie"]
        #expect(try apply(lines, [.init(op: .replace, pos: tag(lines, 2), lines: ["BRAVO"])]) == ["alpha", "BRAVO", "charlie"])
    }

    @Test func insertsWithAppendAndPrepend() throws {
        let lines = ["a", "b"]
        let result = try apply(lines, [.init(op: .prepend, pos: tag(lines, 2), lines: ["before-b"]),
                                       .init(op: .append, pos: tag(lines, 2), lines: ["after-b"])])
        #expect(result == ["a", "before-b", "b", "after-b"])
    }

    @Test func appendsAtTheEndAndPrependsAtTheStart() throws {
        #expect(try apply(["a", "b"], [.init(op: .append, lines: ["c"])]) == ["a", "b", "c"])
        #expect(try apply(["a", "b"], [.init(op: .prepend, lines: ["start"])]) == ["start", "a", "b"])
        #expect(try apply([], [.init(op: .append, lines: ["first"])]) == ["first"])
        #expect(try apply([""], [.init(op: .append, lines: ["first"])]) == ["first"])
    }

    @Test func keepsTheReferenceOrderForTheSameAnchor() throws {
        let lines = ["a", "b"]
        #expect(try apply(lines, [.init(op: .append, pos: tag(lines, 2), lines: ["first"]),
                                  .init(op: .append, pos: tag(lines, 2), lines: ["second"])]) == ["a", "b", "second", "first"])
        #expect(try apply(lines, [.init(op: .prepend, pos: tag(lines, 2), lines: ["first"]),
                                  .init(op: .prepend, pos: tag(lines, 2), lines: ["second"])]) == ["a", "second", "first", "b"])
    }

    @Test func dropsIdenticalEdits() throws {
        let lines = ["a", "b"]
        let report = try Hashline.apply([.init(op: .append, pos: tag(lines, 2), lines: ["dup"]),
                                         .init(op: .append, pos: tag(lines, 2), lines: ["dup"])], to: lines)
        #expect(report.lines == ["a", "b", "dup"])
        #expect(report.deduplicatedEdits == 1)
    }

    @Test func dedupeDoesNotDependOnInputOrder() throws {
        let lines = ["a", "b", "c"]
        let dup = Hashline.Edit(op: .append, pos: tag(lines, 2), lines: ["dup"])
        let unique = Hashline.Edit(op: .append, pos: tag(lines, 3), lines: ["unique"])
        let first = try Hashline.apply([dup, unique, dup], to: lines)
        let second = try Hashline.apply([dup, dup, unique], to: lines)
        #expect(first == second)
        #expect(first.deduplicatedEdits == 1)
        #expect(first.lines == ["a", "b", "dup", "c", "unique"])
    }

    @Test func refusesStaleTagsWithFreshTagsAndContext() {
        let lines = ["one", "two", "three"]
        let stale = Hashline.lineHash(2, "TWO")
        do {
            _ = try apply(lines, [.init(op: .replace, pos: "2#\(stale)", lines: ["two-updated"])])
            Issue.record("expected a mismatch")
        } catch {
            guard case .mismatch(_, let remaps, let message) = error else { Issue.record("\(error)"); return }
            #expect(remaps["2#\(stale)"] == "2#\(Hashline.lineHash(2, "two"))")
            #expect(message.contains(">>> 2#\(Hashline.lineHash(2, "two"))|two"))
        }
    }

    /// The exact reference message for two stale tags far apart.
    @Test func mismatchMessageMatchesTheReference() {
        let lines = (1...8).map { "l\($0)" }
        let edits: [Hashline.Edit] = [.init(op: .replace, pos: "2#YY", lines: ["x"]),
                                      .init(op: .replace, pos: "7#NP", lines: ["y"])]
        #expect(throws: Hashline.Failure.self) { try apply(lines, edits) }
        do {
            _ = try apply(lines, edits)
        } catch {
            #expect(error.message == """
            2 lines have changed since last read. Use updated {line_number}#{hash_id} references below (>>> marks changed lines).

                1#BX|l1
            >>> 2#VQ|l2
                3#YX|l3
                4#PY|l4
                5#VM|l5
                6#KM|l6
            >>> 7#VR|l7
                8#RT|l8
            """)
        }
    }

    @Test func emptyLinesDelete() throws {
        let lines = ["hello", "world"]
        #expect(try apply(lines, [.init(op: .replace, pos: tag(lines, 1), lines: [])]) == ["world"])
        let four = ["a", "b", "c", "d"]
        #expect(try apply(four, [.init(op: .replace, pos: tag(four, 2), end: tag(four, 3), lines: [])]) == ["a", "d"])
    }

    @Test func countsEditsThatChangeNothing() throws {
        let lines = ["hello", "world"]
        let report = try Hashline.apply([.init(op: .replace, pos: tag(lines, 1), lines: ["hello"])], to: lines)
        #expect(report.noopEdits == 1)
        #expect(report.lines == lines)
    }

    @Test func refusesOverlappingRangesInAnyOrder() {
        let lines = ["a", "b", "c", "d", "e"]
        let first = Hashline.Edit(op: .replace, pos: tag(lines, 1), end: tag(lines, 3), lines: ["x", "y", "z"])
        let second = Hashline.Edit(op: .replace, pos: tag(lines, 2), end: tag(lines, 4), lines: ["x", "y", "z"])
        for edits in [[first, second], [second, first]] {
            do {
                _ = try apply(lines, edits)
                Issue.record("expected an overlap")
            } catch {
                guard case .overlap(let message) = error else { Issue.record("\(error)"); return }
                #expect(message.contains("Overlapping"))
            }
        }
    }

    /// Not in the reference: a single-line replace inside a range, or two
    /// different replaces of one line, would otherwise let one silently win.
    @Test func refusesTwoReplacesOfTheSameLine() {
        let lines = ["a", "b", "c"]
        let refused: [[Hashline.Edit]] = [
            [.init(op: .replace, pos: tag(lines, 2), lines: ["x"]), .init(op: .replace, pos: tag(lines, 2), lines: ["y"])],
            [.init(op: .replace, pos: tag(lines, 1), end: tag(lines, 3), lines: ["x"]),
             .init(op: .replace, pos: tag(lines, 2), lines: ["y"])],
        ]
        for edits in refused {
            #expect(throws: Hashline.Failure.self) { try apply(lines, edits) }
        }
        // The very same replace twice is a duplicate, not an overlap.
        #expect(throws: Never.self) {
            try apply(lines, [.init(op: .replace, pos: tag(lines, 2), lines: ["x"]),
                              .init(op: .replace, pos: tag(lines, 2), lines: ["x"])])
        }
    }

    @Test func refusesOutOfRangeAndStartAfterEnd() {
        #expect(throws: Hashline.Failure.outOfRange(line: 5, count: 2)) {
            try apply(["alpha", "bravo"], [.init(op: .replace, pos: "5#ZZ", lines: ["B"])])
        }
        let lines = ["a", "b", "c"]
        #expect(throws: Hashline.Failure.invalidRange(start: 3, end: 1)) {
            try apply(lines, [.init(op: .replace, pos: tag(lines, 3), end: tag(lines, 1), lines: ["x"])])
        }
        #expect(throws: Hashline.Failure.emptyInsert("append (anchored) requires non-empty text for 1#HT")) {
            try apply(["a", "b"], [.init(op: .append, pos: "1#HT", lines: [])])
        }
    }

    // MARK: - Autocorrect (expected values from the reference)

    @Test func autocorrectMatchesTheReference() throws {
        func run(_ lines: [String], _ edits: ([String]) -> [Hashline.Edit]) throws -> [String] {
            try apply(lines, edits(lines))
        }
        // Echoed `N#ID|` prefixes and a diff `+`.
        #expect(try run(["alpha", "bravo", "charlie"]) {
            [.init(op: .replace, pos: tag($0, 2), end: tag($0, 3), lines: ["2#SM|BRAVO", "3#PQ|CHARLIE"])]
        } == ["alpha", "BRAVO", "CHARLIE"])
        #expect(try run(["alpha", "bravo", "charlie"]) {
            [.init(op: .replace, pos: tag($0, 2), lines: ["+BRAVO"])]
        } == ["alpha", "BRAVO", "charlie"])
        // The lines around a range repeated in its replacement.
        #expect(try run(["one", "two", "three", "four"]) {
            [.init(op: .replace, pos: tag($0, 2), end: tag($0, 3), lines: ["one", "TWO", "THREE", "four"])]
        } == ["one", "TWO", "THREE", "four"])
        // The anchor line repeated in an insert.
        #expect(try run(["one", "two"]) { [.init(op: .append, pos: tag($0, 1), lines: ["one", "inserted"])] }
                == ["one", "inserted", "two"])
        #expect(try run(["one", "two"]) { [.init(op: .prepend, pos: tag($0, 2), lines: ["inserted", "two"])] }
                == ["one", "inserted", "two"])
        // Leading indent restored.
        #expect(try run(["- item", "  - nested old", "- last"]) {
            [.init(op: .replace, pos: tag($0, 2), lines: ["- nested new"])]
        } == ["- item", "  - nested new", "- last"])
        #expect(try run(["- a", "  - b", "  - c"]) {
            [.init(op: .replace, pos: tag($0, 2), end: tag($0, 3), lines: ["- B", "- C"])]
        } == ["- a", "  - B", "  - C"])
        // A merged line split back over the range it replaces.
        let merged = try Hashline.apply([.init(op: .replace, pos: Hashline.tag(1, "Rowan met Yun."),
                                               end: Hashline.tag(2, "They agreed on May."),
                                               lines: ["Rowan met Yun. They agreed on May."])],
                                        to: ["Rowan met Yun.", "They agreed on May."])
        #expect(merged.lines == ["Rowan met Yun.", "They agreed on May."])
        #expect(merged.noopEdits == 1)
        #expect(try run(["const a = 1;", "const b = 2;"]) {
            [.init(op: .replace, pos: tag($0, 1), end: tag($0, 2), lines: ["let a = 1; let b = 2;"])]
        } == ["let a = 1;", "let b = 2;"])
        // An original line re-wrapped over two lines is put back.
        #expect(try run(["The team agreed to ship the beta in May.", "Next item"]) {
            [.init(op: .replace, pos: tag($0, 1), end: tag($0, 2),
                   lines: ["The team agreed to ship", "the beta in May.", "Next item changed"])]
        } == ["The team agreed to ship the beta in May.", "Next item changed"])
        // Korean, two edits, a blank line kept.
        #expect(try run(["## 요약", "윤성님이 요약을 보내요.", "- 다음 회의는 금요일"]) {
            [.init(op: .replace, pos: tag($0, 2), lines: ["태양님이 요약을 보내요."]),
             .init(op: .append, pos: tag($0, 3), lines: ["- 예산은 다음 주에 정해요"])]
        } == ["## 요약", "태양님이 요약을 보내요.", "- 다음 회의는 금요일", "- 예산은 다음 주에 정해요"])
        #expect(try run(["a", "", "b", ""]) { [.init(op: .replace, pos: tag($0, 2), lines: ["middle"])] }
                == ["a", "middle", "b", ""])
    }

    @Test func aBadTagAnywhereRefusesTheWholeCall() {
        let lines = ["a", "b", "c"]
        #expect(throws: Hashline.Failure.self) {
            try apply(lines, [.init(op: .replace, pos: tag(lines, 1), lines: ["A"]),
                              .init(op: .replace, pos: "3#\(Hashline.lineHash(3, "C"))", lines: ["x"])])
        }
        #expect(throws: Hashline.Failure.self) {
            try apply(lines, [.init(op: .replace, pos: tag(lines, 1), lines: ["A"]),
                              .init(op: .append, pos: "9#ZZ", lines: ["x"])])
        }
    }
}
