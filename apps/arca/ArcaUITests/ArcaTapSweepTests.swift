#if DEBUG && targetEnvironment(simulator)
import XCTest

/// Exercises the real tab, sheet and route controls without account or network access.
final class ArcaTapSweepTests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-arcaUITestFixture", "-arcaFixtureReplyNotice", "-appLanguage", "english",
                               "-arca.actionButtonCard.dismissed", "NO", "-arca.shortcutSetup.done", "NO"]
        app.launch()
    }

    private func tap(_ element: XCUIElement) {
        XCTAssertTrue(element.waitForExistence(timeout: 8))
        XCTAssertTrue(element.isHittable)
        element.tap()
    }

    func testEmptyChatOpensEnglishActionButtonGuide() {
        tap(app.buttons["action-button-setup"])
        XCTAssertTrue(app.staticTexts["Call Arca with the Action Button"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Get the shortcut"].exists)
        XCTAssertTrue(app.buttons["Open Settings"].exists)
        let voiceOverGuide = app.descendants(matching: .any).matching(
            NSPredicate(format: "label CONTAINS %@", "Swipe to Shortcut, then tap Choose a Shortcut")).firstMatch
        XCTAssertTrue(voiceOverGuide.exists)
    }

    func testRepliesNoticeOpensActions() {
        let bell = app.buttons["notices-button"]
        XCTAssertTrue(bell.waitForExistence(timeout: 8))
        XCTAssertTrue(bell.isHittable)
        XCTAssertGreaterThanOrEqual(bell.frame.width, 44)
        XCTAssertGreaterThanOrEqual(bell.frame.height, 44)
        bell.tap()

        let notifications = app.navigationBars["Notifications"]
        XCTAssertTrue(notifications.waitForExistence(timeout: 5))
        tap(app.buttons["notice-replies"])
        XCTAssertTrue(app.buttons["Add a task"].waitForExistence(timeout: 5))
        XCTAssertFalse(notifications.exists)
        XCTAssertTrue(app.staticTexts["Email · Juniper"].exists)
    }

    func testLibraryRecorderAndBack() {
        tap(app.buttons["tab-library"])
        let mic = app.buttons["New Recording"]
        let ready = app.staticTexts["Ready to record"]
        let back = app.buttons["Back"]

        tap(mic)
        XCTAssertTrue(ready.waitForExistence(timeout: 5))
        tap(back)
        XCTAssertTrue(mic.waitForExistence(timeout: 5))
        XCTAssertFalse(ready.exists)

        tap(mic)
        XCTAssertTrue(ready.waitForExistence(timeout: 5))
        tap(back)
        XCTAssertTrue(mic.waitForExistence(timeout: 5))
        XCTAssertFalse(ready.exists)
    }

    func testProfileAndActionsTabsReturnToChat() {
        tap(app.buttons["tab-profile"])
        XCTAssertTrue(app.buttons["Edit"].waitForExistence(timeout: 5))
        tap(app.buttons["tab-actions"])
        tap(app.buttons["Add a task"])
        XCTAssertTrue(app.textFields["Add a to-do"].waitForExistence(timeout: 5))
        tap(app.buttons["Close"])
        tap(app.buttons["tab-chat"])
        XCTAssertTrue(app.buttons["Conversations"].waitForExistence(timeout: 5))
    }
}

final class ArcaLibrarySearchUITests: XCTestCase {
    func testSummaryMatchAndClearingSearch() {
        let app = XCUIApplication()
        app.launchArguments = ["-arcaUITestFixture", "-appLanguage", "english", "-arcaLibraryPreview", "list"]
        app.launch()
        app.buttons["tab-library"].tap()
        let recording = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Investor call")).firstMatch
        XCTAssertTrue(recording.waitForExistence(timeout: 8))
        app.buttons["Search recordings"].tap()
        let field = app.textFields["Search recordings"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("Friday") // Found in the summary, not the title.
        XCTAssertTrue(recording.waitForExistence(timeout: 5))
        field.typeText("xyz")
        XCTAssertTrue(app.staticTexts["No matching recordings"].waitForExistence(timeout: 5))
        XCTAssertFalse(recording.exists)
        app.buttons["Clear search"].tap()
        XCTAssertTrue(recording.waitForExistence(timeout: 5))
        field.typeText("Friday")
        XCTAssertTrue(recording.waitForExistence(timeout: 5))
    }
}
#endif
