#if DEBUG && targetEnvironment(simulator)
import XCTest

/// The launch place and the phone notes, on a fresh simulator with invented notes
/// (`-arcaNotesFixture`). Screenshots land in `TEST_RUNNER_NOTES_SHOTS` when set.
final class PhoneNotesUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-onboarded", "YES", "-arcaNotesFixture", "-arca.actionButtonCard.dismissed", "YES"]
    }

    private func shot(_ name: String) {
        let png = XCUIScreen.main.screenshot().pngRepresentation
        let attachment = XCTAttachment(data: png, uniformTypeIdentifier: "public.png")
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
        if let dir = ProcessInfo.processInfo.environment["NOTES_SHOTS"] {
            try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
            try? png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name + ".png"))
        }
    }

    /// Light or dark comes from the simulator (`simctl ui <id> appearance`), named in the shots.
    private var scheme: String { ProcessInfo.processInfo.environment["NOTES_SCHEME"] ?? "light" }

    private func walkThrough() {
        // First launch: Chat, on the main chat. An empty saved spot reads as never launched.
        let base = app.launchArguments
        app.launchArguments = base + ["-arcaFreshLaunch"]
        app.launch()
        let empty = app.staticTexts["무엇이든 물어보세요"].waitForExistence(timeout: 20)
        if !empty { shot("fail-first-launch-\(scheme)") }
        XCTAssertTrue(empty, "the main chat's empty state")
        sleep(1)
        shot("1-first-launch-main-chat-\(scheme)")

        // Memory → 메모.
        app.buttons["tab-library"].tap()
        let notesTab = app.buttons["메모"]
        XCTAssertTrue(notesTab.waitForExistence(timeout: 8))
        notesTab.tap()
        XCTAssertTrue(app.buttons["notes-new"].waitForExistence(timeout: 8))
        sleep(1)
        shot("2-memory-notes-list-\(scheme)")

        // A checklist note; tap its first open box.
        app.buttons.matching(identifier: "note-row").firstMatch.tap()
        let editor = app.textViews["note-editor"]
        XCTAssertTrue(editor.waitForExistence(timeout: 8))
        XCTAssertTrue((editor.value as? String)?.contains("- [ ] 달걀 한 판") == true)
        sleep(1)
        shot("3-checklist-note-\(scheme)")

        // New note: blank, keyboard up, `/` opens the block menu.
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.buttons["notes-new"].tap()
        XCTAssertTrue(editor.waitForExistence(timeout: 8))
        // The simulator's first-run keyboard tip.
        let tip = app.buttons["Continue"]
        if tip.waitForExistence(timeout: 2) { tip.tap() }
        editor.typeText("오늘 할 일\n/")
        XCTAssertTrue(app.buttons["note-slash-todo"].waitForExistence(timeout: 5), "the slash menu")
        sleep(1)
        shot("4-editor-slash-menu-\(scheme)")
        app.buttons["note-slash-todo"].tap()
        editor.typeText("견적 보내기")
        XCTAssertTrue((editor.value as? String)?.contains("- [ ] 견적 보내기") == true, "the slash pick made a to-do")
        shot("5-editor-new-todo-\(scheme)")

        // Leave on Memory; the next cold launch comes back here, not to Chat.
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.terminate()
        app.launchArguments = base
        app.launch()
        let restored = app.buttons["notes-new"].waitForExistence(timeout: 20)
        if !restored { shot("fail-relaunch-\(scheme)") }
        XCTAssertTrue(restored, "relaunch restores Memory → 메모")
        sleep(1)
        shot("6-relaunch-restores-memory-\(scheme)")
        // The next test opens Memory where this one leaves it.
        app.buttons["녹음"].tap()
        app.terminate()
    }

    func testLaunchAndNotes() { walkThrough() }
}
#endif
