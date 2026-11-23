#if DEBUG && targetEnvironment(simulator)
import XCTest

/// Exercises the real tab, sheet and route controls without account or network access.
final class ArcaTapSweepTests: XCTestCase {
    private static let macOnlyRecordingMarkers = ["System Settings", "시스템 설정", "BlackHole"]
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

    private func assertBuiltInMicrophoneGuidance(_ message: String, line: UInt = #line) {
        let text = message.lowercased()
        XCTAssertTrue(text.contains("disconnect") && text.contains("built-in microphone")
                      && (text.contains("earphones") || text.contains("bluetooth")), message, line: line)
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

    func testLibraryAndDetailsUseIPhoneSilentRecordingGuidance() {
        app.terminate()
        app.launchArguments += ["-arcaLibraryPreview", "warnings"]
        app.launch()
        tap(app.buttons["tab-library"])

        let guidance = app.staticTexts["library-silent-recording-guidance"]
        XCTAssertTrue(guidance.waitForExistence(timeout: 5))
        if !guidance.isHittable { app.scrollViews.firstMatch.swipeUp() }
        let libraryText = guidance.label
        let libraryScreenshot = XCTAttachment(screenshot: app.screenshot())
        libraryScreenshot.name = "Library silence notice"
        libraryScreenshot.lifetime = .keepAlways
        add(libraryScreenshot)

        let silentRow = app.buttons.containing(.staticText, identifier: "Fictional silent recording").firstMatch
        if !silentRow.isHittable { app.scrollViews.firstMatch.swipeUp() }
        tap(silentRow)
        let processingError = app.staticTexts["session-processing-error"]
        XCTAssertTrue(processingError.waitForExistence(timeout: 5))
        let detailText = processingError.label
        let detailScreenshot = XCTAttachment(screenshot: app.screenshot())
        detailScreenshot.name = "Silent recording detail"
        detailScreenshot.lifetime = .keepAlways
        add(detailScreenshot)

        tap(app.buttons["Back"])
        let recoverableRow = app.buttons.containing(.staticText, identifier: "Fictional recoverable recording").firstMatch
        if !recoverableRow.isHittable { app.scrollViews.firstMatch.swipeUp() }
        tap(recoverableRow)
        XCTAssertTrue(processingError.waitForExistence(timeout: 5))
        XCTAssertEqual(processingError.label, "Fictional unrelated processing error.")

        // Gather both surfaces before asserting so the result records each one even on the old build.
        let texts = "Library: \(libraryText)\nDetail: \(detailText)"
        XCTAssertEqual(detailText, libraryText)
        XCTAssertTrue([libraryText, detailText].allSatisfy { text in
            !text.isEmpty && !Self.macOnlyRecordingMarkers.contains(where: text.contains)
        }, texts)
        assertBuiltInMicrophoneGuidance(libraryText)
    }

    func testLiveNoInputOffersIPhoneMicrophoneSteps() {
        app.terminate()
        app.launchArguments += ["-arcaLibraryPreview", "recording-no-input"]
        app.launch()
        tap(app.buttons["tab-library"])

        let banner = app.staticTexts["recording-capture-health-message"]
        XCTAssertTrue(banner.waitForExistence(timeout: 5))
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "Live recording no-input banner"
        screenshot.lifetime = .keepAlways
        add(screenshot)
        let message = banner.label
        XCTAssertFalse(message.isEmpty)
        XCTAssertFalse(Self.macOnlyRecordingMarkers.contains(where: message.contains), message)
        assertBuiltInMicrophoneGuidance(message)
    }

    func testMicrophonePermissionAlertNamesIPhoneSettings() {
        app.terminate()
        app.launchArguments += ["-arcaFixtureMicrophoneDenied"]
        app.launch()
        tap(app.buttons["tab-library"])
        tap(app.buttons["New Recording"])
        tap(app.buttons["Record"])

        let alert = app.alerts.firstMatch
        XCTAssertTrue(alert.waitForExistence(timeout: 5))
        let body = alert.staticTexts.element(boundBy: 1)
        XCTAssertTrue(body.exists)
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "Microphone permission alert"
        screenshot.lifetime = .keepAlways
        add(screenshot)
        let message = body.label
        XCTAssertTrue(message.contains("Settings"), message)
        XCTAssertFalse(Self.macOnlyRecordingMarkers.contains(where: message.contains), message)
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
