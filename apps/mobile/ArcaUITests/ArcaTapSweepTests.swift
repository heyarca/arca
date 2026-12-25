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

    func testSyncedRecordingWithoutSyncOffersSetup() {
        app.terminate()
        app.launchArguments = ["-arcaUITestFixture", "-arcaFixtureSyncedRecording", "-appLanguage", "english"]
        app.launch()

        tap(app.buttons["tab-library"])
        tap(app.staticTexts["Fictional synced audio meeting"])
        tap(app.buttons["Transcript"])
        let play = app.buttons["Play"]
        XCTAssertTrue(play.waitForExistence(timeout: 8))
        XCTAssertFalse(play.isEnabled)

        let setup = app.buttons["recording.setupSync"]
        let purged = app.staticTexts["Audio was deleted after the retention period"]
        XCTAssertTrue(setup.waitForExistence(timeout: 5),
                      "Missing Sync setup. Retention warning shown: \(purged.exists)")
        XCTAssertTrue(setup.isEnabled)
        XCTAssertTrue(app.staticTexts["Audio isn’t on this device"].exists)
        XCTAssertFalse(app.buttons["session-audio-download"].exists)
        XCTAssertFalse(purged.exists)
        XCTAssertFalse(app.buttons["Pause"].exists)
        XCTAssertFalse(app.buttons["Send audio to your other devices"].exists)
    }

    @MainActor
    func testZeroByteRecordingWithoutSyncOffersSetup() {
        app.terminate()
        app.launchArguments = ["-arcaUITestFixture", "-arcaFixtureZeroByteRecording", "-appLanguage", "english"]
        app.launch()

        tap(app.buttons["tab-library"])
        tap(app.staticTexts["Fictional incomplete audio meeting"])
        tap(app.buttons["Transcript"])
        let play = app.buttons["Play"]
        XCTAssertTrue(play.waitForExistence(timeout: 8))

        let setup = app.buttons["recording.setupSync"]
        XCTAssertTrue(setup.waitForExistence(timeout: 5),
                      "Missing Sync setup for a zero-byte file. Play enabled: \(play.isEnabled)")
        XCTAssertTrue(setup.isEnabled)
        XCTAssertFalse(app.buttons["session-audio-download"].exists)
        XCTAssertFalse(play.isEnabled)
        XCTAssertFalse(app.buttons["Send audio to your other devices"].exists)
    }

    func testEmptyChatOpensEnglishActionButtonGuide() {
        tap(app.buttons["action-button-setup"])
        XCTAssertTrue(app.staticTexts["Record with the Action Button"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Open Settings"].exists)
        let guide = app.descendants(matching: .any).matching(
            NSPredicate(format: "label CONTAINS %@ AND label CONTAINS %@",
                        "Swipe to Shortcut, then tap Choose a Shortcut", "choose Arca Record")).firstMatch
        XCTAssertTrue(guide.exists)
        XCTAssertFalse(app.buttons["Get the shortcut"].exists)
        app.buttons["I’ve set it up"].tap()
        XCTAssertTrue(app.staticTexts["Record with the Action Button"].waitForNonExistence(timeout: 5))
        XCTAssertFalse(app.buttons["action-button-setup"].exists)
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

    func testConnectAndActionsTabsReturnToChat() {
        tap(app.buttons["tab-connect"])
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
    func testLargeLibraryOpensFirstPageAndFindsOldestRecording() {
        let app = XCUIApplication()
        app.launchArguments = ["-arcaUITestFixture", "-appLanguage", "english", "-arcaFixtureLargeLibrary"]
        app.launch()
        let memory = app.buttons["tab-library"]
        XCTAssertTrue(memory.waitForExistence(timeout: 8))
        let newest = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "#1999#")).firstMatch
        let clock = ContinuousClock.now
        memory.tap()
        XCTAssertTrue(newest.waitForExistence(timeout: 5))
        let measurement = XCTAttachment(string: "Memory tap to first recording in accessibility tree: \(clock.duration(to: .now))")
        measurement.lifetime = .keepAlways
        add(measurement)
        let oldest = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "#0#")).firstMatch
        XCTAssertFalse(oldest.exists)
        app.buttons["Search recordings"].tap()
        app.textFields["Search recordings"].typeText("#0#")
        XCTAssertTrue(oldest.waitForExistence(timeout: 5))
        oldest.tap()
        XCTAssertTrue(app.buttons["Back"].waitForExistence(timeout: 5))
    }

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

    func testWarningChangesAfterSelectingTheBestEngineInSettings() {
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
        // Settings: the drawer's profile row.
        app.buttons["tab-chat"].tap()
        app.buttons["Conversations"].tap()
        app.buttons["drawer-settings"].tap()
        let engine = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Note engine")).firstMatch
        for _ in 0..<6 where !engine.isHittable { app.swipeUp() }
        XCTAssertTrue(engine.isHittable)
        engine.tap()
        let best = app.buttons["note-engine-cloudDiarized"]
        XCTAssertTrue(best.waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["note-engine-localFree"].isSelected)
        best.tap()
        XCTAssertTrue(best.isSelected)
        XCTAssertFalse(app.buttons["note-engine-localFree"].isSelected)
        // Settings lies over the tabs.
        app.navigationBars.buttons.firstMatch.tap()
        let close = app.buttons["Close"]
        XCTAssertTrue(close.waitForExistence(timeout: 5))
        close.tap()
        XCTAssertTrue(close.waitForNonExistence(timeout: 5))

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
