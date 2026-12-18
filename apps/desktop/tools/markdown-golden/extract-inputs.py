"""Capture byte-exact Markdown inputs from the Swift tests and audit evidence."""

import json
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

DESKTOP = Path(__file__).resolve().parents[2]
REPO = DESKTOP.parent.parent
TEST = REPO / "apps/mobile/MarkdownTests/MarkdownParsingTests.swift"
PARSER = REPO / "apps/mobile/ArcaVoice/Features/Shared/MarkdownParsing.swift"
EVIDENCE = REPO / "docs/rust-rewrite/evidence/markdown"
FIXTURES = DESKTOP / "fixtures/markdown"
CATEGORIES = {
    "inline/stream": """
        KoreanPunctuationBoundary OrdinaryEmphasisKeepsFoundationBehavior
        CodeAndEscapesAreNotRepaired AuthoredWhitespaceIsPreservedAndInsertedBoundaryNeverLeaks
        AuthorHTMLRemainsInertAndBoundaryNeverLeaks OnlySafeLinksAndNoRemoteImageAttributes
        NormalizationDoesNotMutateLinkDestinationsOrHTML LongOrdinaryTokensDoNotRescanEverySuffix
        StreamingPrefixesHaveNoInsertedTokens
    """,
    "headings/breaks": """
        HeadingsListsQuotesAndOrder ParagraphAndLegacyBoldHeading SetextHeadingsKeepInlineAndMultilineText
        SetextUnderlineNeedsAnAdjacentParagraphOutsideVerbatimBlocks SetextAndOneColumnPipeTableStayDistinct
        SetextHeadingDoesNotBreakLeadingParagraphSplit ParagraphsKeepAuthoredLineBreaks
        InlineMarkupSpansAuthoredLineBreaks HardBreakMarkersRenderOneBreak LeadingParagraphSplitIsLossless
    """,
    "code/math": """
        MathSourceIsPreservedWithoutTypesetting FenceLengthAndCodePayload IndentedCodeRetainsSourceWhitespace
        IncompleteFenceRetainsCode DisplayMathBypassesBlockGrammar MathPreservesSurroundingEmphasisAndLinkContext
        AdjacentMathCodeAndLiteralSourceRemainIntact
    """,
    "compact/search": """
        CompactPreviewUsesTheSameSafeGrammar SearchMatchesRenderedMarkdownInInputOrder
        SearchUsesLiveSummaryWhileAnUpdatedProjectionIsPending SearchDropsDeletedAndClosedSearchProjections
        EmptyAndTitleMatchedSearchDoNotReadSummary NoninteractiveInlineContentKeepsFormattingWithoutLinks
        OtherBlocksAndCompactPreviewsAreUnchanged
    """,
    "lists/tasks": """
        TaskListItemsAreReadOnlyPresentationData OrderedTaskListKeepsNumbersStateAndFormatting
        NestedListsAndIndentedContinuationKeepReadingOrder ListRelativeIndentProtectsCodeAndLiteralBoundaries
        NestedRowsUseTheRelativeContentColumn StreamedListFenceDoesNotCaptureAnOutsideBlock
        DeepListsKeepOverflowSourceLiteral NestedBlocksKeepTableAndOuterSetextBoundaries
        ListTasksStartAfterFullMarkerPadding
    """,
    "tables": """
        TablesKeepAdjacentHeadersAndProseInOrder TableCellsUseInlineFormattingAndOnlySafeLinks
        RaggedAndStreamingRowsPreserveStableTableShape AValidSeparatorAndStructuralPipesAreRequired
        TableSearchMatchesCellLabelsButNotMarkupOrDestinations CompactTablesProjectVisibleCellsInReadingOrder
    """,
}
ADVERSARIAL_CATEGORIES = {
    "raw-script": "inline/stream",
    "javascript-data": "inline/stream",
    "escaped-table-pipes": "tables",
    "crlf-setext": "headings/breaks",
    "nested-fences": "lists/tasks",
    "unfinished-table-delimiter": "tables",
    "unfinished-table-row": "tables",
    "protocol-relative-and-control": "inline/stream",
}
# LF counterparts for the native line-ending probes and the adversarial Setext case.
PROBES = {
    "paragraph": ("line\nline", "headings/breaks"),
    "heading-list": ("# H\n\n- a\n", "headings/breaks"),
    "setext": ("uno\n---\n", "headings/breaks"),
    "fence": ("```swift\na\n```\n", "code/math"),
    "table": ("| A |\n| --- |\n| B |\n", "tables"),
    "adversarial-setext": ("One\nTwo\n---\n\nAfter", "headings/breaks"),
}


def capture_inputs(methods):
    with tempfile.TemporaryDirectory(prefix="markdown-inputs-", dir=DESKTOP / "target") as directory:
        scratch = Path(directory)
        for name in ("Original", "Instrumented"):
            (scratch / name / "Tests").mkdir(parents=True)
        shutil.copyfile(TEST, scratch / "Original/Tests/MarkdownParsingTests.swift")
        shutil.copyfile(EVIDENCE / "adversarial.json", scratch / "adversarial.json")
        subprocess.run(["python3", EVIDENCE / "generate-swift.py"], cwd=scratch, check=True)
        main = scratch / "main.swift"
        calls = "\n".join(f"try suite.{name}()" if throws else f"suite.{name}()" for name, throws in methods)
        main.write_text(
            'let suite = MarkdownParsingTests()\n'
            + calls + "\ntry suite.testZZZWriteCapturedFixtures()\n", encoding="utf-8"
        )
        developer = subprocess.check_output(["xcode-select", "-p"], text=True).strip()
        platform = Path(developer) / "Platforms/MacOSX.platform/Developer"
        frameworks = platform / "Library/Frameworks"
        libraries = platform / "usr/lib"
        binary = scratch / "capture"
        subprocess.run([
            "swiftc", "-O", "-F", frameworks, "-I", libraries, "-L", libraries,
            "-Xlinker", "-rpath", "-Xlinker", frameworks, "-Xlinker", "-rpath", "-Xlinker", libraries,
            "-Xlinker", "-rpath", "-Xlinker", platform / "Library/PrivateFrameworks",
            PARSER, EVIDENCE / "Instrumented/Tests/Capture.swift",
            scratch / "Instrumented/Tests/MarkdownParsingTests.swift", main, "-o", binary,
        ], cwd=scratch, check=True)
        subprocess.run([binary], cwd=scratch, check=True)
        return json.loads((scratch / "swift-fixtures.json").read_bytes())


def slug(method):
    name = method.removeprefix("test")
    name = re.sub(r"([A-Z]+)([A-Z][a-z])", r"\1-\2", name)
    return re.sub(r"([a-z0-9])([A-Z])", r"\1-\2", name).lower()


def main():
    categories = {f"test{method}": group for group, names in CATEGORIES.items() for method in names.split()}
    methods = sorted(re.findall(r"^    func (test\w+)\(\)( throws)? \{", TEST.read_text(), re.MULTILINE))
    if set(dict(methods)) != set(categories):
        raise ValueError("Update the fixture category map to match the Swift tests")
    (DESKTOP / "target").mkdir(exist_ok=True)
    captured = capture_inputs(methods)
    rows, sources = [], {}
    inputs = FIXTURES / "inputs"
    inputs.mkdir(parents=True, exist_ok=True)

    def add(case_id, source, method, category, variant_of=None, lines=None, routes=None):
        raw = source.encode("utf-8")
        rows.append({
            "id": case_id, "source-test-method": method, "category": category,
            "duplicate-of": sources.get(raw), "crlf-variant-of": variant_of,
            **({"lines": lines, "routes": routes} if method else {}),
        })
        sources.setdefault(raw, case_id)
        (inputs / (case_id + ".md")).write_bytes(raw)

    test_number = 0
    for case in captured:
        method = case["test"]
        if method.startswith("adversarial/"):
            name = method.removeprefix("adversarial/")
            reference = "probe-adversarial-setext" if name == "crlf-setext" else None
            add(f"adv-{name}", case["source"], None, ADVERSARIAL_CATEGORIES[name], reference)
        else:
            test_number += 1
            add(f"t{test_number:03d}-{slug(method)}", case["source"], method, categories[method],
                lines=case["lines"], routes=case["routes"])
    for name, (source, category) in PROBES.items():
        case_id = f"probe-{name}"
        add(case_id, source, None, category)
        if name != "adversarial-setext":
            add(f"crlf-{name}", source.replace("\n", "\r\n"), None, category, case_id)
    manifest = json.dumps(rows, ensure_ascii=False, indent=2) + "\n"
    (FIXTURES / "manifest.json").write_text(manifest, encoding="utf-8")
    print(f"Captured {test_number} XCTest cases and wrote {len(rows)} inputs")


if __name__ == "__main__":
    main()
