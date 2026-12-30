#if DEBUG && targetEnvironment(simulator)
import XCTest

@MainActor final class MemoryUITests: XCTestCase {
    private let app = XCUIApplication()

    private func launch(_ scenario: String, dark: Bool = false, english: Bool = false, large: Bool = false) {
        continueAfterFailure = false
        app.launchArguments = ["-onboarded", "YES", "-arcaUITestFixture", "-arcaMemoryFixture", scenario,
            "-arcaAssertNoSidebarHTTP", "-arcaInviteToken", "fake@example.test.9999999999.aaaaaaaaaaaaaaaaaaaaaaaa",
            "-AppleLanguages", english ? "(en)" : "(ko)", "-AppleLocale", english ? "en_US" : "ko_KR",
            "-appLanguage", english ? "english" : "korean", "-AppleInterfaceStyle", dark ? "Dark" : "Light",
            "-UIPreferredContentSizeCategoryName", large ? "UICTContentSizeCategoryAccessibilityXXXL" : "UICTContentSizeCategoryL"]
        app.launch()
    }

    private func shot(_ name: String) throws {
        let directory = try XCTUnwrap(ProcessInfo.processInfo.environment["ARCA_SHOTS"])
        Thread.sleep(forTimeInterval: 0.45)
        let image = XCUIScreen.main.screenshot()
        let attachment = XCTAttachment(screenshot: image)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
        try image.pngRepresentation.write(to: URL(fileURLWithPath: directory).appendingPathComponent(name + ".png"))
    }

    private func button(_ id: String) -> XCUIElement {
        let item = app.buttons[id]
        XCTAssertTrue(item.waitForExistence(timeout: 12), id)
        return item
    }

    func testNotificationAndUndo() throws {
        launch("tap")
        let first = button("promise.item-0")
        XCTAssertTrue(first.label.contains("발표 자료 보내기"))
        XCTAssertFalse(app.buttons["promise.item-1"].exists)
        try shot("01-tap-light")
        first.tap()
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "전시 준비 회의")).firstMatch.waitForExistence(timeout: 4))
        try shot("02-sheet")
        button("answer.done").tap()
        let undo = button("promise.undo")
        XCTAssertFalse(first.exists)
        try shot("03-undo")
        undo.tap()
        XCTAssertTrue(first.waitForExistence(timeout: 4))
    }

    func testFiveAndAll() throws {
        launch("five", dark: true)
        _ = button("promise.item-5")
        // Five fit. The one without a date comes last, on the page with all of them.
        XCTAssertFalse(app.buttons["promise.item-1"].exists)
        try shot("04-five-dark")
        let all = button("promises.all")
        if !all.isHittable { app.swipeUp() }
        all.tap()
        XCTAssertTrue(app.buttons["promise.item-1"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["promise.item-1"].label.contains("날짜 미정"))
        try shot("05-all-dark")
    }

    func testNoPromises() throws {
        launch("none")
        _ = button("actions.today")
        XCTAssertFalse(app.buttons["promises.all"].exists)
        try shot("06-empty")
    }

    func testAnotherAccountDoesNotOpenActions() {
        launch("foreign")
        _ = button("대화 목록")
        XCTAssertFalse(app.buttons["actions.today"].exists)
    }

    func testTomorrowInEnglish() throws {
        launch("one", english: true)
        let first = button("promise.item-0")
        XCTAssertTrue(first.label.contains("You owe Hana Kim"))
        try shot("07-english")
        first.tap()
        XCTAssertEqual(button("answer.snooze").label, "Tomorrow")
        try shot("08-english-sheet")
        button("answer.snooze").tap()
        XCTAssertTrue(button("promise.undo").waitForNonExistence(timeout: 8))
        XCTAssertFalse(first.exists)
    }

    func testLetGoAtLargestText() throws {
        launch("one", large: true)
        let first = button("promise.item-0")
        try shot("09-largest")
        first.tap()
        let drop = button("answer.drop")
        try shot("10-largest-sheet")
        for _ in 0..<4 where !drop.isHittable { app.swipeUp() }
        try shot("11-largest-answers")
        drop.tap()
        _ = button("promise.undo")
        XCTAssertFalse(first.exists)
    }

    private func settings(_ scenario: String) {
        launch(scenario)
        let account = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "Arca 계정")).firstMatch
        XCTAssertTrue(account.waitForExistence(timeout: 12))
        if !account.isHittable { app.swipeUp() }
        account.tap()
        button("memory.settings").tap()
    }

    func testSettingsOn() throws {
        settings("on")
        _ = button("memory.export")
        try shot("12-settings-on")
        button("memory.copy").tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 4))
        try shot("13-copy")
        app.alerts.buttons["취소"].tap()
        button("memory.delete").tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 4))
        try shot("14-delete")
        app.alerts.buttons["취소"].tap()
        button("memory.reads").tap()
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "기억 확인")).firstMatch.waitForExistence(timeout: 5))
        try shot("15-reads")
    }

    func testSettingsOff() throws {
        settings("off")
        XCTAssertTrue(app.staticTexts["memory.off"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["memory.copy"].exists)
        _ = button("memory.export")
        try shot("16-settings-off")
        button("memory.delete").tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 4))
    }
}
#endif
