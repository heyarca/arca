#if DEBUG && targetEnvironment(simulator)
import XCTest

/// Drives the notetaker page with an invented meeting in the isolated fixture app.
final class NotetakerUITests: XCTestCase {
    private var app: XCUIApplication!

    @MainActor private func launch(_ preview: String = "notetaker", _ extra: [String] = []) {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-arcaUITestFixture", "-appLanguage", "english", "-arcaLibraryPreview", preview] + extra
        app.launch()
        tap(app.buttons["tab-library"])
    }

    @MainActor private func tap(_ element: XCUIElement) {
        XCTAssertTrue(element.waitForExistence(timeout: 8), "\(element) is missing")
        XCTAssertTrue(element.isHittable, "\(element) cannot be tapped")
        element.tap()
    }

    @MainActor private func text(containing words: String) -> XCUIElement {
        app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }

    @MainActor private func speakers() -> [String] {
        app.buttons.matching(identifier: "transcript-speaker").allElementsBoundByIndex.map(\.label)
    }

    @MainActor private func keepScreenshot(_ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    /// Nothing is sent before the second, explicit yes.
    @MainActor func testOlderRecordingsAskBeforeTheyGoToTheCloud() {
        launch("backlog", ["-transcriptionEngine", "cloudDiarized", "-cloudBacklogHold", "held",
                           "-cloudBacklogHoldBefore", "4000000000"])
        XCTAssertTrue(text(containing: "1 older recording is waiting").waitForExistence(timeout: 8))
        XCTAssertTrue(text(containing: "nothing is sent until you say so").exists)
        XCTAssertFalse(app.buttons["Rebuild all"].exists)
        keepScreenshot("backlog")
        tap(app.buttons["library-backlog-transcribe-all"])
        XCTAssertTrue(app.buttons["Send all"].waitForExistence(timeout: 5))
        keepScreenshot("backlog-confirm")
    }

    @MainActor func testNamingAVoiceOnceChangesReportAndTranscript() {
        launch()
        XCTAssertTrue(text(containing: "Speaker 3 compared both").waitForExistence(timeout: 8))
        tap(app.buttons.matching(identifier: "notetaker-voice")
            .matching(NSPredicate(format: "label CONTAINS %@", "Speaker 3")).firstMatch)
        XCTAssertTrue(app.staticTexts["Who is Speaker 3?"].waitForExistence(timeout: 5))
        keepScreenshot("Naming a voice")
        tap(app.textFields["speaker-name"])
        app.textFields["speaker-name"].typeText("Nora")
        tap(app.buttons["Save"])
        XCTAssertTrue(text(containing: "Nora compared both").waitForExistence(timeout: 5))
        XCTAssertFalse(text(containing: "Speaker 3").exists)
        tap(app.buttons["Transcript"])
        XCTAssertTrue(text(containing: "I stood at both").waitForExistence(timeout: 5))
        XCTAssertTrue(speakers().contains { $0.hasPrefix("Nora") }, "\(speakers())")
        XCTAssertFalse(speakers().contains { $0.hasPrefix("Speaker 3") }, "\(speakers())")
    }

    @MainActor func testOneTurnCanMoveToASuggestedPerson() {
        launch("notetaker", ["-arcaNotetakerTab", "talk"])
        let turns = app.buttons.matching(identifier: "transcript-speaker")
        XCTAssertTrue(turns.firstMatch.waitForExistence(timeout: 8))
        XCTAssertEqual(speakers().first, "Hana")
        tap(turns.firstMatch)
        tap(app.buttons["Only this turn"])
        tap(app.buttons.matching(identifier: "speaker-suggestion")
            .matching(NSPredicate(format: "label CONTAINS %@", "Juno")).firstMatch)
        let moved = turns.matching(NSPredicate(format: "label == %@", "Juno")).firstMatch
        XCTAssertTrue(moved.waitForExistence(timeout: 5))
        XCTAssertEqual(speakers().filter { $0 == "Juno" }.count, 1)
        XCTAssertTrue(speakers().contains("Hana"), "Hana's other turns must stay hers")
    }

    @MainActor func testNotesTypedHereAreStillThereAfterLeaving() {
        launch("notetaker", ["-arcaNotetakerTab", "memo"])
        let memo = app.textViews["notetaker-memo"].exists ? app.textViews["notetaker-memo"] : app.textFields["notetaker-memo"]
        tap(memo)
        memo.typeText("Bring tape. ")
        // Leaving at once: the pause that normally saves has not passed yet.
        tap(app.buttons["Back"])
        tap(text(containing: "Choosing the spring pop-up space"))
        XCTAssertTrue(memo.waitForExistence(timeout: 8))
        let kept = memo.value as? String ?? ""
        XCTAssertTrue(kept.contains("Bring tape."), kept)
        XCTAssertTrue(kept.contains("Check the Seongsu rent again"), kept)
    }

    @MainActor func testATopicTimeOpensTheTranscriptThere() {
        launch()
        let time = app.buttons["Show the transcript at 20:14"]
        XCTAssertTrue(time.waitForExistence(timeout: 8))
        // The topics follow what was decided and what is to be done.
        for _ in 0..<6 where !time.isHittable { app.swipeUp(velocity: .slow) }
        tap(time)
        let turn = text(containing: "I'd use a single colour")
        XCTAssertTrue(turn.waitForExistence(timeout: 5))
        XCTAssertTrue(turn.isHittable)
        keepScreenshot("Transcript at a topic")
    }

    @MainActor func testTheRestOfTheReportAndTheDetailedPage() {
        launch()
        XCTAssertTrue(text(containing: "Speaker 3 compared both").waitForExistence(timeout: 8))
        for words in ["Far more people walk past there", "Write up the Seongsu rent", "Does the building have parking?"] {
            for _ in 0..<6 where !(text(containing: words).exists && text(containing: words).isHittable) {
                app.swipeUp(velocity: .slow)
            }
            XCTAssertTrue(text(containing: words).isHittable, "\(words) cannot be reached")
            keepScreenshot("Report: \(words)")
        }
        tap(app.buttons["More"])
        tap(app.buttons["Sending and participants"])
        XCTAssertTrue(app.staticTexts["What you agreed"].waitForExistence(timeout: 5))
    }

    @MainActor func testAWaitingDraftIsShownAndOpensItsReview() {
        launch("draft")
        XCTAssertTrue(app.staticTexts["One draft is waiting for your review."].waitForExistence(timeout: 8))
        tap(app.buttons["Review"])
        XCTAssertTrue(text(containing: "Review the fictional follow-up").waitForExistence(timeout: 5))
    }

    @MainActor func testTheOldPageComesBackWithTheSetting() {
        launch("notetaker", ["-notetakerPage", "NO"])
        XCTAssertTrue(app.staticTexts["What you agreed"].waitForExistence(timeout: 8))
        XCTAssertFalse(app.buttons["Report"].exists)
    }

    /// The microphone would go on writing into a folder that is gone.
    @MainActor func testARecordingCannotBeDeletedWhileItRuns() {
        launch("recording-row")
        XCTAssertTrue(app.buttons["notetaker-stop"].waitForExistence(timeout: 8))
        tap(app.buttons["Back"])
        let row = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "Investor call")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 5))
        row.press(forDuration: 1)
        let delete = app.buttons["Delete"]
        XCTAssertTrue(delete.waitForExistence(timeout: 5))
        XCTAssertFalse(delete.isEnabled)
    }

    @MainActor func testNotesCanBeTypedWhileRecording() {
        launch("notetaker-live")
        XCTAssertTrue(app.buttons["notetaker-stop"].waitForExistence(timeout: 8))
        tap(app.buttons["My notes"])
        let memo = app.textViews["notetaker-memo"].exists ? app.textViews["notetaker-memo"] : app.textFields["notetaker-memo"]
        tap(memo)
        memo.typeText("Bring tape. ")
        XCTAssertTrue((memo.value as? String ?? "").contains("Bring tape."))
        XCTAssertTrue(app.buttons["notetaker-stop"].isHittable, "Stop must stay reachable while typing")
        keepScreenshot("Notes while recording")
        tap(app.buttons["Transcript"])
        XCTAssertTrue(text(containing: "I'll review the contract draft").waitForExistence(timeout: 5))
    }
}
#endif
