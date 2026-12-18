import XCTest

final class NoteMarkdownTests: XCTestCase {
    private func run(_ edit: NoteMarkdown.Edit?, on text: String) -> (String, Int)? {
        guard let edit else { return nil }
        return (NoteMarkdown.applying(edit, to: text), edit.caret)
    }

    func testLinesAreClassifiedByTheirMarkers() {
        XCTAssertEqual(NoteMarkdown.classify("# Title"), .heading(1))
        XCTAssertEqual(NoteMarkdown.classify("### Small"), .heading(3))
        XCTAssertEqual(NoteMarkdown.classify("#hashtag"), .plain)
        XCTAssertEqual(NoteMarkdown.classify("- item"), .bullet)
        XCTAssertEqual(NoteMarkdown.classify("  * nested"), .bullet)
        XCTAssertEqual(NoteMarkdown.classify("12. twelfth"), .numbered(12))
        XCTAssertEqual(NoteMarkdown.classify("- [ ] buy milk"), .todo(done: false))
        XCTAssertEqual(NoteMarkdown.classify("- [x] done"), .todo(done: true))
        XCTAssertEqual(NoteMarkdown.classify("> quote"), .quote)
        XCTAssertEqual(NoteMarkdown.classify("```swift"), .fence)
        XCTAssertEqual(NoteMarkdown.classify("---"), .divider)
        XCTAssertEqual(NoteMarkdown.classify("2026. 12. 4"), .plain)
    }

    func testTitleIsTheFirstLineThatSaysSomethingLikeTheMac() {
        XCTAssertEqual(NoteMarkdown.title("\n\n## **주간** 장보기\n- 우유"), "주간 장보기")
        XCTAssertEqual(NoteMarkdown.title("- [ ] 견적 보내기"), "견적 보내기")
        XCTAssertEqual(NoteMarkdown.title("```\ncode\n```"), "code")
        XCTAssertEqual(NoteMarkdown.title(""), "")
        XCTAssertEqual(NoteMarkdown.preview("# Title\n- one\n- [ ] two"), "one two")
    }

    func testReturnContinuesListsAndAnEmptyItemEndsThem() {
        let bullet = "- milk"
        XCTAssertEqual(run(NoteMarkdown.newline(in: bullet, at: 6), on: bullet)?.0, "- milk\n- ")
        let numbered = "1. one"
        XCTAssertEqual(run(NoteMarkdown.newline(in: numbered, at: 6), on: numbered)?.0, "1. one\n2. ")
        let todo = "- [x] done"
        let next = run(NoteMarkdown.newline(in: todo, at: 10), on: todo)
        XCTAssertEqual(next?.0, "- [x] done\n- [ ] ", "a new to-do starts unchecked")
        XCTAssertEqual(next?.1, 17)
        let quote = "> said"
        XCTAssertEqual(run(NoteMarkdown.newline(in: quote, at: 6), on: quote)?.0, "> said\n> ")
        let nested = "  - inner"
        XCTAssertEqual(run(NoteMarkdown.newline(in: nested, at: 9), on: nested)?.0, "  - inner\n  - ")
        let empty = "- one\n- "
        let ended = run(NoteMarkdown.newline(in: empty, at: 8), on: empty)
        XCTAssertEqual(ended?.0, "- one\n", "an empty item drops its marker")
        XCTAssertEqual(ended?.1, 6)
        XCTAssertNil(NoteMarkdown.newline(in: "plain", at: 5))
        XCTAssertNil(NoteMarkdown.newline(in: "# Heading", at: 9), "a heading takes a plain newline")
    }

    func testNotionShortcutsTurnBracketsIntoToDos() {
        XCTAssertEqual(run(NoteMarkdown.shortcut(in: "[] ", caret: 3), on: "[] ")?.0, "- [ ] ")
        XCTAssertEqual(run(NoteMarkdown.shortcut(in: "a\n[x] ", caret: 6), on: "a\n[x] ")?.0, "a\n- [x] ")
        XCTAssertNil(NoteMarkdown.shortcut(in: "see [] ", caret: 7), "only at the start of a line")
    }

    func testSlashOpensTheMenuOnlyAtALineStartOrAfterASpace() {
        XCTAssertTrue(NoteMarkdown.opensSlashMenu(in: "/", caret: 1))
        XCTAssertTrue(NoteMarkdown.opensSlashMenu(in: "a\n/", caret: 3))
        XCTAssertTrue(NoteMarkdown.opensSlashMenu(in: "hi /", caret: 4))
        XCTAssertFalse(NoteMarkdown.opensSlashMenu(in: "and/or", caret: 4))
    }

    func testTappingABoxTogglesOnlyThatToDo() {
        let text = "# List\n- [ ] milk\n- [x] eggs"
        XCTAssertEqual(run(NoteMarkdown.toggleTodo(in: text, at: 7), on: text)?.0, "# List\n- [x] milk\n- [x] eggs")
        XCTAssertEqual(run(NoteMarkdown.toggleTodo(in: text, at: 18), on: text)?.0, "# List\n- [ ] milk\n- [ ] eggs")
        XCTAssertNil(NoteMarkdown.toggleTodo(in: text, at: 2), "a heading has no box")
    }

    func testBlocksRestyleTheLineAndKeepItsWords() {
        let text = "intro\n- groceries"
        let caret = 10
        XCTAssertEqual(run(NoteMarkdown.apply(.h2, to: text, caret: caret), on: text)?.0, "intro\n## groceries")
        XCTAssertEqual(run(NoteMarkdown.apply(.todo, to: text, caret: caret), on: text)?.0, "intro\n- [ ] groceries")
        XCTAssertEqual(run(NoteMarkdown.apply(.text, to: text, caret: caret), on: text)?.0, "intro\ngroceries")
        let empty = "a\n"
        let code = NoteMarkdown.apply(.code, to: empty, caret: 2)
        XCTAssertEqual(NoteMarkdown.applying(code, to: empty), "a\n```\n\n```")
        XCTAssertEqual(code.caret, 6, "the caret lands inside the fence")
        let toggle = NoteMarkdown.applying(NoteMarkdown.apply(.toggle, to: "Details", caret: 3), to: "Details")
        XCTAssertTrue(toggle.hasPrefix("<details>\n<summary>Details</summary>"), "the Mac's toggle markdown")
        XCTAssertTrue(toggle.hasSuffix("</details>"))
        let table = NoteMarkdown.applying(NoteMarkdown.apply(.table, to: "", caret: 0), to: "")
        XCTAssertTrue(table.contains("| --- | --- |"))
        XCTAssertEqual(NoteMarkdown.applying(NoteMarkdown.apply(.divider, to: "", caret: 0), to: ""), "---\n")
    }

    func testBlankNotesAreRecognized() {
        XCTAssertTrue(NoteMarkdown.isBlank(""))
        XCTAssertTrue(NoteMarkdown.isBlank("# \n- [ ] \n\n"))
        XCTAssertFalse(NoteMarkdown.isBlank("- [ ] milk"))
    }

    func testConflictCopyKeepsTheTextAndMarksItsTitle() {
        let copy = NoteMarkdown.conflictCopy("# 장보기\n- 우유")
        XCTAssertTrue(copy.hasPrefix("# "), "still a heading")
        XCTAssertTrue(copy.contains("장보기"))
        XCTAssertTrue(copy.hasSuffix("\n- 우유"))
        XCTAssertNotEqual(NoteMarkdown.title(copy), "장보기")
    }
}
