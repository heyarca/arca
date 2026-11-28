# Markdown spike: sanitized structural mismatches

Snapshot: `553394c8` source; 2026-11-27 KST. See the [method and commands](../../markdown.md#replication-appendix). This file contains no fixture bodies, recorded chats or raw logs.

Keys: **D** micromark/mdast; **R** remark/GFM; **I** markdown-it; **M** markdown-rs; **C** Comrak; **P** pulldown-cmark. “All” means all six. Case IDs are positions in the scratch JSON output, not XCTest IDs. Swift references are `apps/arca/MarkdownTests/MarkdownParsingTests.swift` call-site lines at the snapshot. An input can have multiple calls.

At least one configuration differs in **30 of 184 XCTest (method, source) cases** and **2 of 8 adversarial cases**: **32 of 192 cases** from **31 distinct source strings**. Rows 90 and 180 share a source string. To reproduce **31 = 32 − 1**, run [`compare.mjs`](compare.mjs) using the [replication commands](../../markdown.md#verbatim-queries): its `mismatches` output groups the differing cases by exact source string and reports `duplicateSourceCaseIds: [[90, 180]]` without printing the source text. The classifications count **cases**, not distinct findings or defects: 25 Swift-intentional, 4 candidate-difference, 3 Swift-bug cases.

| ID | Fixture / call-site line | Different candidates | Classification | Structural difference or interpretation |
| ---: | --- | --- | --- | --- |
| 22 | testCompactTablesProjectVisibleCellsInReadingOrder `:577` | All | Swift-intentional | Standalone bold becomes H3 immediately before a table. |
| 23 | testDeepListsKeepOverflowSourceLiteral `:359,367` | All | Swift-intentional | Six rendered list levels; remaining source stays visible. |
| 24 | testDisplayMathBypassesBlockGrammar `:156` | All | Swift-intentional | Bracketed display math protects list and underline syntax. |
| 25 | testDisplayMathBypassesBlockGrammar `:156` | All | Swift-intentional | Dollar-delimited display math protects a bullet marker. |
| 26 | testDisplayMathBypassesBlockGrammar `:156` | All | Swift-intentional | Display math can begin on the same line as the opener. |
| 27 | testDisplayMathBypassesBlockGrammar `:156` | All | Swift-intentional | Bracketed display math can begin on the same line as the opener. |
| 28 | testDisplayMathBypassesBlockGrammar `:156` | All | Swift-intentional | Open bracketed display math remains literal during a stream. |
| 52 | testListRelativeIndentProtectsCodeAndLiteralBoundaries `:319,323` | All | Swift-intentional | A nested math block stays literal; outdented prose starts a new block. |
| 65 | testMathPreservesSurroundingEmphasisAndLinkContext `:399` | All | Swift-intentional | Block probe promotes bold-only text around dollar math to H3; the original test uses inline parsing. |
| 67 | testMathPreservesSurroundingEmphasisAndLinkContext `:399` | All | Swift-intentional | Same bold-only block rule around parenthesized math; original test is inline. |
| 70 | testMathSourceIsPreservedWithoutTypesetting `:68` | All | Swift-intentional | Bracket-based display math is a literal block. |
| 71 | testMathSourceIsPreservedWithoutTypesetting `:68` | All | Swift-intentional | Dollar-based display math is a literal block. |
| 75 | testMathSourceIsPreservedWithoutTypesetting `:68` | All | Swift-intentional | Unclosed double-dollar display math stays literal. |
| 78 | testNestedBlocksKeepTableAndOuterSetextBoundaries `:382` | All | Swift-intentional | The outdented Setext block is separate from the list and nested table. |
| 79 | testNestedListsAndIndentedContinuationKeepReadingOrder `:290,293` | All | Swift-intentional | Relative list content columns establish the nested ordered task and parent continuation. |
| 80 | testNestedRowsUseTheRelativeContentColumn `:332` | All | Swift-intentional | Relative tab columns establish an ordered grandchild and a parent continuation. |
| 85 | testNormalizationDoesNotMutateLinkDestinationsOrHTML `:61` | All | Candidate-difference | GFM consumes the document reference definition; Swift’s block parser emits it as a paragraph. Adopt document-wide reference resolution for the standard profile. |
| 90 | testOrderedTaskListKeepsNumbersStateAndFormatting `:274` | All | Swift-bug | The block probe mistakes an escaped task-like opening for display math; the original test asserts the marker is not a task. Avoid swallowing later blocks. |
| 97 | testOrdinaryEmphasisKeepsFoundationBehavior `:21` | All | Swift-intentional | Legacy bold-heading recognition also triggers on triple delimiters in the block probe; original assertion is inline. Explicitly decide the exact compatibility matcher. |
| 100 | testParagraphAndLegacyBoldHeading `:82` | All | Swift-intentional | Standalone legacy bold label becomes an H3. |
| 106 | testRaggedAndStreamingRowsPreserveStableTableShape `:532` | C, P | Candidate-difference | A lone pipe after a valid table opens an incomplete row in Swift; Comrak and pulldown-cmark close the table and emit a paragraph. |
| 125 | testSetextUnderlineNeedsAnAdjacentParagraphOutsideVerbatimBlocks `:100` | All | Swift-intentional | Swift recognizes an indented code run after a paragraph without a blank line; do not inherit in the standard profile. |
| 126 | testSetextUnderlineNeedsAnAdjacentParagraphOutsideVerbatimBlocks `:102` | All | Swift-intentional | Swift starts a new prose block on an outdented list continuation. |
| 127 | testSetextUnderlineNeedsAnAdjacentParagraphOutsideVerbatimBlocks `:104` | All | Swift-intentional | A following display math block stays literal rather than containing a Setext heading. |
| 129 | testStreamedListFenceDoesNotCaptureAnOutsideBlock `:349,354` | I | Candidate-difference | markdown-it task plugin does not mark the continued empty-first-line list item as unchecked; the outer heading and fence shape agree. |
| 131 | testStreamingPrefixesHaveNoInsertedTokens `:617,618,619` | All | Swift-intentional | A single unfinished list marker is text rather than an empty item. |
| 141 | testStreamingPrefixesHaveNoInsertedTokens `:617,618,619` | All | Swift-intentional | A temporarily complete bold-only prefix reparses as H3 in the block route. |
| 175 | testTablesKeepAdjacentHeadersAndProseInOrder `:491,494` | All | Swift-intentional | Swift splits adjacent table headers and following prose without a blank line. |
| 176 | testTablesKeepAdjacentHeadersAndProseInOrder `:496,497` | All | Swift-intentional | Same boundary rule on the extracted remainder without the lead paragraph. |
| 180 | testTaskListItemsAreReadOnlyPresentationData `:258` | All | Swift-bug | The standalone block probe mistakes an escaped task-like marker for display math; original test uses only the task-marker helper. |
| 185 | adversarial/raw-script | D, R, M, C, P | Candidate-difference | HTML-enabled grammars return inert HTML syntax nodes; Swift emits paragraph source and markdown-it has HTML syntax disabled. Renderer must emit text, not HTML. |
| 188 | adversarial/crlf-setext | All | Swift-bug | CRLF suppresses Setext recognition and the paragraph break. Preserve source bytes but recognize normalized line endings. |

Agreement compares normalized **block** shape, not inline output or browser security. A parsed paragraph containing an unsafe destination can “agree” while retaining that destination. “Swift-intentional” identifies established grammar behavior (including prefix-only observations); the contract can scope or revise it explicitly. The CRLF ATX, list and fence payload examples in the native audit are content-level probes, not counted as additional mismatches here.
