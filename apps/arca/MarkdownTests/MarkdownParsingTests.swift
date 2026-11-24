import Foundation
import XCTest
import Darwin

final class MarkdownParsingTests: XCTestCase {
    private func text(_ value: AttributedString) -> String { String(value.characters) }

    func testKoreanPunctuationBoundary() {
        for (source, expected) in [(#"**중요한 문장.**은"#, "중요한 문장.은"),
                                   (#"**"인용"**는"#, "\"인용\"는")] {
            let parsed = MarkdownInlineParser.parse(source)
            XCTAssertEqual(text(parsed), expected)
            XCTAssertTrue(parsed.runs.first!.inlinePresentationIntent!.contains(.stronglyEmphasized))
            XCTAssertNil(parsed.runs.last!.inlinePresentationIntent)
        }
    }

    func testOrdinaryEmphasisKeepsFoundationBehavior() throws {
        for source in ["**일반 강조**와 *기울임*", "plain text", "__strong__", "~~removed~~", "**unfinished", "***nested***"] {
            let native = try AttributedString(markdown: source, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
            XCTAssertEqual(MarkdownInlineParser.parse(source), native)
        }
    }

    func testCodeAndEscapesAreNotRepaired() {
        let code = MarkdownInlineParser.parse(#"`**예시.**은` 그리고 `` `**다른.**는` ``"#)
        XCTAssertEqual(text(code), "**예시.**은 그리고 `**다른.**는`")
        XCTAssertTrue(code.runs.first!.inlinePresentationIntent!.contains(.code))
        XCTAssertEqual(text(MarkdownInlineParser.parse(#"\*\*예시.\*\*은"#)), "**예시.**은")
    }

    func testAuthoredWhitespaceIsPreservedAndInsertedBoundaryNeverLeaks() {
        let parsed = MarkdownInlineParser.parse("&#x2009; **예시.**은 \u{2009}")
        XCTAssertEqual(text(parsed), "\u{2009} 예시.은 \u{2009}")
        XCTAssertEqual(text(MarkdownInlineParser.parse("**예시.**은")), "예시.은")
        XCTAssertEqual(text(MarkdownInlineParser.parse("&#x2009;**&#x2009;.**은")), "\u{2009}\u{2009}.은")
    }

    func testAuthorHTMLRemainsInertAndBoundaryNeverLeaks() {
        let source = #"<b>literal</b><!--arca-markdown-boundary--> **예시.**은"#
        let parsed = MarkdownInlineParser.parse(source)
        XCTAssertEqual(text(parsed), #"<b>literal</b><!--arca-markdown-boundary--> 예시.은"#)
        XCTAssertTrue(parsed.runs.allSatisfy { $0.link == nil && $0.imageURL == nil })
    }

    func testOnlySafeLinksAndNoRemoteImageAttributes() {
        let source = "[web](https://example.test) [mail](mailto:hello@example.test) [bad](javascript:alert) [local](file:///tmp/example) [data](data:text/plain,hello) ![image](https://example.test/image.png)"
        let parsed = MarkdownInlineParser.parse(source)
        XCTAssertEqual(parsed.runs.compactMap { $0.link?.scheme }, ["https", "mailto"])
        XCTAssertTrue(parsed.runs.allSatisfy { $0.imageURL == nil })
        XCTAssertEqual(text(parsed), "web mail bad local data image")
    }

    func testNormalizationDoesNotMutateLinkDestinationsOrHTML() throws {
        let source = #"[source](https://example.test/**예시.**은)"#
        let parsed = MarkdownInlineParser.parse(source)
        let native = try AttributedString(markdown: source, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
        XCTAssertEqual(parsed.runs.first!.link, native.runs.first!.link)
        let reference = "[source][ref]\n\n[ref]: https://example.test/**예시.**은"
        let nativeReference = try AttributedString(markdown: reference, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
        XCTAssertEqual(MarkdownInlineParser.parse(reference).runs.compactMap(\.link), nativeReference.runs.compactMap(\.link))
        XCTAssertEqual(text(MarkdownInlineParser.parse(#"<span title="**예시.**은">literal</span>"#)), #"<span title="**예시.**은">literal</span>"#)
    }

    func testMathSourceIsPreservedWithoutTypesetting() {
        for source in [#"\(a_b * c\)"#, #"\[a_b * c\]"#, #"$$a_b * c$$"#, #"$a_b * c$"#, #"$2*x*$"#,
                       #"\(a_b * unfinished"#, "$$a_b * unfinished", "$5 and $10"] {
            XCTAssertEqual(text(MarkdownInlineParser.parse(source)), source)
        }
        XCTAssertEqual(text(MarkdownInlineParser.parse(#"`\(code\)` **after.**은"#)), #"\(code\) after.은"#)
    }

    func testHeadingsListsQuotesAndOrder() {
        XCTAssertEqual(MarkdownBlockParser.parse("# Title\n\n- first\n- **second**\n> quote\n4. fourth\n5. fifth\n+ last"), [
            .heading(1, "Title"), .bullets(["first", "**second**"]), .quote("quote"),
            .numbered(start: 4, items: ["fourth", "fifth"]), .bullets(["last"])
        ])
        XCTAssertEqual(MarkdownBlockParser.parse("#identifier\n\n#### Heading"), [.paragraph("#identifier"), .heading(4, "Heading")])
    }

    func testParagraphAndLegacyBoldHeading() {
        XCTAssertEqual(MarkdownBlockParser.parse("one\ntwo\n\nthree\n\n**Label**"),
                       [.paragraph("one\ntwo"), .paragraph("three"), .heading(3, "Label")])
    }

    func testSetextHeadingsKeepInlineAndMultilineText() {
        XCTAssertEqual(MarkdownBlockParser.parse("  **Outline**  \n   ===\t\n\nSecond line\nwrapped text\n-\nNext"), [
            .heading(1, "**Outline**"), .heading(2, "Second line\nwrapped text"), .paragraph("Next")
        ])
        let compact = MarkdownInlineParser.compact("**Outline**\n=\n\nDetails\n----")
        XCTAssertEqual(text(compact), "Outline Details")
        XCTAssertTrue(compact.runs.first?.inlinePresentationIntent?.contains(.stronglyEmphasized) == true)
    }

    func testSetextUnderlineNeedsAnAdjacentParagraphOutsideVerbatimBlocks() {
        XCTAssertEqual(MarkdownBlockParser.parse("Intro\n\n---\n-----\n***\n___"),
                       [.paragraph("Intro"), .divider, .divider, .divider, .divider])
        XCTAssertEqual(MarkdownBlockParser.parse("===\n\n# ATX\n---\n> Quote\n---\n- Item\n---"),
                       [.paragraph("==="), .heading(1, "ATX"), .divider, .quote("Quote"), .divider, .bullets(["Item"]), .divider])
        XCTAssertEqual(MarkdownBlockParser.parse("Intro\n    ---\n\t==="),
                       [.paragraph("Intro"), .code(language: nil, code: "    ---\n\t===")])
        XCTAssertEqual(MarkdownBlockParser.parse("Intro\n\\---\n- -\n= ="),
                       [.paragraph("Intro\n\\---"), .bullets(["-"]), .paragraph("= =")])
        XCTAssertEqual(MarkdownBlockParser.parse("```\nTitle\n===\n```\n$$\nFormula\n---\n$$"),
                       [.code(language: nil, code: "Title\n==="), .literal("$$\nFormula\n---\n$$")])
        XCTAssertEqual(MarkdownBlockParser.parse("| --- | :---: |"), [.paragraph("| --- | :---: |")])
    }

    func testSetextAndOneColumnPipeTableStayDistinct() {
        let source = "Outline\n===\n| Option |\n| --- |\n| Draft |\n\nNext\n---"
        XCTAssertEqual(MarkdownBlockParser.parse(source), [
            .heading(1, "Outline"),
            .table(.init(header: ["Option"], alignments: [.leading], rows: [["Draft"]])),
            .heading(2, "Next")
        ])
    }

    func testSetextHeadingDoesNotBreakLeadingParagraphSplit() throws {
        let source = "Intro\nwrapped\n\nOutline\n---\n\nAfter"
        let lead = try XCTUnwrap(MarkdownBlockParser.leadingParagraph(source))
        XCTAssertEqual(lead.paragraph, "Intro\nwrapped")
        XCTAssertEqual(lead.remainder, "\nOutline\n---\n\nAfter")
        XCTAssertEqual([.paragraph(lead.paragraph)] + MarkdownBlockParser.parse(lead.remainder),
                       [.paragraph("Intro\nwrapped"), .heading(2, "Outline"), .paragraph("After")])
        XCTAssertEqual(MarkdownBlockParser.parse(source),
                       [.paragraph("Intro\nwrapped"), .heading(2, "Outline"), .paragraph("After")])
        XCTAssertNil(MarkdownBlockParser.leadingParagraph("Outline\n---\n\nAfter"))
    }

    func testFenceLengthAndCodePayload() {
        let payload = "  **예시.**은\n```\nlet x = \"\\(raw\\)\"\n"
        XCTAssertEqual(MarkdownBlockParser.parse("````swift\n" + payload + "\n````\nAfter"), [
            .code(language: "swift", code: payload), .paragraph("After")
        ])
        XCTAssertEqual(MarkdownBlockParser.parse("~~~text\n**literal.**은\n~~~"), [
            .code(language: "text", code: "**literal.**은")
        ])
    }

    func testIndentedCodeRetainsSourceWhitespace() {
        let source = "    **예시.**은\n\tprint(1)"
        XCTAssertEqual(MarkdownBlockParser.parse(source), [.code(language: nil, code: source)])
    }

    func testIncompleteFenceRetainsCode() {
        XCTAssertEqual(MarkdownBlockParser.parse("```swift\nlet value = **unfinished"), [
            .code(language: "swift", code: "let value = **unfinished")
        ])
        XCTAssertEqual(MarkdownBlockParser.parse("````\n```\nend"), [
            .code(language: nil, code: "```\nend")
        ])
    }

    func testDisplayMathBypassesBlockGrammar() {
        for source in ["\\[\n- a_b\n=\n\\]", "$$\n* a_b\n$$", "$$a\n- b\n$$", "\\[a\n* b\n\\]", "\\[\n# unfinished"] {
            XCTAssertEqual(MarkdownBlockParser.parse(source), [.literal(source)])
        }
    }

    func testCompactPreviewUsesTheSameSafeGrammar() {
        let parsed = MarkdownInlineParser.compact("# Title\n\n- **중요.**은\n- [unsafe](javascript:alert)\n\n4. fourth")
        XCTAssertEqual(text(parsed), "Title • 중요.은 • unsafe 4. fourth")
        XCTAssertTrue(parsed.runs.allSatisfy { $0.link == nil })
        XCTAssertEqual(text(MarkdownInlineParser.compact("```\n  **raw.**은\n```")), "  **raw.**은")
    }

    func testSearchMatchesRenderedMarkdownInInputOrder() throws {
        var index = SearchIndex()
        let rows = [
            SearchRow(id: 9, title: "First", summary: "Intro\n\n- [Café **agenda**](https://example.test/hidden-target)\n\n```swift\nlet draft_v2 = 1\n```"),
            SearchRow(id: 2, title: "Second", summary: "**Café** agenda"),
            SearchRow(id: 6, title: "Third", summary: nil)
        ]
        index.retain(rows.map(\.id))
        let first = search(index, rows, "cafe AGENDA")
        XCTAssertTrue(first.matches.isEmpty)
        XCTAssertEqual(first.pending.map(\.id), [9, 2])
        index.merge(try SearchIndex.project(first.pending))

        let ready = search(index, rows, "cafe AGENDA")
        XCTAssertEqual(ready.matches.map(\.id), [9, 2])
        XCTAssertTrue(ready.pending.isEmpty)
        XCTAssertEqual(search(index, rows, "draft_v2").matches.map(\.id), [9])
        XCTAssertTrue(search(index, rows, "hidden-target").matches.isEmpty)
        XCTAssertTrue(search(index, rows, "absent").matches.isEmpty)
    }

    func testSearchUsesLiveSummaryWhileAnUpdatedProjectionIsPending() throws {
        var index = SearchIndex()
        var rows = [SearchRow(id: 1, title: "Same title", summary: "Old plan"),
                    SearchRow(id: 2, title: "Other", summary: "Old plan")]
        index.retain(rows.map(\.id))
        index.merge(try SearchIndex.project(search(index, rows, "old plan").pending))

        rows[0].summary = "New plan"
        let updated = search(index, rows, "old plan")
        XCTAssertEqual(updated.matches.map(\.id), [2])
        XCTAssertEqual(updated.pending.map(\.source), ["New plan"])
        index.merge(try SearchIndex.project(updated.pending))
        XCTAssertEqual(search(index, rows, "new plan").matches.map(\.id), [1])
        rows[0].summary = nil
        XCTAssertTrue(search(index, rows, "new plan").matches.isEmpty)
    }

    func testSearchDropsDeletedAndClosedSearchProjections() throws {
        var index = SearchIndex()
        let rows = [SearchRow(id: 1, title: "title", summary: "Plan")]
        index.retain([1])
        let projected = try SearchIndex.project(search(index, rows, "plan").pending)
        index.merge(projected)
        index.retain([])
        index.merge(projected) // A worker completion after the row or search was removed.
        XCTAssertTrue(search(index, [], "plan").matches.isEmpty)
        index.retain([1])
        XCTAssertEqual(search(index, rows, "plan").pending.map(\.id), [1])
    }

    func testEmptyAndTitleMatchedSearchDoNotReadSummary() {
        let index = SearchIndex()
        let rows = [SearchRow(id: 1, title: "Café meeting", summary: "Note")]
        for query in ["", "CAFE"] {
            let results = index.filter(rows, query: query, id: \.id, title: \.title, markdown: { _ in
                XCTFail("A title match or empty query must not read the summary")
                return nil
            })
            XCTAssertEqual(results.matches.map(\.id), [1])
            XCTAssertTrue(results.pending.isEmpty)
        }
    }

    private typealias SearchIndex = MarkdownSearchIndex<Int>

    private struct SearchRow {
        let id: Int
        let title: String
        var summary: String?
    }

    private func search(_ index: SearchIndex, _ rows: [SearchRow], _ query: String) -> SearchIndex.Results<SearchRow> {
        index.filter(rows, query: query, id: \.id, title: \.title, markdown: \.summary)
    }

    func testNoninteractiveInlineContentKeepsFormattingWithoutLinks() {
        let source = "**Ready** [document](https://example.test/draft) and `draft_v2`"
        let linked = MarkdownInlineParser.compact(source)
        let noninteractive = MarkdownInlineParser.compact(source, allowsLinks: false)
        XCTAssertEqual(text(noninteractive), text(linked))
        XCTAssertTrue(linked.runs.contains { $0.link != nil })
        XCTAssertTrue(noninteractive.runs.allSatisfy { $0.link == nil })
        XCTAssertTrue(noninteractive.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
        XCTAssertTrue(noninteractive.runs.contains { $0.inlinePresentationIntent?.contains(.code) == true })
    }

    func testTaskListItemsAreReadOnlyPresentationData() {
        XCTAssertEqual(MarkdownInlineParser.taskListItem("[x] **done**")?.checked, true)
        XCTAssertEqual(MarkdownInlineParser.taskListItem("[ ] pending")?.checked, false)
        XCTAssertEqual(MarkdownInlineParser.taskListItem("[X] done")?.text, "done")
        XCTAssertNil(MarkdownInlineParser.taskListItem(#"\[x] literal"#))
        XCTAssertNil(MarkdownInlineParser.taskListItem("`[x] code`"))
        XCTAssertEqual(text(MarkdownInlineParser.compact("- [x] **done**\n- [ ] pending\n- ordinary")), "☑ done ☐ pending • ordinary")
        XCTAssertEqual(text(MarkdownInlineParser.compact("```\n- [x] code\n```")), "- [x] code")
        XCTAssertEqual(MarkdownBlockParser.parse("- [x] done\n- [ ] pending"), [.bullets(["[x] done", "[ ] pending"])])
    }

    func testOrderedTaskListKeepsNumbersStateAndFormatting() {
        let source = "4. [x] **Reviewed**\n5. [ ] [Draft](https://example.test/draft)\n6. Ordinary\n7. ` [x] code `"
        let parsed = MarkdownInlineParser.compact(source, allowsLinks: false)
        XCTAssertEqual(text(parsed), "4. ☑ Reviewed 5. ☐ Draft 6. Ordinary 7. [x] code")
        XCTAssertTrue(parsed.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
        XCTAssertTrue(parsed.runs.contains { $0.inlinePresentationIntent?.contains(.code) == true })
        XCTAssertTrue(parsed.runs.allSatisfy { $0.link == nil })
        let escaped = #"\[x] literal"#
        XCTAssertEqual(text(MarkdownInlineParser.compact("1) " + escaped)),
                       "1. " + text(MarkdownInlineParser.parse(escaped)))
        XCTAssertEqual(text(MarkdownInlineParser.compact("2) [X] Done")), "2. ☑ Done")
    }

    func testNestedListsAndIndentedContinuationKeepReadingOrder() {
        let source = """
        10. [x] **Plan**
            First continuation
            - [ ] [Review](https://example.test/hidden-target)
              Child detail
              4) [x] Confirm
            Parent tail
        11. Finish

        Separate paragraph
        """
        let blocks = MarkdownBlockParser.parse(source)
        XCTAssertEqual(blocks.count, 2)
        XCTAssertEqual(blocks.last, .paragraph("Separate paragraph"))
        let compact = MarkdownInlineParser.compact(source, allowsLinks: false)
        XCTAssertEqual(text(compact), "10. ☑ Plan First continuation ☐ Review Child detail 4. ☑ Confirm Parent tail 11. Finish Separate paragraph")
        XCTAssertTrue(compact.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
        XCTAssertTrue(compact.runs.allSatisfy { $0.link == nil })
    }

    func testListRelativeIndentProtectsCodeAndLiteralBoundaries() {
        let source = """
        - Parent
          - Child

          ```swift
          - [x] fenced
          ```

              - [x] indented

          $$
          - [x] math
          $$
        - Next
        Unindented paragraph
        ```txt
         [ ] outside
        ```
        """
        let blocks = MarkdownBlockParser.parse(source)
        XCTAssertEqual(blocks.count, 3)
        XCTAssertEqual(blocks.dropFirst().first, .paragraph("Unindented paragraph"))
        XCTAssertEqual(blocks.last, .code(language: "txt", code: " [ ] outside"))
        let compact = MarkdownInlineParser.compact(source)
        let code = compact.runs.filter { $0.inlinePresentationIntent?.contains(.code) == true }
            .map { String(compact.characters[$0.range]) }
        XCTAssertEqual(code, ["- [x] fenced", "    - [x] indented", " [ ] outside"])
        XCTAssertTrue(text(compact).contains("$$\n- [x] math\n$$ • Next"))
    }

    func testNestedRowsUseTheRelativeContentColumn() {
        let source = "- Parent\n  \t- Child\n        4. Grandchild\n  Last line\n- Sibling"
        XCTAssertEqual(MarkdownBlockParser.parse(source), [
            .structuredList(start: nil, items: [
                [.paragraph("Parent"), .structuredList(start: nil, items: [
                    [.paragraph("Child"), .numbered(start: 4, items: ["Grandchild"])]
                ]), .paragraph("Last line")],
                [.paragraph("Sibling")]
            ])
        ])
        // Two spaces are enough after a bullet, not after a two-digit marker.
        XCTAssertEqual(MarkdownBlockParser.parse("10. Parent\n  - Separate"), [
            .numbered(start: 10, items: ["Parent"]), .bullets(["Separate"])
        ])
        XCTAssertEqual(MarkdownBlockParser.parse("-    padded item\n- ordinary"), [.bullets(["   padded item", "ordinary"])])
    }

    func testStreamedListFenceDoesNotCaptureAnOutsideBlock() {
        let source = "- [ ]\n  Check this\n  ~~~text\n  - [x] code\n\n# Outside"
        let blocks = MarkdownBlockParser.parse(source)
        XCTAssertEqual(blocks, [
            .structuredList(start: nil, items: [[.paragraph("[ ]\nCheck this"), .code(language: "text", code: "- [x] code")]]),
            .heading(1, "Outside")
        ])
        XCTAssertEqual(text(MarkdownInlineParser.compact(source)), "☐ Check this - [x] code Outside")
    }

    func testDeepListsKeepOverflowSourceLiteral() {
        let source = (0..<10).map { String(repeating: "  ", count: $0) + "- Level \($0)" }.joined(separator: "\n")
        var block = MarkdownBlockParser.parse(source).first
        var renderedDepth = 0
        while case .structuredList(_, let items) = block {
            renderedDepth += 1
            block = items.first?.dropFirst().first
        }
        XCTAssertEqual(renderedDepth, 6)
        XCTAssertEqual(block, .literal("- Level 6"))
        XCTAssertTrue(text(MarkdownInlineParser.compact(source)).contains("Level 9"))
    }

    func testNestedBlocksKeepTableAndOuterSetextBoundaries() {
        let source = """
        - Materials

          | Item | Count |
          | --- | ---: |
          | Tape | 2 |
        - Next
        Outside
        =======
        """
        let table = MarkdownBlockParser.Table(header: ["Item", "Count"], alignments: [.leading, .trailing], rows: [["Tape", "2"]])
        XCTAssertEqual(MarkdownBlockParser.parse(source), [
            .structuredList(start: nil, items: [[.paragraph("Materials"), .table(table)], [.paragraph("Next")]]),
            .heading(1, "Outside")
        ])
    }

    func testListTasksStartAfterFullMarkerPadding() {
        let flat = "1.  [x] 완료\n2.    [ ] Pending"
        XCTAssertEqual(MarkdownBlockParser.parse(flat), [.numbered(start: 1, items: ["[x] 완료", "[ ] Pending"])])
        XCTAssertEqual(text(MarkdownInlineParser.compact(flat)), "1. ☑ 완료 2. ☐ Pending")

        let nested = "1.  [x] Parent\n    -   [ ] Child\n2.   [x] Next"
        XCTAssertEqual(text(MarkdownInlineParser.compact(nested)), "1. ☑ Parent ☐ Child 2. ☑ Next")
    }

    func testMathPreservesSurroundingEmphasisAndLinkContext() {
        for formula in ["$x$", #"\(a_b\)"#] {
            let parsed = MarkdownInlineParser.parse("**before " + formula + " after**")
            XCTAssertEqual(text(parsed), "before " + formula + " after")
            XCTAssertTrue(parsed.runs.allSatisfy { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
            let source = "[formula " + formula + "](https://example.test)"
            let linked = MarkdownInlineParser.parse(source)
            XCTAssertEqual(text(linked), "formula " + formula)
            XCTAssertTrue(linked.runs.allSatisfy { $0.link?.absoluteString == "https://example.test" })
            let compact = MarkdownInlineParser.compact(source, allowsLinks: false)
            XCTAssertEqual(text(compact), text(linked))
            XCTAssertTrue(compact.runs.allSatisfy { $0.link == nil })
        }
    }

    func testAdjacentMathCodeAndLiteralSourceRemainIntact() {
        let formula = #"\(a_b * c &amp; [x] \text{y}\)"#
        let source = "**before " + formula + " after**`**code.**은`$2*x*$"
        let parsed = MarkdownInlineParser.parse(source)
        XCTAssertEqual(text(parsed), "before " + formula + " after**code.**은$2*x*$")
        XCTAssertTrue(parsed.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
        XCTAssertTrue(parsed.runs.contains { $0.inlinePresentationIntent?.contains(.code) == true })
        XCTAssertEqual(text(MarkdownInlineParser.parse(formula)), formula)
        XCTAssertEqual(MarkdownBlockParser.parse("```tex\n" + source + "\n```"), [.code(language: "tex", code: source)])
        XCTAssertEqual(text(MarkdownInlineParser.compact("- [formula $x$](https://example.test)", allowsLinks: false)), "• formula $x$")
    }

    func testLongOrdinaryTokensDoNotRescanEverySuffix() {
        let routes: [(String) -> AttributedString] = [
            { MarkdownInlineParser.parse($0) },
            { MarkdownInlineParser.compact("**예시.**은 " + $0) }
        ]
        for (routeIndex, route) in routes.enumerated() {
            _ = route("warmup")
            var medians: [UInt64] = []
            for count in [1000, 2000, 4000, 8000] {
                let source = String(repeating: "a", count: count)
                var samples: [UInt64] = []
                for _ in 0..<3 {
                    let start = clock()
                    let parsed = route(source)
                    samples.append(UInt64(clock() - start))
                    XCTAssertEqual(text(parsed), (routeIndex == 0 ? "" : "예시.은 ") + source)
                }
                medians.append(samples.sorted()[1])
            }
            // CPU time excludes other build processes preempting this test.
            // Eight times the input must not show the prior roughly 64x rescan cost.
            XCTAssertLessThan(medians[3], medians[0] * 20)
        }
    }

    func testParagraphsKeepAuthoredLineBreaks() {
        let draft = "Hi Rowan,\nThanks for the planning call.\nThe revised outline is attached.\n\nBest,\nAvery"
        XCTAssertEqual(MarkdownBlockParser.parse(draft), [
            .paragraph("Hi Rowan,\nThanks for the planning call.\nThe revised outline is attached."),
            .paragraph("Best,\nAvery")
        ])
        XCTAssertEqual(text(MarkdownInlineParser.parse("Best,\nAvery")), "Best,\nAvery")
        let korean = "김대표님, 오늘 통화 감사합니다.\n논의한 내용을 정리해 보내드립니다."
        XCTAssertEqual(MarkdownBlockParser.parse(korean), [.paragraph(korean)])
        XCTAssertEqual(text(MarkdownInlineParser.parse(korean)), korean)
    }

    func testInlineMarkupSpansAuthoredLineBreaks() {
        let strong = MarkdownInlineParser.parse("**bold\ncontinued** after")
        XCTAssertEqual(text(strong), "bold\ncontinued after")
        XCTAssertTrue(strong.runs.first!.inlinePresentationIntent!.contains(.stronglyEmphasized))
        let korean = MarkdownInlineParser.parse("**확인한 내용.**은\n다음 줄이에요.")
        XCTAssertEqual(text(korean), "확인한 내용.은\n다음 줄이에요.")
        XCTAssertTrue(korean.runs.first!.inlinePresentationIntent!.contains(.stronglyEmphasized))
        let link = MarkdownInlineParser.parse("[label\nwrapped](https://example.test)")
        XCTAssertEqual(text(link), "label\nwrapped")
        XCTAssertTrue(link.runs.allSatisfy { $0.link?.absoluteString == "https://example.test" })
        // CommonMark turns a line break inside a code span into a space.
        XCTAssertEqual(text(MarkdownInlineParser.parse("`code\nmore`")), "code more")
    }

    func testTablesKeepAdjacentHeadersAndProseInOrder() {
        let source = """
        가상 산책 계획을 비교해요.
        | 코스 | 위치 | 시간 |
        | :--- | :---: | ---: |
        | 솔숲 | 북쪽 | 20분 |
        | 강변 | 남쪽 | 35분 |
        준비 | 추천
        ----- | -----
        모자 | 챙기기
        다음에는 공원을 살펴봐요.
        """
        let first = MarkdownBlockParser.Table(header: ["코스", "위치", "시간"], alignments: [.leading, .center, .trailing],
                                             rows: [["솔숲", "북쪽", "20분"], ["강변", "남쪽", "35분"]])
        let second = MarkdownBlockParser.Table(header: ["준비", "추천"], alignments: [.leading, .leading],
                                              rows: [["모자", "챙기기"]])
        XCTAssertEqual(MarkdownBlockParser.parse(source), [
            .paragraph("가상 산책 계획을 비교해요."), .table(first), .table(second), .paragraph("다음에는 공원을 살펴봐요.")
        ])
        let lead = try! XCTUnwrap(MarkdownBlockParser.leadingParagraph(source))
        XCTAssertEqual(lead.paragraph, "가상 산책 계획을 비교해요.")
        XCTAssertEqual(MarkdownBlockParser.parse(lead.remainder), [.table(first), .table(second), .paragraph("다음에는 공원을 살펴봐요.")])
        XCTAssertNil(MarkdownBlockParser.leadingParagraph(lead.remainder))
    }

    func testTableCellsUseInlineFormattingAndOnlySafeLinks() throws {
        let source = #"""
        | 내용 | 예시 |
        | --- | --- |
        | **솔숲.**은 | ``a`b|c``과 `오전\|오후` |
        | 연필\|펜 | [지도](https://example.test/map) [가짜](javascript:alert) ![장식](https://example.test/a.png) |
        """#
        guard case .table(let table) = try XCTUnwrap(MarkdownBlockParser.parse(source).first) else { return XCTFail() }
        XCTAssertEqual(table.rows[0], ["**솔숲.**은", "``a`b|c``과 `오전|오후`"])
        XCTAssertEqual(table.rows[1][0], #"연필\|펜"#)
        let compact = MarkdownInlineParser.compact(source)
        XCTAssertEqual(text(compact), "내용 예시 솔숲.은 a`b|c과 오전|오후 연필|펜 지도 가짜 장식")
        XCTAssertTrue(compact.runs.contains { $0.inlinePresentationIntent?.contains(.code) == true })
        XCTAssertTrue(compact.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
        XCTAssertEqual(compact.runs.compactMap { $0.link?.absoluteString }, ["https://example.test/map"])
        XCTAssertTrue(compact.runs.allSatisfy { $0.imageURL == nil })
    }

    func testRaggedAndStreamingRowsPreserveStableTableShape() {
        let prefix = " | 항목 | 안내 |\r\n | --- | --- |"
        let header = ["항목", "안내"]
        let alignments: [MarkdownBlockParser.Table.Alignment] = [.leading, .leading]
        XCTAssertEqual(MarkdownBlockParser.parse(String(prefix.dropLast(6))).count, 1)
        guard case .paragraph = MarkdownBlockParser.parse(String(prefix.dropLast(6))).first else { return XCTFail() }
        XCTAssertEqual(MarkdownBlockParser.parse(prefix), [.table(.init(header: header, alignments: alignments, rows: []))])
        for (line, expected) in [
            ("|", [""]),
            ("| 산책", ["산책"]),
            ("| 산책 | `준", ["산책", "`준"]),
            ("| 산책 | `준|비`", ["산책", "`준|비`"]),
            ("| 산책 | | 초과 |", ["산책", ""]),
        ] {
            XCTAssertEqual(MarkdownBlockParser.parse(prefix + "\r\n" + line), [
                .table(.init(header: header, alignments: alignments, rows: [expected]))
            ])
        }
        XCTAssertEqual(MarkdownBlockParser.parse("| 메모 |\n| --- |\n| 확인 |"), [
            .table(.init(header: ["메모"], alignments: [.leading], rows: [["확인"]]))
        ])
    }

    func testAValidSeparatorAndStructuralPipesAreRequired() {
        for value in [
            "Use A | B in prose.",
            "| A | B |\n| : | --- |",
            "| A | B |\n| --- |",
            "| A | B |\n| --- | = |",
            #"A \| B"# + "\n--- | ---",
            "`a|b`\n| --- |",
        ] {
            XCTAssertEqual(MarkdownBlockParser.parse(value), [.paragraph(value)])
        }
        let source = "| A | B |\n| --- | --- |\n| x | y |"
        XCTAssertEqual(MarkdownBlockParser.parse("```\n\(source)\n```"), [.code(language: nil, code: source)])
        XCTAssertEqual(MarkdownBlockParser.parse("    \(source.replacingOccurrences(of: "\n", with: "\n    "))").count, 1)
        let blocks = MarkdownBlockParser.parse(source + "\n# Keep | heading\n- keep | list\n> keep | quote")
        XCTAssertEqual(Array(blocks.dropFirst()), [.heading(1, "Keep | heading"), .bullets(["keep | list"]), .quote("keep | quote")])
    }

    func testTableSearchMatchesCellLabelsButNotMarkupOrDestinations() throws {
        var index = SearchIndex()
        let rows = [SearchRow(id: 1, title: "Route", summary: "| 지역 | 추천 |\n| --- | --- |\n| 풀밭 | [산책길](https://example.test/internal-target) |")]
        index.retain([1])
        index.merge(try SearchIndex.project(search(index, rows, "산책길").pending))
        XCTAssertEqual(search(index, rows, "풀밭 산책길").matches.map(\.id), [1])
        XCTAssertTrue(search(index, rows, "---").matches.isEmpty)
        XCTAssertTrue(search(index, rows, "internal-target").matches.isEmpty)
    }

    func testCompactTablesProjectVisibleCellsInReadingOrder() {
        let source = #"""
        **가상 캠프**
        | 지역 | 운영 |
        | :--- | ---: |
        | 산길 | [일정](https://example.test/hidden-target) |
        | 숲길 | `오전\|오후` |
        """#
        let parsed = MarkdownInlineParser.compact(source, allowsLinks: false)
        XCTAssertEqual(text(parsed), "가상 캠프 지역 운영 산길 일정 숲길 오전|오후")
        XCTAssertTrue(parsed.runs.allSatisfy { $0.link == nil })
    }

    func testHardBreakMarkersRenderOneBreak() {
        XCTAssertEqual(MarkdownBlockParser.parse("a  \nb"), [.paragraph("a\nb")])
        XCTAssertEqual(MarkdownBlockParser.parse("a\\\nb"), [.paragraph("a\nb")])
        XCTAssertEqual(MarkdownBlockParser.parse("a\\\\\nb"), [.paragraph("a\\\\\nb")])
        XCTAssertEqual(text(MarkdownInlineParser.parse("a\\\\\nb")), "a\\\nb")
        for source in ["a  \nb", "a\\\nb"] {
            let parsed = MarkdownBlockParser.parse(source)
            guard case .paragraph(let paragraph) = parsed.first else { return XCTFail() }
            XCTAssertEqual(text(MarkdownInlineParser.parse(paragraph)), "a\nb")
        }
    }

    func testOtherBlocksAndCompactPreviewsAreUnchanged() {
        XCTAssertEqual(MarkdownBlockParser.parse("Intro\nsecond\n- item\n> quote\n> more\n```\ncode\n```\n# Heading"), [
            .paragraph("Intro\nsecond"), .bullets(["item"]), .quote("quote\nmore"),
            .code(language: nil, code: "code"), .heading(1, "Heading")
        ])
        XCTAssertEqual(text(MarkdownInlineParser.compact("Hi Rowan,\nThanks.\n\nBest,\nAvery")), "Hi Rowan, Thanks. Best, Avery")
    }

    func testLeadingParagraphSplitIsLossless() {
        let source = "First line\nsecond line\n\n- item\n\nAfter"
        let lead = try! XCTUnwrap(MarkdownBlockParser.leadingParagraph(source))
        XCTAssertEqual(lead.paragraph, "First line\nsecond line")
        XCTAssertEqual(lead.remainder, "\n- item\n\nAfter")
        XCTAssertEqual([.paragraph(lead.paragraph)] + MarkdownBlockParser.parse(lead.remainder), MarkdownBlockParser.parse(source))
        XCTAssertEqual(MarkdownBlockParser.leadingParagraph("Only title\nwrapped")?.remainder, "")
        XCTAssertNil(MarkdownBlockParser.leadingParagraph("# Heading\nbody"))
        XCTAssertEqual(MarkdownBlockParser.leadingParagraph("Title\n- item")?.remainder, "- item")
    }

    func testStreamingPrefixesHaveNoInsertedTokens() {
        let source = "**\"가상 기록\"**는 `**코드.**은`과 \\(a_b * c\\)를 담아요."
        for count in 0...source.count {
            let prefix = String(source.prefix(count))
            XCTAssertFalse(text(MarkdownInlineParser.parse(prefix)).contains("<!--arca-markdown-boundary"))
            XCTAssertFalse(text(MarkdownInlineParser.parse(prefix)).contains("\u{2009}"))
            _ = MarkdownBlockParser.parse(prefix)
        }
    }
}
