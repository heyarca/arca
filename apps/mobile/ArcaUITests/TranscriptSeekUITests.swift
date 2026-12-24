#if DEBUG && targetEnvironment(simulator)
import XCTest

/// Drives the real recording detail with silent, synthetic CAF files in the isolated fixture app.
final class TranscriptSeekUITests: XCTestCase {
    private var app: XCUIApplication!

    @MainActor private func launch() {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-arcaUITestFixture", "-appLanguage", "english",
                               "-arcaLibraryPreview", "transcript-seek",
                               // These cover the detailed page; NotetakerUITests covers the new one.
                               "-notetakerPage", "NO"]
        app.launch()
        tap(app.buttons["tab-library"])
    }

    @MainActor private var playbackTime: XCUIElement { app.staticTexts["session-playback-time"] }

    @MainActor private func tap(_ element: XCUIElement) {
        XCTAssertTrue(element.waitForExistence(timeout: 8))
        XCTAssertTrue(element.isHittable)
        element.tap()
    }

    @MainActor private func reveal(_ element: XCUIElement, towardTranscript: Bool) {
        for _ in 0..<8 {
            if element.exists && element.isHittable { return }
            if towardTranscript { app.swipeUp(velocity: .slow) }
            else { app.swipeDown(velocity: .slow) }
        }
        XCTFail("Could not scroll to \(element)")
    }

    @MainActor private func position() -> Int? {
        guard let position = playbackTime.label.components(separatedBy: " / ").first else { return nil }
        let fields = position.split(separator: ":").compactMap { Int($0) }
        guard fields.count == 2 else { return nil }
        return fields[0] * 60 + fields[1]
    }

    @MainActor func testTranscriptTextSeeksWhilePausedAndPlaying() {
        launch()
        let play = app.buttons["Play"]
        let pause = app.buttons["Pause"]
        XCTAssertTrue(play.waitForExistence(timeout: 8))
        let first = app.staticTexts["Fictional transcript segment 8."]
        reveal(first, towardTranscript: true)
        tap(first)
        reveal(playbackTime, towardTranscript: false)
        XCTAssertEqual(position(), 24)
        XCTAssertTrue(play.exists, "Seeking from paused must not start audio")

        // This system-audio turn lies beyond the short (8-second) system track.
        let truncated = app.staticTexts["Fictional transcript segment 13."]
        reveal(truncated, towardTranscript: true)
        tap(truncated)
        XCTAssertFalse(app.buttons["Seek to 0:39"].exists)
        reveal(playbackTime, towardTranscript: false)
        XCTAssertEqual(position(), 24)

        tap(play)
        let last = app.staticTexts["Fictional transcript segment 16."]
        reveal(last, towardTranscript: true)
        tap(last)
        reveal(playbackTime, towardTranscript: false)
        XCTAssertTrue(pause.exists, "Scrolling the player offscreen and seeking must not pause audio")
        tap(pause)
        XCTAssertGreaterThanOrEqual(position() ?? -1, 48)
    }

    @MainActor func testTimestampSpeakerAndMissingAudioAfterSwitchingMeetings() {
        launch()
        let firstTimestamp = app.buttons["Seek to 0:03"]
        reveal(firstTimestamp, towardTranscript: true)
        tap(firstTimestamp)
        let segment = app.staticTexts["Fictional transcript segment 2."]
        let speaker = app.buttons.matching(identifier: "transcript-speaker")
            .matching(NSPredicate(format: "label == %@", "Fictional speaker for segment two")).firstMatch
        reveal(speaker, towardTranscript: true)
        tap(speaker)
        XCTAssertTrue(app.staticTexts["Assign speaker"].waitForExistence(timeout: 5))
        tap(app.buttons["Cancel"])
        reveal(segment, towardTranscript: true)
        segment.press(forDuration: 1)
        tap(app.descendants(matching: .any).matching(identifier: "Copy").firstMatch)
        reveal(playbackTime, towardTranscript: false)
        XCTAssertEqual(position(), 3, "Editing a name or copying text must not change the playback position")

        tap(app.buttons["Back"])
        tap(app.staticTexts["Fictional remote meeting"])
        let remote = app.staticTexts["Fictional remote transcript."]
        reveal(remote, towardTranscript: true)
        tap(remote)
        reveal(playbackTime, towardTranscript: false)
        XCTAssertEqual(position(), 0)
        XCTAssertFalse(app.buttons["Play"].isEnabled)
        XCTAssertFalse(app.buttons["Seek to 0:24"].exists)
    }
}
#endif
