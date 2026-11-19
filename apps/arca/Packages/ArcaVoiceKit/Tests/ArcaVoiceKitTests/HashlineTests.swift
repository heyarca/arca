import Foundation
import Testing
@testable import Intelligence

/// Ports of the canonical hashline tests (`@oh-my-opencode/hashline-core`:
/// `hash-computation.test.ts`, `validation.test.ts`, `edit-operations.test.ts`,
/// `normalize-edits.test.ts`). Expected tags and texts were produced by
/// running the canonical code with bun.
@Suite struct HashlineTests {
    private func anchor(_ lines: [String], _ number: Int) -> String { Hashline.tag(number, lines[number - 1]) }
    private func apply(_ lines: [String], _ edits: [Hashline.Edit]) throws(Hashline.Failure) -> [String] {
        try Hashline.apply(edits, to: lines).lines
    }
    private func replace(_ lines: [String], _ pos: Int, _ new: [String]) throws(Hashline.Failure) -> [String] {
        try apply(lines, [.init(op: .replace, pos: anchor(lines, pos), lines: new)])
    }
    private func replace(_ lines: [String], _ pos: Int, _ end: Int, _ new: [String]) throws(Hashline.Failure) -> [String] {
        try apply(lines, [.init(op: .replace, pos: anchor(lines, pos), end: anchor(lines, end), lines: new)])
    }

    // MARK: - Hash (hash-computation.test.ts)

    @Test func xxh32MatchesTheOfficialVector() {
        #expect(Hashline.xxh32(Array("abc".utf8), seed: 0) == 0x32D1_53FF)
        #expect(Hashline.xxh32([], seed: 0) == 0x02CC_5D05)
    }

    /// Every tag the canonical engine gives these lines.
    @Test func matchesTheCanonicalGoldens() {
        let expected: [(Int, String, String)] = [
            (1, "function hello() {", "RM"),
            (2, "  console.log(\"hi\");", "YH"),
            (3, "}", "RZ"),
            (4, "", "RW"),
            (5, "   ", "BT"),
            (6, "---", "SM"),
            (1, "윤성이 형과 만든 특허 유사도 분석 앱", "KP"),
            (2, "- 화자 1은 버전 1이 특허 유사도 분석까지만 제공한다고 말했다.", "VZ"),
            (3, "## 논의", "KJ"),
            (7, "**v2 핵심 기능: AI 보고서 생성과 KIPRIS Chrome 플러그인**", "NV"),
            (8, "  - 들여쓴 항목", "BV"),
            (9, "trailing spaces   ", "JS"),
            (10, "tab\tinside", "XW"),
            (11, "CRLF line\r", "NW"),
            (12, "이모지 🎉 포함", "YB"),
            (13, "1. 숫자 목록", "BW"),
            (14, "|", "QY"),
            (15, "* * *", "RP"),
            (16, "Ｆｕｌｌｗｉｄｔｈ", "WN"),
            (17, "e\u{0301} decomposed", "TQ"),
            (18, "\u{00E9} composed", "HP"),
            (19, "가 \u{00A0}나", "BZ"),
            (20, String(repeating: "a", count: 100), "NX"),
        ]
        for (number, text, id) in expected {
            #expect(Hashline.lineHash(number, text) == id, "\(number) \(text)")
            #expect(Hashline.formatLine(number, text) == "\(number)#\(id)|\(text)")
        }
    }

    @Test func returnsADeterministicTwoLetterId() {
        let hash = Hashline.lineHash(1, "function hello() {")
        #expect(hash == Hashline.lineHash(1, "function hello() {"))
        #expect(hash.count == 2 && hash.allSatisfy { "ZPMQVRWSNKTXJBYH".contains($0) })
    }

    @Test func significantLinesHashTheSameOnAnyLine() {
        #expect(Hashline.lineHash(1, "function hello() {") == Hashline.lineHash(2, "function hello() {"))
    }

    @Test func punctuationOnlyLinesMixInTheLineNumber() {
        #expect(Hashline.lineHash(1, "{}") != Hashline.lineHash(2, "{}"))
    }

    @Test func leadingIndentChangesTheHash() {
        #expect(Hashline.lineHash(1, "function hello() {") != Hashline.lineHash(1, "  function hello() {"))
    }

    @Test func trailingWhiteSpaceAndCarriageReturnDoNotChangeTheHash() {
        #expect(Hashline.lineHash(1, "function hello() {") == Hashline.lineHash(1, "function hello() {  "))
        #expect(Hashline.lineHash(1, "function hello() {") == Hashline.lineHash(1, "function hello() {\r"))
    }

    @Test func formatsTaggedLines() {
        #expect(Hashline.formatLine(42, "const x = 42") == "42#\(Hashline.lineHash(42, "const x = 42"))|const x = 42")
        let formatted = Hashline.format(["a", "b", "c"]).split(separator: "\n").map(String.init)
        #expect(formatted.count == 3)
        #expect(formatted[0] == "1#\(Hashline.lineHash(1, "a"))|a" && formatted[2] == "3#\(Hashline.lineHash(3, "c"))|c")
        #expect(Hashline.format([]) == "")
        #expect(Hashline.lines(of: "x\ny\n") == ["x", "y", ""])
        #expect(Hashline.lines(of: "") == [])
    }

    // MARK: - Tags (validation.test.ts)

    @Test func parsesTags() throws {
        let cases: [(String, Int, String)] = [
            ("42#VK", 42, "VK"), ("LINE42#VK", 42, "VK"), (">>> 42#VK|const value = 1", 42, "VK"),
            (">>> 42#VK", 42, "VK"), ("42 # VK", 42, "VK"), ("+ 3#MQ", 3, "MQ"), ("1#HK|alpha\n2#KM|bravo", 1, "HK"),
        ]
        for (text, line, hash) in cases {
            #expect(try Hashline.parseRef(text) == .init(line: line, hash: hash), "\(text)")
        }
    }

    @Test func refusesBadTagsWithTheCanonicalMessages() {
        #expect(throws: Hashline.Failure.invalidReference(
            #"Invalid line reference format: "42:VK". Expected format: "{line_number}#{hash_id}""#)) {
            try Hashline.parseRef("42:VK")
        }
        for text in ["LINE#HK", "POS#VK", "line-ref#VK", "line.ref#VK"] {
            do {
                _ = try Hashline.parseRef(text)
                Issue.record("expected a refusal for \(text)")
            } catch {
                #expect(error.message.contains("is not a line number"), "\(text)")
            }
        }
        #expect(throws: Hashline.Failure.invalidReference(
            #"Invalid line reference: "line-ref#VK". "line-ref" is not a line number. Use the actual line number from the tagged lines."#)) {
            try Hashline.parseRef("line-ref#VK")
        }
    }

    @Test func acceptsAMatchingTag() throws {
        let lines = ["function hello() {", "  return 42", "}"]
        try Hashline.validate([try Hashline.parseRef(anchor(lines, 1))], in: lines)
    }

    @Test func refusesAStaleTagWithTheFreshOne() {
        do {
            try Hashline.validate([.init(line: 1, hash: "ZZ")], in: ["function hello() {"])
            Issue.record("expected a mismatch")
        } catch {
            guard case .mismatch(let changed, let remaps, let message) = error else { Issue.record("\(error)"); return }
            #expect(changed == [1])
            #expect(remaps["1#ZZ"] == Hashline.tag(1, "function hello() {"))
            #expect(message.contains(">>> \(Hashline.tag(1, "function hello() {"))|"))
        }
        do {
            try Hashline.validate([.init(line: 2, hash: "ZZ")], in: ["one", "two", "three", "four"])
        } catch {
            #expect(error.message.contains(">>> \(Hashline.tag(2, "two"))|two"))
        }
    }

    /// The canonical message for two stale tags far apart.
    @Test func mismatchMessageMatchesTheCanonicalText() {
        let lines = (1...8).map { "l\($0)" }
        do {
            _ = try apply(lines, [.init(op: .replace, pos: "2#BP", lines: ["x"]), .init(op: .replace, pos: "7#TR", lines: ["y"])])
            Issue.record("expected a mismatch")
        } catch {
            #expect(error.message == """
            2 lines have changed since last read. Use updated {line_number}#{hash_id} references below (>>> marks changed lines).

                1#YM|l1
            >>> 2#RX|l2
                3#KW|l3
                4#YK|l4
                5#XN|l5
                6#BB|l6
            >>> 7#XP|l7
                8#PP|l8
            """)
        }
    }

    @Test func suggestsTheLineWhereTheHashIs() {
        let lines = ["function hello() {", "  return 42", "}"]
        let hash = Hashline.lineHash(1, lines[0])
        do {
            _ = try apply(lines, [.init(op: .replace, pos: "LINE#\(hash)", lines: ["x"])])
            Issue.record("expected a refusal")
        } catch {
            #expect(error.message.hasSuffix("Did you mean \"1#\(hash)\"?"))
        }
        // Also when it is not the only edit (parsed before sorting).
        do {
            _ = try apply(lines, [.init(op: .replace, pos: anchor(lines, 3), lines: ["}"]),
                                  .init(op: .replace, pos: "x#\(hash)", lines: ["x"])])
            Issue.record("expected a refusal")
        } catch {
            #expect(error.message.hasSuffix("Did you mean \"1#\(hash)\"?"))
        }
    }

    // MARK: - Edits (edit-operations.test.ts)

    @Test func replacesOneLineAndARange() throws {
        let lines = ["line 1", "line 2", "line 3", "line 4"]
        #expect(try replace(lines, 2, ["new line 2"]) == ["line 1", "new line 2", "line 3", "line 4"])
        #expect(try replace(lines, 2, 3, ["replaced"]) == ["line 1", "replaced", "line 4"])
    }

    @Test func insertsAfterAndBefore() throws {
        let lines = ["line 1", "line 2", "line 3"]
        #expect(try apply(lines, [.init(op: .append, pos: anchor(lines, 2), lines: ["inserted"])])
                == ["line 1", "line 2", "inserted", "line 3"])
        #expect(try apply(lines, [.init(op: .prepend, pos: anchor(lines, 2), lines: ["before 2"])])
                == ["line 1", "before 2", "line 2", "line 3"])
    }

    @Test func refusesEmptyInserts() {
        let lines = ["line 1", "line 2"]
        for op in [Hashline.Op.append, .prepend] {
            do {
                _ = try apply(lines, [.init(op: op, pos: anchor(lines, 1), lines: [])])
                Issue.record("expected a refusal")
            } catch {
                #expect(error.message.contains("non-empty"))
            }
        }
        // An append that only repeats its anchor line is empty too.
        #expect(throws: Hashline.Failure.self) {
            try apply(lines, [.init(op: .append, pos: anchor(lines, 1), lines: ["line 1"])])
        }
    }

    @Test func appliesMixedEditsBottomUp() throws {
        let lines = ["line 1", "line 2", "line 3"]
        #expect(try apply(lines, [.init(op: .append, pos: anchor(lines, 1), lines: ["inserted"]),
                                  .init(op: .replace, pos: anchor(lines, 3), lines: ["modified"])])
                == ["line 1", "inserted", "line 2", "modified"])
        #expect(try apply(lines, [.init(op: .prepend, pos: anchor(lines, 2), lines: ["before line 2"]),
                                  .init(op: .replace, pos: anchor(lines, 2), lines: ["modified line 2"])])
                == ["line 1", "before line 2", "modified line 2", "line 3"])
    }

    @Test func keepsTheCanonicalOrderForTheSameAnchor() throws {
        let lines = ["a", "b"]
        #expect(try apply(lines, [.init(op: .append, pos: anchor(lines, 2), lines: ["first"]),
                                  .init(op: .append, pos: anchor(lines, 2), lines: ["second"])]) == ["a", "b", "second", "first"])
        #expect(try apply(lines, [.init(op: .prepend, pos: anchor(lines, 2), lines: ["first"]),
                                  .init(op: .prepend, pos: anchor(lines, 2), lines: ["second"])]) == ["a", "second", "first", "b"])
        #expect(try apply(lines, [.init(op: .append, lines: ["end"]), .init(op: .append, pos: anchor(lines, 1), lines: ["after a"])])
                == ["a", "after a", "b", "end"])
    }

    @Test func dropsIdenticalEditsIncludingSpacedTags() throws {
        let lines = ["line 1", "line 2"]
        #expect(try apply(lines, [.init(op: .append, pos: anchor(lines, 1), lines: ["inserted"]),
                                  .init(op: .append, pos: anchor(lines, 1), lines: ["inserted"])]) == ["line 1", "inserted", "line 2"])
        let hash = Hashline.lineHash(1, "line 1")
        let report = try Hashline.apply([.init(op: .append, pos: "1#\(hash)", lines: ["inserted"]),
                                         .init(op: .append, pos: " 1 # \(hash) ", lines: ["inserted"])], to: lines)
        #expect(report.deduplicatedEdits == 1)
        #expect(report.lines == ["line 1", "inserted", "line 2"])
    }

    @Test func keepsALiteralBackslashN() throws {
        let lines = ["line 1", "line 2", "line 3"]
        #expect(try replace(lines, 2, ["join(\\n)"]) == ["line 1", "join(\\n)", "line 3"])
    }

    /// The canonical engine also drops a leading diff "+". In a note that is
    /// text, so it stays here.
    @Test func stripsCopiedTagPrefixesAndKeepsALeadingPlus() throws {
        let lines = ["line 1", "line 2", "line 3"]
        #expect(try replace(lines, 2, ["1#VK|first", "2#NP|second"]) == ["line 1", "first", "second", "line 3"])
        #expect(try replace(lines, 2, ["+15% growth"]) == ["line 1", "+15% growth", "line 3"])
        #expect(try apply(lines, [.init(op: .append, pos: anchor(lines, 3), lines: ["+ plus item", "+82 10 0000 0000"])])
                == ["line 1", "line 2", "line 3", "+ plus item", "+82 10 0000 0000"])
        #expect(Hashline.stripLinePrefixes(["- item one", "- item two", ""]) == ["- item one", "- item two", ""])
        #expect(Hashline.stripLinePrefixes(["++conflict", "++another"]) == ["++conflict", "++another"])
        // Fewer than half of the non-empty lines carry a prefix: kept.
        #expect(Hashline.stripLinePrefixes(["1#VK|a", "b", "c"]) == ["1#VK|a", "b", "c"])
    }

    @Test func dropsAnEchoedAnchorLine() throws {
        let lines = ["line 1", "line 2"]
        #expect(try apply(lines, [.init(op: .append, pos: anchor(lines, 1), lines: ["line 1", "inserted"])])
                == ["line 1", "inserted", "line 2"])
        #expect(try apply(lines, [.init(op: .prepend, pos: anchor(lines, 2), lines: ["inserted", "line 2"])])
                == ["line 1", "inserted", "line 2"])
    }

    @Test func restoresAndRemovesIndentAsTheCanonicalEngine() throws {
        #expect(try replace(["if (x) {", "  return 1", "}"], 2, ["return 2"]) == ["if (x) {", "  return 2", "}"])
        #expect(try replace(["# Title", "\t1절", "content"], 2, ["1절"]) == ["# Title", "1절", "content"])
        #expect(try replace(["function foo() {", "    indented", "}"], 2, ["indented"]) == ["function foo() {", "indented", "}"])
        #expect(try replace(["if (x) {", "  return 1", "  return 2", "}"], 2, 3, ["return 3", "return 4"])
                == ["if (x) {", "  return 3", "  return 4", "}"])
        #expect(try replace(["- item", "  - nested old", "- last"], 2, ["- nested new"]) == ["- item", "  - nested new", "- last"])
    }

    @Test func stripsExactBoundaryEchoOnly() throws {
        #expect(try replace(["before", "old 1", "old 2", "after"], 2, 3, ["before", "new 1", "new 2", "after"])
                == ["before", "new 1", "new 2", "after"])
        let lines = ["    before_context", "old_line_1", "old_line_2", "old_line_3", "    after_context"]
        #expect(try replace(lines, 2, 4, ["    before_context", "new_line_1", "new_line_2", "      after_context"])
                == ["    before_context", "new_line_1", "new_line_2", "      after_context", "    after_context"])
        // A neighbour that differs in white space is not an echo.
        #expect(try replace(["one", "two", "three", "four"], 2, 3, [" one", "TWO", "THREE", "four"])
                == ["one", " one", "TWO", "THREE", "four"])
    }

    @Test func keepsBlankLinesInARangeReplace() throws {
        let lines = ["", "동해물과 백두산이 마르고 닳도록", "하느님이 보우하사 우리나라 만세", "", "무궁화 삼천리 화려강산",
                     "대한사람 대한으로 길이 보전하세", ""]
        let new = ["", "  동해물과 백두산이 마르고 닳도록", "  하느님이 보우하사 우리나라 만세", "", "  무궁화 삼천리 화려강산",
                   "  대한사람 대한으로 길이 보전하세", ""]
        #expect(try replace(lines, 1, 7, new) == new)
    }

    /// Not ported: the canonical engine joins new lines that re-wrap one
    /// original line (`restoreOldWrappedLines`). In a note a line break is
    /// content, and the rule drops text when two neighbouring lines share
    /// words, so new lines are stored as written.
    @Test func keepsReWrappedLinesAsWritten() throws {
        #expect(try replace(["The team agreed to ship the beta in May.", "Next item"], 1, 1,
                            ["The team agreed to ship", "the beta in May."])
                == ["The team agreed to ship", "the beta in May.", "Next item"])
        // Inputs that made the ported rule index past the end of the lines.
        #expect(try replace(["the plan is to ship in May", "ship in May and review in June"], 1, 2,
                            ["the plan is to", "ship in", "May", "and review in June"])
                == ["the plan is to", "ship in", "May", "and review in June"])
        #expect(try replace(["- 예산은 다음 주 화요일 회의에서 정해요", "다음 주 화요일 회의에서 정해요"], 1, 2,
                            ["- 예산은", "다음 주 화요일", "회의에서 정해요"])
                == ["- 예산은", "다음 주 화요일", "회의에서 정해요"])
        #expect(try replace(["aaa bbb", "bbb ccc"], 1, 2, ["aaa", "bbb", "ccc"]) == ["aaa", "bbb", "ccc"])
    }

    /// Not ported: the canonical engine splits one merged line back over the
    /// range (at "; " and code operators). That is wrong for prose, so a
    /// merged line stays one line here.
    @Test func doesNotSplitAMergedLine() throws {
        #expect(try replace(["const a = 1;", "const b = 2;"], 1, 2, ["const a = 10; const b = 20;"]) == ["const a = 10; const b = 20;"])
        #expect(try replace(["Rowan met Yun.", "They agreed on May."], 1, 2, ["Rowan met Yun. They agreed on May."])
                == ["Rowan met Yun. They agreed on May."])
    }

    @Test func appendsAndPrependsWithoutAnchor() throws {
        #expect(try apply(["line 1", "line 2"], [.init(op: .append, lines: ["line 3"]), .init(op: .prepend, lines: ["line 0"])])
                == ["line 0", "line 1", "line 2", "line 3"])
        #expect(try apply([""], [.init(op: .append, lines: ["line1"])]) == ["line1"])
        #expect(try apply([""], [.init(op: .prepend, lines: ["line1"])]) == ["line1"])
        #expect(try apply([], [.init(op: .append, lines: ["first"])]) == ["first"])
    }

    @Test func refusesOverlappingRangesAndAllowsSeparateOnes() throws {
        let lines = ["line 1", "line 2", "line 3", "line 4", "line 5"]
        let a = Hashline.Edit(op: .replace, pos: anchor(lines, 1), end: anchor(lines, 3), lines: ["replaced A"])
        let b = Hashline.Edit(op: .replace, pos: anchor(lines, 2), end: anchor(lines, 4), lines: ["replaced B"])
        for edits in [[a, b], [b, a]] {
            do {
                _ = try apply(lines, edits)
                Issue.record("expected an overlap")
            } catch {
                guard case .overlap(let message) = error else { Issue.record("\(error)"); return }
                #expect(message.contains("Overlapping"))
            }
        }
        #expect(try apply(lines, [.init(op: .replace, pos: anchor(lines, 1), end: anchor(lines, 2), lines: ["replaced A"]),
                                  .init(op: .replace, pos: anchor(lines, 4), end: anchor(lines, 5), lines: ["replaced B"])])
                == ["replaced A", "line 3", "replaced B"])
    }

    /// Not in the canonical engine: two different replaces of one line, or a
    /// line replace inside a range, would otherwise let one silently win.
    @Test func refusesTwoReplacesOfTheSameLine() {
        let lines = ["a", "b", "c"]
        let refused: [[Hashline.Edit]] = [
            [.init(op: .replace, pos: anchor(lines, 2), lines: ["x"]), .init(op: .replace, pos: anchor(lines, 2), lines: ["y"])],
            [.init(op: .replace, pos: anchor(lines, 1), end: anchor(lines, 3), lines: ["x"]),
             .init(op: .replace, pos: anchor(lines, 2), lines: ["y"])],
        ]
        for edits in refused {
            #expect(throws: Hashline.Failure.self) { try apply(lines, edits) }
        }
        #expect(throws: Never.self) {
            try apply(lines, [.init(op: .replace, pos: anchor(lines, 2), lines: ["x"]),
                              .init(op: .replace, pos: anchor(lines, 2), lines: ["x"])])
        }
    }

    @Test func refusesOutOfRangeAndStartAfterEnd() {
        #expect(throws: Hashline.Failure.outOfRange(line: 5, count: 2)) {
            try apply(["alpha", "bravo"], [.init(op: .replace, pos: "5#ZZ", lines: ["B"])])
        }
        let lines = ["a", "b", "c"]
        #expect(throws: Hashline.Failure.invalidRange(start: 3, end: 1)) {
            try apply(lines, [.init(op: .replace, pos: anchor(lines, 3), end: anchor(lines, 1), lines: ["x"])])
        }
    }

    @Test func countsEditsThatChangeNothing() throws {
        let lines = ["hello", "world"]
        let report = try Hashline.apply([.init(op: .replace, pos: anchor(lines, 1), lines: ["hello"])], to: lines)
        #expect(report.noopEdits == 1)
        #expect(report.lines == lines)
        #expect(try replace(lines, 1, [String]()) == ["world"])
    }

    @Test func aBadTagAnywhereRefusesTheWholeCall() {
        let lines = ["a", "b", "c"]
        #expect(throws: Hashline.Failure.self) {
            try apply(lines, [.init(op: .replace, pos: anchor(lines, 1), lines: ["A"]),
                              .init(op: .replace, pos: "3#\(Hashline.lineHash(3, "C"))", lines: ["x"])])
        }
    }

    @Test func koreanEditsMatchTheCanonicalEngine() throws {
        let lines = ["## 요약", "윤성님이 요약을 보내요.", "- 다음 회의는 금요일"]
        #expect(anchor(lines, 2) == "2#JR" && anchor(lines, 3) == "3#RX")
        #expect(try apply(lines, [.init(op: .replace, pos: "2#JR", lines: ["태양님이 요약을 보내요."]),
                                  .init(op: .append, pos: "3#RX", lines: ["- 예산은 다음 주에 정해요"])])
                == ["## 요약", "태양님이 요약을 보내요.", "- 다음 회의는 금요일", "- 예산은 다음 주에 정해요"])
    }

    // MARK: - Inserts next to replaced lines (differences from the canonical engine)

    /// The canonical engine sorts an insert at its anchor line, so an insert
    /// anchored inside a replaced range runs after the range has changed size
    /// and reads a line that is gone ("undefined is not an object"). Here the
    /// whole call is refused.
    @Test func refusesAnInsertInsideAReplacedRange() {
        let lines = (1...8).map { "line \($0)" }
        let range = Hashline.Edit(op: .replace, pos: anchor(lines, 5), end: anchor(lines, 8), lines: ["one line"])
        let inserts: [Hashline.Edit] = [
            .init(op: .append, pos: anchor(lines, 6), lines: ["x"]),
            .init(op: .append, pos: anchor(lines, 5), lines: ["x"]),
            .init(op: .prepend, pos: anchor(lines, 6), lines: ["x"]),
            .init(op: .prepend, pos: anchor(lines, 8), lines: ["x"]),
        ]
        for insert in inserts {
            for edits in [[range, insert], [insert, range]] {
                do {
                    _ = try apply(lines, edits)
                    Issue.record("expected an overlap")
                } catch {
                    guard case .overlap(let message) = error else { Issue.record("\(error)"); return }
                    #expect(message.contains("is inside lines 5-8"))
                }
            }
        }
    }

    /// The gaps at both ends of a replaced range stay free.
    @Test func insertsAtBothEndsOfAReplacedRange() throws {
        let lines = ["a", "b", "c", "d"]
        #expect(try apply(lines, [
            .init(op: .replace, pos: anchor(lines, 2), end: anchor(lines, 3), lines: ["B", "B2", "B3"]),
            .init(op: .append, pos: anchor(lines, 3), lines: ["after"]),
            .init(op: .prepend, pos: anchor(lines, 2), lines: ["before"]),
        ]) == ["a", "before", "B", "B2", "B3", "after", "d"])
    }

    /// An append after a replaced line lands after the whole replacement
    /// (the canonical engine puts it after the first new line).
    @Test func appendsAfterTheWholeReplacementOfItsAnchor() throws {
        let lines = ["- item"]
        #expect(try apply(lines, [
            .init(op: .append, pos: anchor(lines, 1), lines: ["- added"]),
            .init(op: .replace, pos: anchor(lines, 1), lines: ["- one", "- two", "- three"]),
        ]) == ["- one", "- two", "- three", "- added"])
    }

    /// A deleted line can still anchor inserts (the canonical engine reads the
    /// removed line and fails).
    @Test func insertsAroundADeletedLine() throws {
        let lines = ["a", "b", "c"]
        #expect(try apply(lines, [
            .init(op: .replace, pos: anchor(lines, 3), lines: []),
            .init(op: .prepend, pos: anchor(lines, 3), lines: ["x", "y"]),
        ]) == ["a", "b", "x", "y"])
        #expect(try apply(lines, [
            .init(op: .replace, pos: anchor(lines, 3), lines: []),
            .init(op: .append, pos: anchor(lines, 3), lines: ["z"]),
        ]) == ["a", "b", "z"])
        #expect(try apply(["only"], [
            .init(op: .replace, pos: anchor(["only"], 1), lines: []),
            .init(op: .prepend, pos: anchor(["only"], 1), lines: ["new"]),
        ]) == ["new"])
    }

    /// The echo of an anchor line is recognised against the line as the
    /// caller read it, also when another edit of the same call sits there.
    @Test func stripsTheAnchorEchoAgainstTheOriginalLine() throws {
        let lines = ["a", "- anchor", "c"]
        #expect(try apply(lines, [
            .init(op: .prepend, pos: anchor(lines, 2), lines: ["first"]),
            .init(op: .prepend, pos: anchor(lines, 2), lines: ["second", "- anchor"]),
        ]) == ["a", "second", "first", "- anchor", "c"])
    }

    /// `end` given alone is the range end...end, as in the canonical engine,
    /// so the echo of the line after the range is dropped.
    @Test func treatsEndAloneAsARangeOfOneLine() throws {
        let lines = ["keep", "old", "***"]
        #expect(try apply(lines, [.init(op: .replace, end: anchor(lines, 2), lines: ["new", "more", "***"])])
                == ["keep", "new", "more", "***"])
    }

    /// The echo of the line after a range is recognised against the lines as
    /// the caller read them, not against lines appended in the same call.
    @Test func stripsTheRangeEchoAgainstTheOriginalLines() throws {
        let lines = ["a", "b", "c", "d line"]
        #expect(try apply(lines, [
            .init(op: .replace, pos: anchor(lines, 2), end: anchor(lines, 3), lines: ["B", "C", "C2", "d line"]),
            .init(op: .append, pos: anchor(lines, 3), lines: ["x"]),
        ]) == ["a", "B", "C", "C2", "x", "d line"])
        #expect(try apply(lines, [
            .init(op: .replace, pos: anchor(lines, 2), end: anchor(lines, 3), lines: ["B", "C", "x"]),
            .init(op: .append, pos: anchor(lines, 3), lines: ["x"]),
        ]) == ["a", "B", "C", "x", "x", "d line"])
    }

    // MARK: - Normalising (normalize-edits.test.ts)

    @Test func normalisesAnchorsAsTheCanonicalEngine() throws {
        let lines = (1...8).map { "line \($0)" }
        func parsed(_ edit: Hashline.Edit) throws -> Hashline.Edit { try Hashline.Parsed(edit, index: 0, lines: lines).edit }
        #expect(try parsed(.init(op: .replace, pos: "2#VK", lines: ["updated"])) == .init(op: .replace, pos: "2#VK", lines: ["updated"]))
        #expect(try parsed(.init(op: .replace, pos: "2#VK", end: "4#MB", lines: ["a", "b"]))
                == .init(op: .replace, pos: "2#VK", end: "4#MB", lines: ["a", "b"]))
        #expect(try parsed(.init(op: .append, pos: "2#VK", lines: ["after"])) == .init(op: .append, pos: "2#VK", lines: ["after"]))
        #expect(try parsed(.init(op: .prepend, pos: "3#ZZ", end: "7#PP", lines: ["before"]))
                == .init(op: .prepend, pos: "3#ZZ", lines: ["before"]))
        #expect(try parsed(.init(op: .append, pos: "  ", end: "7#PP", lines: ["after"])) == .init(op: .append, pos: "7#PP", lines: ["after"]))
        #expect(throws: Hashline.Failure.self) { try parsed(.init(op: .replace, pos: " ", lines: ["x"])) }
    }
}
