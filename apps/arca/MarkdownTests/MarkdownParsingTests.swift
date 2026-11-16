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
