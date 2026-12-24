#if DEBUG && targetEnvironment(simulator)
import XCTest

/// #58: the GitHub sync setup on iPhone, driven by real taps against the
/// in-app mock GitHub (`-arcaSyncFixture`). No real account, token or network.
/// Set `TEST_RUNNER_ARCA_SHOTS=<dir>` for `xcodebuild test`. Xcode strips
/// the `TEST_RUNNER_` prefix before passing `ARCA_SHOTS` to this process.
final class SyncSetupUITests: XCTestCase {
    private var app: XCUIApplication!

    private func launch(_ scenario: String, step: String? = nil, tab: String = "profile", korean: Bool = false) {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments += ["-onboarded", "YES", "-arcaSyncFixture", scenario,
                                "-arcaStartTab", tab,
                                "-AppleLanguages", korean ? "(ko)" : "(en)",
                                "-AppleLocale", korean ? "ko_KR" : "en_US",
                                "-appLanguage", korean ? "korean" : "english"]
        if let step { app.launchArguments += ["-arcaSyncStep", step] }
        app.launch()
    }

    private func shot(_ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["ARCA_SHOTS"] else { return }
        Thread.sleep(forTimeInterval: 0.8)
        let url = URL(fileURLWithPath: dir).appendingPathComponent("\(name).png")
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: url)
    }

    @discardableResult
    private func element(_ id: String, timeout: TimeInterval = 10) -> XCUIElement {
        let match = app.descendants(matching: .any)[id].firstMatch
        XCTAssertTrue(match.waitForExistence(timeout: timeout), "missing \(id)")
        return match
    }

    private func scrollTo(_ id: String) -> XCUIElement {
        let target = app.descendants(matching: .any)[id].firstMatch
        for _ in 0..<6 where !(target.exists && target.isHittable) { app.swipeUp() }
        XCTAssertTrue(target.waitForExistence(timeout: 5), "missing \(id)")
        return target
    }

    private func row(_ title: String) -> XCUIElement {
        let match = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", title)).firstMatch
        // Rows are lazy: past midnight the fixture spans two days and later
        // rows start below the fold.
        // Small screens (SE) start with the home pet in view; its idle animation
        // never lets the app go idle, so drag the list directly.
        let scroll = app.scrollViews.firstMatch
        _ = match.waitForExistence(timeout: 8)
        for _ in 0..<5 where !(match.exists && match.isHittable) {
            let from = scroll.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8))
            from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: -260)))
        }
        XCTAssertTrue(match.waitForExistence(timeout: 7), "row \(title)")
        return match
    }

    private func text(_ label: String, timeout: TimeInterval = 8) -> Bool {
        app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", label)).firstMatch
            .waitForExistence(timeout: timeout)
    }

    /// The audio is with the words; a recording opens on its report.
    private func openTranscript() {
        let transcript = app.buttons["Transcript"]
        XCTAssertTrue(transcript.waitForExistence(timeout: 10))
        transcript.tap()
    }

    private func openSyncSettings() {
        element("profile.sync", timeout: 15)
        scrollTo("profile.sync").tap()
    }

    /// Settings → Sync is also reachable from All settings.
    func testAllSettingsHasSyncRow() {
        launch("fresh")
        let all = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "All settings")).firstMatch
        for _ in 0..<5 where !(all.exists && all.isHittable) { app.swipeUp() }
        all.tap()
        XCTAssertTrue(element("settings.sync", timeout: 10).exists)
        shot("ios-00-all-settings-sync-row")
    }

    func testBuildWithoutClientIDDoesNotOfferAuthorization() {
        launch("unconfigured-build")
        openSyncSettings()
        XCTAssertTrue(text("GitHub setup unavailable"))
        XCTAssertFalse(app.buttons["sync.connect"].exists)

        app.terminate()
        launch("unconfigured-build", step: "authorize")
        XCTAssertTrue(text("GitHub setup unavailable"))
        XCTAssertFalse(app.buttons["sync.authorize"].exists)
        let close = element("sync.unavailable.close")
        close.tap()
        XCTAssertTrue(close.waitForNonExistence(timeout: 5))
    }

    func testFreshSetupExplainsDataAndConfirmsRepository() {
        launch("fresh")
        openSyncSettings()
        XCTAssertTrue(text("Your notes, on every device"))
        shot("ios-01-settings-not-configured")

        element("sync.connect").tap()
        element("sync.authorize")
        let disclosure = element("sync.dataDisclosure").label
        XCTAssertTrue(disclosure.contains("private GitHub repository"))
        XCTAssertTrue(disclosure.contains("only when you send"))
        shot("ios-02-connect")
        element("sync.authorize").tap()
        XCTAssertTrue(element("sync.userCode", timeout: 5).label.hasPrefix("ARCA-"), "device code shown")
        shot("ios-03-approve")

        element("sync.repo.min/arca-sync", timeout: 30)
        XCTAssertEqual(element("sync.repo.selection").label, "min/arca-sync · Private")
        XCTAssertFalse(text("All set", timeout: 1), "an obvious repo still needs confirmation")
        element("sync.repo.confirm").tap()
        XCTAssertTrue(text("All set", timeout: 20))
        shot("ios-04-all-set")
        XCTAssertTrue(text("Sync is on", timeout: 20))
        XCTAssertEqual(element("sync.connectedRepo").label, "min/arca-sync")
        shot("ios-05-settings-connected")
        element("sync.details").tap()
        XCTAssertTrue(text("Access: Read and write"))
        XCTAssertTrue(element("sync.testConnection").exists)
        XCTAssertTrue(element("sync.disconnect", timeout: 5).exists)
        shot("ios-06-how-it-works")
    }

    func testRepositoryPickerRefusesPublicRepo() {
        launch("ambiguous", step: "repository")
        element("sync.repo.confirm", timeout: 30)
        shot("ios-07-picker")
        element("sync.repo.min/dotfiles").tap()
        scrollTo("sync.repo.confirm").tap()
        XCTAssertTrue(text("Public repos aren't used", timeout: 10))
        XCTAssertNotEqual(element("sync.headline").label, "All set", "a bad pick never reports success")
        shot("ios-08-picker-refused")
    }

    func testEveryProblemStateShowsOneLineAndOneButton() {
        for (scenario, line, action) in [("wrong", "Different repository", "Choose"),
                                          ("readonly", "Read-only repository", "Choose"),
                                          ("public", "Public repository not allowed", "Choose"),
                                          ("revoked", "Please reconnect", "Reconnect"),
                                          ("offline", "Resumes when online", "Try again")] {
            launch(scenario)
            openSyncSettings()
            XCTAssertTrue(text(line), "\(scenario) line")
            XCTAssertTrue(app.buttons[action].firstMatch.waitForExistence(timeout: 3), "\(scenario) action")
            shot("ios-12-status-\(scenario)")
            app.terminate()
        }
    }

    func testUseOnAnotherDeviceShowsCodeAndRepository() {
        launch("connected")
        openSyncSettings()
        element("sync.addDevice").tap()
        XCTAssertTrue(element("sync.pair.qr", timeout: 5).exists)
        XCTAssertTrue(text("approve the same repository on GitHub"))
        shot("ios-09-pair")
        element("sync.pair.done").tap()
    }

    func testTurnOffOnThisDevice() {
        launch("connected")
        openSyncSettings()
        element("sync.details").tap()
        scrollTo("sync.disconnect").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        XCTAssertTrue(text("remain in GitHub history"))
        shot("ios-13-disconnect-confirm")
        app.buttons.matching(NSPredicate(format: "label == %@", "Turn off")).firstMatch.tap()
        XCTAssertTrue(text("Your notes, on every device"))
    }

    @MainActor func testRemoteAudioRequiresExplicitDownload() {
        launch("connected", tab: "library")
        let title = "Rowan design review"
        let rowan = row(title)
        let remote = app.buttons.containing(.staticText, identifier: title).firstMatch
        let globalGuidance = app.staticTexts["library-silent-recording-guidance"]
        XCTAssertTrue(globalGuidance.exists, "the unrelated silent recording still shows Library guidance")
        XCTAssertTrue(remote.exists)
        XCTAssertTrue(remote.staticTexts["42 min"].exists, "duration reads as minutes")
        XCTAssertTrue(remote.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "Two layouts left")).firstMatch.exists,
                      "the remote row shows its synced summary despite the missing audio")
        let silentCopy = NSPredicate(format: "label CONTAINS[c] %@ OR label CONTAINS[c] %@", "no sound", "nothing was captured")
        XCTAssertFalse(remote.staticTexts.containing(silentCopy).firstMatch.exists,
                       "audio on another device is not a silent recording")
        shot("ios-14-library")

        rowan.tap()
        openTranscript()
        XCTAssertTrue(text("Ready to download", timeout: 15))
        let download = element("session-audio-download")
        let play = app.buttons["Play"].firstMatch
        XCTAssertFalse(play.exists && play.isEnabled, "opening the recording doesn't download audio")
        XCTAssertTrue(download.isEnabled)
        shot("ios-15-recording-ready-to-download")

        download.tap()
        let playable = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == true AND enabled == true"), object: play)
        XCTAssertEqual(XCTWaiter.wait(for: [playable], timeout: 20), .completed)
        XCTAssertFalse(download.exists, "the transfer control clears on the same detail")
        XCTAssertFalse(text("Ready to download", timeout: 1))
        shot("ios-15-recording-downloaded")
        play.tap()
        let pause = app.buttons["Pause"].firstMatch
        XCTAssertTrue(pause.waitForExistence(timeout: 5), "the restored fixture audio plays")
        pause.tap()
    }

    func testLocalAudioRequiresExplicitSendConfirmation() {
        launch("connected", tab: "library")
        row("Juniper weekly").tap()
        openTranscript()
        let send = element("recording.send")
        XCTAssertFalse(app.descendants(matching: .any)["recording.sent"].exists)
        send.tap()
        XCTAssertTrue(text("private GitHub repository min/arca-sync"))
        app.alerts.buttons["Cancel"].tap()
        XCTAssertTrue(send.isEnabled)
        XCTAssertFalse(app.descendants(matching: .any)["recording.sent"].exists)
        send.tap()
        app.alerts.buttons["Send"].tap()
        element("recording.sent", timeout: 20)
    }

    func testSilentRecordingSaysSoOnlyWhenOpened() {
        launch("connected", tab: "library")
        XCTAssertFalse(text("Nothing was captured", timeout: 1), "no invented summary on a silent row")
        row("Studio standup").tap()
        let guidance = element("session-processing-error", timeout: 10)
        XCTAssertTrue(guidance.label.contains("built-in microphone"), guidance.label)
        XCTAssertTrue(element("recording.deleteSilent").exists, "one next step")
        XCTAssertFalse(app.buttons["Play"].exists, "nothing to play")
        shot("ios-16-silent-detail")
    }

    func testUnconfiguredRecordingRechecksAvailabilityAfterSetup() {
        launch("fresh", tab: "library")
        let customer = row("Customer call")
        shot("ios-18-library-not-configured")
        customer.tap()
        openTranscript()
        element("recording.setupSync", timeout: 10).tap()
        shot("ios-19-recording-opens-setup")
        element("sync.authorize").tap()
        element("sync.repo.min/arca-sync", timeout: 30)
        element("sync.repo.confirm").tap()
        XCTAssertTrue(text("Audio isn’t ready to download. Send it from the recording device.", timeout: 20))
        XCTAssertFalse(app.descendants(matching: .any)["session-audio-download"].exists)
    }

    func testKoreanSetupCopy() {
        launch("fresh", step: "authorize", korean: true)
        XCTAssertTrue(text("모든 기기에서 같은 노트", timeout: 10))
        shot("ios-20-ko-connect")
        app.terminate()
        launch("connected", tab: "library", korean: true)
        XCTAssertTrue(text("18분", timeout: 15))
        shot("ios-21-ko-library")
    }
}
#endif
