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


    func testWarningsStayVisibleDuringUnmatchedSearchAndUpdateAfterRebuildAndDeletion() {
        let app = warningFixture("rebuild")
        let unmatched = app.staticTexts["No matching recordings"]
        XCTAssertTrue(unmatched.waitForExistence(timeout: 5))
        let recoverable = app.staticTexts["1 recording has no transcript. The audio is still here"]
        let silent = app.staticTexts["1 recording has no sound"]
        XCTAssertTrue(recoverable.waitForExistence(timeout: 5))
        XCTAssertTrue(silent.waitForExistence(timeout: 5))
        let minutes = app.staticTexts.containing(NSPredicate(format: "label BEGINSWITH %@", "About 1 min of audio")).firstMatch
        XCTAssertTrue(minutes.exists)

        let search = app.textFields["Search recordings"]
        search.typeText("x")
        XCTAssertTrue(unmatched.exists)
        XCTAssertTrue(recoverable.exists)
        XCTAssertTrue(app.staticTexts["library-silent-recording-guidance"].exists)
        XCTAssertTrue(silent.exists)

        app.buttons["fixture-finish-warning-rebuild"].tap()
        XCTAssertTrue(recoverable.waitForNonExistence(timeout: 5))
        XCTAssertTrue(silent.exists)

        app.buttons["Clear search"].tap()
        search.tap()
        search.typeText("silent")
        let recording = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Fictional silent recording")).firstMatch
        XCTAssertTrue(recording.waitForExistence(timeout: 5))
        recording.press(forDuration: 1)
        app.buttons["Delete"].tap()
        XCTAssertTrue(silent.waitForNonExistence(timeout: 5))
    }

    func testWarningRefreshesAfterAudioIsRemovedWhileInBackground() {
        let app = warningFixture("remove-audio")
        let silent = app.staticTexts["1 recording has no sound"]
        XCTAssertTrue(silent.waitForExistence(timeout: 5))

        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5))
        app.activate()
        XCTAssertTrue(silent.waitForNonExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["1 recording has no transcript. The audio is still here"].exists)
        XCTAssertTrue(app.staticTexts["No matching recordings"].exists)
    }

    func testWarningChangesAfterSelectingCloudEngineInProfile() {
        let app = warningFixture("engine")
        defer {
            app.terminate()
            app.launch() // The fixture clears its preference again before launch.
            app.terminate()
        }
        let free = app.buttons["Rebuild all for free"]
        XCTAssertTrue(free.waitForExistence(timeout: 5))
        let localMessage = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "Free, works offline")).firstMatch
        let cloudMessage = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "goes to the cloud")).firstMatch
        XCTAssertTrue(localMessage.exists)

        app.textFields["Search recordings"].typeText("\n")
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
        app.buttons["tab-profile"].tap()
        let voice = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Your voice")).firstMatch
        for _ in 0..<6 where !voice.isHittable { app.swipeUp() }
        XCTAssertTrue(voice.isHittable)
        voice.tap()
        let picker = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Transcription engine")).firstMatch
        XCTAssertTrue(picker.waitForExistence(timeout: 5))
        picker.tap()
        let cloud = app.buttons["Cloud (more accurate)"]
        XCTAssertTrue(cloud.waitForExistence(timeout: 5))
        cloud.tap()
        let selectedCloud = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Cloud (more accurate)")).firstMatch
        XCTAssertTrue(selectedCloud.exists)

        app.buttons["tab-library"].tap()
        XCTAssertTrue(app.buttons["Rebuild all"].waitForExistence(timeout: 5))
        XCTAssertTrue(cloudMessage.exists)
        XCTAssertFalse(free.exists)
        XCTAssertFalse(localMessage.exists)

        let silent = app.staticTexts["1 recording has no sound"]
        XCTAssertTrue(silent.exists)
        app.buttons["Clear search"].tap()
        let search = app.textFields["Search recordings"]
        search.tap()
        search.typeText("recoverable")
        let recording = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Fictional recoverable recording")).firstMatch
        XCTAssertTrue(recording.waitForExistence(timeout: 5))
        // The fixture removes the other recording's audio without changing its model.
        recording.tap()
        let back = app.buttons["Back"]
        XCTAssertTrue(back.waitForExistence(timeout: 5))
        back.tap()
        XCTAssertTrue(cloudMessage.waitForExistence(timeout: 5))
        XCTAssertTrue(silent.waitForNonExistence(timeout: 5))
    }

    private func warningFixture(_ mode: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-arcaUITestFixture", "-appLanguage", "english", "-arcaLibraryPreview", "warnings-search",
                               "-arcaLibraryWarningFixture", mode]
        app.launch()
        app.buttons["tab-library"].tap()
        return app
    }
}
#endif
