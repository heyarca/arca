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

    func testSyncedRecordingOffersManualAudioDownload() {
        app.terminate()
        app.launchArguments = ["-arcaUITestFixture", "-arcaFixtureSyncedRecording", "-appLanguage", "english"]
        app.launch()

        tap(app.buttons["tab-library"])
        tap(app.staticTexts["Fictional synced audio meeting"])
        let play = app.buttons["Play"]
        XCTAssertTrue(play.waitForExistence(timeout: 8))
        XCTAssertFalse(play.isEnabled)

        let download = app.buttons.matching(identifier: "session-audio-download")
        let purged = app.staticTexts["Audio was deleted after the retention period"]
        XCTAssertTrue(download.firstMatch.waitForExistence(timeout: 5),
                      "Missing manual Download. Retention warning shown: \(purged.exists)")
        XCTAssertEqual(download.count, 1)
        XCTAssertTrue(download.firstMatch.isEnabled)
        XCTAssertTrue(app.staticTexts["Audio isn’t on this device"].exists)
        XCTAssertTrue(app.staticTexts["If the device that recorded this sent the audio, you can download it here."].exists)
        XCTAssertFalse(purged.exists)
        XCTAssertFalse(app.buttons["Pause"].exists)
        XCTAssertFalse(app.buttons["Send audio to your other devices"].exists)
    }

    @MainActor
    func testZeroByteRecordingOffersDownload() {
        app.terminate()
        app.launchArguments = ["-arcaUITestFixture", "-arcaFixtureZeroByteRecording", "-appLanguage", "english"]
        app.launch()

        tap(app.buttons["tab-library"])
        tap(app.staticTexts["Fictional incomplete audio meeting"])
        let play = app.buttons["Play"]
        XCTAssertTrue(play.waitForExistence(timeout: 8))

        let download = app.buttons["session-audio-download"]
        XCTAssertTrue(download.waitForExistence(timeout: 5),
                      "Missing manual Download for a zero-byte file. Play enabled: \(play.isEnabled)")
        XCTAssertTrue(download.isEnabled)
        XCTAssertFalse(play.isEnabled)
        XCTAssertFalse(app.buttons["Send audio to your other devices"].exists)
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
