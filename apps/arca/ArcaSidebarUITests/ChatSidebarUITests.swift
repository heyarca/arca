#if DEBUG && targetEnvironment(simulator)
import XCTest

/// Drives the iPhone chat drawer by real taps and swipes on a simulator.
/// `TEST_RUNNER_ARCA_SHOTS=<dir>` saves a PNG per step there. Fixtures are
/// inert (`-arcaSidebarFixture`): rows are written locally, nothing is sent.
final class ChatSidebarUITests: XCTestCase {
    private var app: XCUIApplication!

    private func launch(_ extra: [String] = [], korean: Bool = true) {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments += ["-onboarded", "YES", "-arcaSidebarFixture",
                                "-ownerName", korean ? "제갈민" : "Min Jegal",
                                "-AppleLanguages", korean ? "(ko)" : "(en)",
                                "-AppleLocale", korean ? "ko_KR" : "en_US",
                                "-appLanguage", korean ? "korean" : "english"] + extra
        app.launch()
    }

    private func shot(_ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["ARCA_SHOTS"] else { return }
        let url = URL(fileURLWithPath: dir).appendingPathComponent("\(name).png")
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: url)
    }

    private func settle() { Thread.sleep(forTimeInterval: 0.9) }

    func testMenuButtonOpensDrawerAndRowResumesConversation() {
        launch()
        let menu = app.buttons["대화 목록"]
        XCTAssertTrue(menu.waitForExistence(timeout: 15), "top-left menu button")
        menu.tap()
        settle()
        let project = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "제주항공,")).firstMatch
        XCTAssertTrue(project.waitForExistence(timeout: 5), "project header in drawer")
        XCTAssertTrue(app.buttons["SK텔링크 00700 국제전화 환불 재요청"].exists, "ungrouped recent chat")
        shot("ios-02-menu-open")

        // Collapse, then expand again: the project's chats hide and return.
        let child = app.buttons["제주항공 무료취소 문의"]
        XCTAssertTrue(child.exists)
        project.tap(); settle()
        XCTAssertFalse(app.buttons["제주항공 무료취소 문의"].exists, "collapsed hides chats")
        shot("ios-03-project-collapsed")
        project.tap(); settle()
        XCTAssertTrue(app.buttons["제주항공 무료취소 문의"].waitForExistence(timeout: 3), "expanded shows chats")
        shot("ios-04-project-expanded")

        // Search filters without leaving the drawer.
        app.buttons["대화 검색"].tap()
        let field = app.textFields["대화와 프로젝트 검색"]
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        field.tap()
        let hospital = app.buttons["나사렛국제병원 예약 문의"]
        XCTAssertTrue(hospital.exists, "nonmatching chat is visible before typing")

        let query = "00700"
        field.typeText(query)
        XCTAssertEqual(field.value as? String, query, "search field received the query")
        XCTAssertTrue(hospital.waitForNonExistence(timeout: 0.6), "search excludes nonmatching chats")
        XCTAssertTrue(app.buttons["SK텔링크 00700 국제전화 환불 재요청"].exists, "search keeps the matching chat")
        shot("ios-05-search")
        app.buttons["검색 닫기"].tap(); settle()

        // Opening a row closes the drawer and resumes that chat.
        app.buttons["제주항공 무료취소 문의"].tap()
        settle()
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "무료취소는 출발 24시간 전까지")).firstMatch
            .waitForExistence(timeout: 5), "resumed conversation shows its reply")
        shot("ios-06-continued-conversation")
    }

    func testLeftEdgeSwipeOpensAndSwipeBackCloses() {
        launch()
        XCTAssertTrue(app.buttons["대화 목록"].waitForExistence(timeout: 15))
        let start = app.coordinate(withNormalizedOffset: CGVector(dx: 0.005, dy: 0.45))
        start.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.45)))
        settle()
        let project = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "제주항공,")).firstMatch
        XCTAssertTrue(project.waitForExistence(timeout: 4), "edge swipe opens drawer")
        shot("ios-07-swipe-open")

        let dimmed = app.buttons["대화로 돌아가기"]
        XCTAssertTrue(dimmed.exists, "chat stays visible, dimmed, as a close target")
        dimmed.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.05, dy: 0.5)))
        settle()
        XCTAssertFalse(project.isHittable, "swipe back closes drawer")
        shot("ios-08-swipe-closed")

        // A short new swipe starts at the closed position, not at the origin
        // of the previous close gesture.
        start.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.18, dy: 0.45)),
                    withVelocity: .slow, thenHoldForDuration: 0.5)
        XCTAssertTrue(dimmed.waitForNonExistence(timeout: 3), "a short swipe should settle closed")
        app.buttons["대화 목록"].tap()
        XCTAssertTrue(dimmed.waitForExistence(timeout: 4))
        dimmed.tap()
        XCTAssertTrue(dimmed.waitForNonExistence(timeout: 4))
    }

    func testFirstExchangeOffersProjectAndAddPlacesIt() {
        launch(["-arcaSidebarSuggest"])
        let add = app.buttons["넣기"]
        XCTAssertTrue(add.waitForExistence(timeout: 15), "inline project suggestion")
        XCTAssertTrue(app.staticTexts["이 대화 제주항공 프로젝트에 넣을까요?"].exists)
        XCTAssertTrue(app.buttons["다른 프로젝트"].exists)
        XCTAssertTrue(app.buttons["새로 만들기"].exists)
        XCTAssertTrue(app.buttons["그냥 두기"].exists, "× in the corner")
        shot("ios-09-suggestion-prompt")
        add.tap(); settle()
        XCTAssertFalse(app.buttons["넣기"].exists, "prompt goes away after a decision")
        app.buttons["대화 목록"].tap(); settle()
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "제주항공, 3")).firstMatch
            .waitForExistence(timeout: 4), "project count went to 3")
        shot("ios-10-after-add")
    }

    func testSavedExchangeUsesLocalGroupingWithProviderCredentialPresent() {
        launch(["-arcaSidebarSuggest", "-arcaAssertNoSidebarHTTP", "-currentAccountId", "default",
                "-arcaInviteToken", "fixture@example.invalid.4102444800.not-a-real-secret-00000000"], korean: false)
        let add = app.buttons["Add"]
        XCTAssertTrue(add.waitForExistence(timeout: 15), "Local suggestion remains available")
        add.tap()
        let menu = app.buttons["Conversations"]
        XCTAssertTrue(menu.waitForExistence(timeout: 5))
        menu.tap()
        let project = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Jeju Air, 3")).firstMatch
        XCTAssertTrue(project.waitForExistence(timeout: 5), "Local grouping was saved")
        XCTAssertEqual(app.state, .runningForeground, "No outbound request was attempted")
    }

    func testEnglishSuggestionCopy() {
        launch(["-arcaSidebarSuggest"], korean: false)
        let add = app.buttons["Add"]
        XCTAssertTrue(add.waitForExistence(timeout: 15), "English Add chip")
        shot("ios-11-suggestion-prompt-en")
        let question = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Add this chat to")).firstMatch
        XCTAssertTrue(question.exists, "English question")
        XCTAssertEqual(question.label, "Add this chat to the Jeju Air project?")
        // × leaves the chat where it is, and the offer goes away.
        let leave = app.buttons["Leave it"]
        XCTAssertTrue(leave.exists)
        XCTAssertGreaterThanOrEqual(leave.frame.width, 44, "× hit area")
        XCTAssertGreaterThanOrEqual(leave.frame.height, 44, "× hit area")
        leave.tap(); settle()
        XCTAssertFalse(app.buttons["Add"].exists, "× dismisses the prompt")
    }
}

/// Uses the real iPhone chat with an in-memory reply. No provider is called.
final class MarkdownTableUITests: XCTestCase {
    func testAdjacentTablesWrapAndScrollInsideChat() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-arcaUITestFixture", "-arcaChatPreview", "markdown-tables", "-appLanguage", "korean"]
        app.launch()

        let tables = app.descendants(matching: .any).matching(identifier: "markdown-table")
        let feature = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "완만한 오솔길이라")).firstMatch
        XCTAssertTrue(feature.waitForExistence(timeout: 15))
        XCTAssertEqual(tables.count, 2)
        let narrow = tables.element(boundBy: 0)
        XCTAssertTrue(feature.isHittable)
        XCTAssertGreaterThan(feature.frame.height, 25, "Long Korean text must wrap")
        XCTAssertLessThanOrEqual(feature.frame.maxX, narrow.frame.maxX)
        let code = app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "북쪽|남쪽")).firstMatch
        XCTAssertTrue(code.exists)
        shot("tables-iphone-default")

        let wide = tables.element(boundBy: 1)
        let destination = app.staticTexts["바람 전망대"]
        XCTAssertFalse(destination.isHittable)
        let end = wide.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.5))
        let start = wide.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.5))
        end.press(forDuration: 0.05, thenDragTo: start)
        XCTAssertTrue(destination.isHittable, "The final column must be reachable by a horizontal swipe")
        XCTAssertTrue(feature.isHittable, "Scrolling the wide table must not move the narrow one")
        shot("tables-iphone-scrolled")
    }

    private func shot(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}

/// Replaces Speech with a delayed final result but uses the real chat controls.
final class VoiceTurnUITests: XCTestCase {
    private let scriptDelay = 8
    private let scriptedWords = "Scripted voice result"
    private let storedReply = "Refund ticket filed; three business days."
    private var app: XCUIApplication!

    private func launch(_ extra: [String] = []) {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-arcaSidebarFixture", "-appLanguage", "english",
                               "-arcaVoiceFixture", "\(scriptDelay)"] + extra
        app.launch()
    }

    private var mic: XCUIElement { app.buttons["Talk"] }
    private var menu: XCUIElement { app.buttons["Conversations"] }
    private var listening: XCUIElement { app.staticTexts["Listening"] }
    private var composer: XCUIElement { app.textFields.firstMatch }
    private var resultInComposer: NSPredicate { NSPredicate(format: "value == %@", scriptedWords) }
    private var resultDeadline: TimeInterval { TimeInterval(scriptDelay) + 2 }

    private func tapMicrophone() -> ContinuousClock.Instant {
        XCTAssertTrue(mic.waitForExistence(timeout: 15))
        let start = ContinuousClock.now
        mic.tap()
        return start
    }

    @discardableResult
    private func beginListening() -> ContinuousClock.Instant {
        let start = tapMicrophone()
        XCTAssertTrue(listening.waitForExistence(timeout: 3), "The turn started before navigating")
        return start
    }

    private func assertListeningStoppedBeforeFinalResult(since start: ContinuousClock.Instant) {
        let didStop = listening.waitForNonExistence(timeout: 1)
        XCTAssertLessThan(start.duration(to: .now), .seconds(scriptDelay),
                          "Observe listening before the scripted recognizer could finish by itself")
        XCTAssertTrue(didStop, "Navigation must stop listening before the recognizer finishes")
    }

    private func openStoredChat() {
        menu.tap()
        let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "SK Telink 00700 refund")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 5))
        row.tap()
        XCTAssertTrue(app.staticTexts[storedReply].waitForExistence(timeout: 5))
    }

    private func assertNoResultInComposer() {
        XCTAssertTrue(composer.waitForExistence(timeout: 3))
        let result = XCTNSPredicateExpectation(predicate: resultInComposer, object: composer)
        result.isInverted = true
        XCTAssertEqual(XCTWaiter.wait(for: [result], timeout: resultDeadline), .completed,
                       "Voice words from the previous chat reached this composer")
        XCTAssertFalse(listening.exists)
    }

    func testOpeningConversationDiscardsOutstandingVoiceResult() {
        launch()
        let start = beginListening()
        openStoredChat()
        assertListeningStoppedBeforeFinalResult(since: start)
        assertNoResultInComposer()
    }

    func testNewChatDiscardsOutstandingVoiceResult() {
        launch()
        let start = beginListening()
        app.buttons["New chat"].tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 3), "New chat focused its composer")
        assertListeningStoppedBeforeFinalResult(since: start)
        assertNoResultInComposer()
    }

    func testShareOpenDiscardsOutstandingVoiceResult() {
        launch(["-arcaVoiceFixtureShare"])
        let start = tapMicrophone()
        XCTAssertTrue(app.staticTexts[storedReply].waitForExistence(timeout: 5), "Share opened its stored chat")
        assertListeningStoppedBeforeFinalResult(since: start)
        assertNoResultInComposer()
    }

    func testSameChatAcceptsAutomaticVoiceResult() {
        launch()
        beginListening()
        let ownResult = XCTNSPredicateExpectation(predicate: resultInComposer, object: composer)
        XCTAssertEqual(XCTWaiter.wait(for: [ownResult], timeout: resultDeadline), .completed,
                       "A final result reaches the composer when the chat does not change")
        XCTAssertFalse(listening.exists)
    }

    func testLeavingChatStopsListeningBeforeFinalResult() {
        launch()
        let start = beginListening()
        app.buttons["tab-library"].tap()
        XCTAssertTrue(app.buttons["New Recording"].waitForExistence(timeout: 5))
        app.buttons["tab-chat"].tap()
        XCTAssertTrue(mic.waitForExistence(timeout: 3))
        assertListeningStoppedBeforeFinalResult(since: start)
    }

    func testLeavingChatDiscardsOutstandingVoiceResult() {
        launch()
        beginListening()
        app.buttons["tab-library"].tap()
        XCTAssertTrue(app.buttons["New Recording"].waitForExistence(timeout: 5))
        let returnedEarly = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == true"), object: mic)
        returnedEarly.isInverted = true
        XCTAssertEqual(XCTWaiter.wait(for: [returnedEarly], timeout: resultDeadline), .completed,
                       "Stay in Library through the scripted final result")
        app.buttons["tab-chat"].tap()
        XCTAssertTrue(composer.waitForExistence(timeout: 5))
        XCTAssertNotEqual(composer.value as? String, scriptedWords, "The hidden chat consumed the final result")
        XCTAssertFalse(listening.exists)
    }

    func testOpeningHistoryDoesNotSpeakItsLastReply() {
        launch()
        beginListening()
        let ownResult = XCTNSPredicateExpectation(predicate: resultInComposer, object: composer)
        XCTAssertEqual(XCTWaiter.wait(for: [ownResult], timeout: resultDeadline), .completed,
                       "A final result still reaches the composer when the chat does not change")
        openStoredChat()
        let spoke = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", storedReply), object: menu)
        spoke.isInverted = true
        XCTAssertEqual(XCTWaiter.wait(for: [spoke], timeout: 2), .completed,
                       "Opening history called speak on its stored assistant reply")
    }

    func testCompletedStreamingReplyIsSpoken() {
        launch(["-arcaVoiceFixtureStream"])
        beginListening()
        let finalWords = "The preview is complete."
        let reply = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", finalWords)).firstMatch
        XCTAssertTrue(reply.waitForExistence(timeout: resultDeadline), "The pending assistant reply finalized in chat")
        let spoke = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value CONTAINS %@", finalWords), object: menu)
        XCTAssertEqual(XCTWaiter.wait(for: [spoke], timeout: 2), .completed,
                       "Finalizing the existing assistant message should call speak with its completed text")
    }

    func testFinishedReplyDoesNotInterruptNextVoiceTurn() {
        launch(["-arcaVoiceFixtureStream", "-arcaVoiceFixtureOverlap"])
        beginListening()
        XCTAssertTrue(app.staticTexts["New preview reply. No request was sent."].waitForExistence(timeout: resultDeadline),
                      "The first voice turn produced a pending reply before the second started")
        let start = beginListening()
        let finalWords = "The preview is complete."
        let reply = app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", finalWords)).firstMatch
        XCTAssertTrue(reply.waitForExistence(timeout: 3), "Starting the next turn released the pending reply")
        XCTAssertLessThan(start.duration(to: .now), .seconds(scriptDelay))
        XCTAssertTrue(listening.exists, "The next turn is still listening after the first reply completed")

        let spoke = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value CONTAINS %@", finalWords), object: menu)
        spoke.isInverted = true
        XCTAssertEqual(XCTWaiter.wait(for: [spoke], timeout: resultDeadline), .completed,
                       "Do not speak the earlier reply during or after the next voice turn")
        XCTAssertFalse(listening.exists, "The next turn eventually finishes on its own")
    }

    func testReplyCompletedWhileListeningStaysSilentAfterPostReplyWork() {
        launch(["-arcaVoiceFixtureStream", "-arcaVoiceFixtureOverlap", "-arcaVoiceFixturePostReplyWork"])
        beginListening()
        XCTAssertTrue(app.staticTexts["New preview reply. No request was sent."].waitForExistence(timeout: resultDeadline))
        let start = beginListening()
        let finishWork = app.buttons["voice-fixture-finish-work"]
        XCTAssertTrue(finishWork.waitForExistence(timeout: 3), "The reply finished while its post-reply work was still held")
        XCTAssertLessThan(start.duration(to: .now), .seconds(scriptDelay))
        XCTAssertTrue(listening.exists, "The next voice turn is still listening")
        XCTAssertTrue((menu.value as? String)?.hasPrefix("0:") == true, "No reply spoken during recognition")

        XCTAssertTrue(listening.waitForNonExistence(timeout: resultDeadline), "Recognition finishes while work is still held")
        XCTAssertTrue(finishWork.exists)
        finishWork.tap()
        XCTAssertTrue(finishWork.waitForNonExistence(timeout: 3))
        assertSpeechCountStays(0)
    }

    func testCompletedReplySpeaksOnceWithoutWaitingForPostReplyWork() {
        launch(["-arcaVoiceFixtureStream", "-arcaVoiceFixturePostReplyWork"])
        beginListening()
        let finishWork = app.buttons["voice-fixture-finish-work"]
        XCTAssertTrue(finishWork.waitForExistence(timeout: resultDeadline))
        XCTAssertFalse(listening.exists)
        let spokeOnce = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value BEGINSWITH %@ AND value CONTAINS %@",
                                                                         "1:", "The preview is complete."), object: menu)
        XCTAssertEqual(XCTWaiter.wait(for: [spokeOnce], timeout: 2), .completed,
                       "A finished reply speaks even while other work is in flight")
        XCTAssertTrue(finishWork.exists)
        finishWork.tap()
        XCTAssertTrue(finishWork.waitForNonExistence(timeout: 3))
        assertSpeechCountStays(1)
    }

    private func assertSpeechCountStays(_ count: Int) {
        let unexpectedSpeech = XCTNSPredicateExpectation(predicate: NSPredicate(format: "NOT (value BEGINSWITH %@)", "\(count):"),
                                                          object: menu)
        unexpectedSpeech.isInverted = true
        XCTAssertEqual(XCTWaiter.wait(for: [unexpectedSpeech], timeout: 2), .completed,
                       "Finishing post-reply work must not trigger speech for the same reply")
    }
}
#endif
