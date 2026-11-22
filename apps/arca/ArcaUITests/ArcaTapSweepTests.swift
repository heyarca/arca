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
        tap(mic)
        XCTAssertTrue(app.staticTexts["Ready to record"].waitForExistence(timeout: 5))
        tap(app.buttons["Back"])
        XCTAssertTrue(mic.waitForExistence(timeout: 5))
        XCTAssertFalse(app.staticTexts["Ready to record"].exists)
    }

    func testLibraryAndDetailsUseIPhoneSilentRecordingGuidance() {
        app.terminate()
        app.launchArguments += ["-arcaLibraryPreview", "warnings-search", "-arcaLibrarySearch", "recording"]
        app.launch()
        tap(app.buttons["tab-library"])

        let noSound = app.staticTexts["1 recording has no sound"]
        XCTAssertTrue(noSound.waitForExistence(timeout: 5))
        tap(app.keyboards.buttons["Search"])
        let guidance = app.staticTexts.containing(NSPredicate(format: "label BEGINSWITH %@", "No sound reached this recording")).firstMatch
        XCTAssertTrue(guidance.exists)
        let libraryText = guidance.label
        let libraryScreenshot = XCTAttachment(screenshot: app.screenshot())
        libraryScreenshot.name = "Library silence notice"
        libraryScreenshot.lifetime = .keepAlways
        add(libraryScreenshot)

        let silentRow = app.buttons.containing(.staticText, identifier: "Fictional silent recording").firstMatch
        tap(silentRow)
        XCTAssertTrue(guidance.waitForExistence(timeout: 5))
        let detailText = guidance.label
        let detailScreenshot = XCTAttachment(screenshot: app.screenshot())
        detailScreenshot.name = "Silent recording detail"
        detailScreenshot.lifetime = .keepAlways
        add(detailScreenshot)

        tap(app.buttons["Back"])
        tap(app.buttons.containing(.staticText, identifier: "Fictional recoverable recording").firstMatch)
        XCTAssertTrue(app.staticTexts["Fictional unrelated processing error."].waitForExistence(timeout: 5))

        // Gather both surfaces before asserting so the result records each one even on the old build.
        let texts = "Library: \(libraryText)\nDetail: \(detailText)"
        XCTAssertTrue([libraryText, detailText].allSatisfy {
            $0.contains("microphone permission for Arca") && $0.contains("short test recording")
                && !$0.contains("System Settings") && !$0.contains("BlackHole")
        }, texts)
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
#endif
