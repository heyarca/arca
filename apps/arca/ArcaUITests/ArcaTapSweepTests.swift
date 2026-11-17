import XCTest

/// Taps the iPhone app's top-bar controls on a simulator, headless.
/// `TEST_RUNNER_ARCA_SHOTS=<dir>` saves a PNG per step there.
final class ArcaTapSweepTests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments += ["-onboarded", "YES", "-AppleLanguages", "(ko)", "-AppleLocale", "ko_KR"]
        app.launch()
        // First launch asks for notifications; answer it so it can't cover the tabs.
        let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let alert = springboard.alerts.firstMatch
        if alert.waitForExistence(timeout: 4) {
            let allow = alert.buttons["허용"]
            (allow.exists ? allow : alert.buttons.element(boundBy: alert.buttons.count - 1)).tap()
        }
        // A fresh install opens onboarding once even with -onboarded; relaunch past it.
        if !app.tabBars.firstMatch.waitForExistence(timeout: 6) {
            app.terminate()
            app.launch()
        }
    }

    private func button(_ prefix: String) -> XCUIElement {
        app.buttons.containing(NSPredicate(format: "label BEGINSWITH %@", prefix)).firstMatch
    }

    private func shot(_ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["ARCA_SHOTS"] else { return }
        let url = URL(fileURLWithPath: dir).appendingPathComponent("\(name).png")
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: url)
    }

    private func tab(_ label: String) {
        let button = app.tabBars.buttons[label]
        if !button.waitForExistence(timeout: 10) { shot("fail-tab-\(label)") }
        XCTAssertTrue(button.exists, "tab \(label)")
        button.tap()
    }

    private func wait(_ e: XCUIElement, _ why: String, timeout: TimeInterval = 5) {
        XCTAssertTrue(e.waitForExistence(timeout: timeout), why)
    }

    private func back() {
        app.navigationBars.buttons.element(boundBy: 0).tap()
    }

    // MARK: - Library

    func testLibraryMicOpensRecorderAndBackReturnsToList() {
        tab("라이브러리")
        let mic = app.buttons["새 녹음"]
        wait(mic, "mic")
        shot("library-before")
        mic.tap()
        wait(app.staticTexts["녹음할 준비가 됐어요"], "the Library mic should open the recorder")
        shot("library-mic")
        back()
        wait(app.buttons["새 녹음"], "back to the list")
        XCTAssertFalse(app.staticTexts["녹음할 준비가 됐어요"].exists)
        // 위키 segment switches the pane.
        app.buttons["위키"].tap()
        sleep(1)
        shot("library-wiki")
        app.buttons["회의록"].tap()
    }

    // MARK: - Bell

    func testBellShowsShortcutNoticeAndRunsTheFlow() {
        let bell = app.buttons["알림"].firstMatch
        wait(bell, "bell on Home", timeout: 10)
        shot("home-bell")
        XCTAssertEqual(bell.value as? String, "새 알림 있음")
        bell.tap()
        let notice = app.staticTexts["단축어를 설정할 수 있어요"]
        wait(notice, "shortcut notice in the sheet")
        sleep(2)
        shot("notices")
        notice.tap()
        wait(app.staticTexts["동작 버튼으로 Arca 부르기"], "Action Button coach sheet")
        shot("notice-shortcut-flow")
        XCTAssertTrue(app.buttons["단축어 한 번에 받기"].exists)
        XCTAssertTrue(app.buttons["설정 열기"].exists)
    }

    func testBellOnEveryTab() {
        for label in ["채팅", "할 일", "메모리", "라이브러리"] {
            tab(label)
            wait(app.navigationBars.buttons["알림"], "bell on \(label)")
            app.navigationBars.buttons["알림"].tap()
            wait(app.staticTexts["단축어를 설정할 수 있어요"], "sheet from \(label)")
            app.buttons["닫기"].firstMatch.tap()
        }
        shot("library-bar")
    }

    // MARK: - Settings

    func testSettingsRowsAllOpen() {
        tab("라이브러리")
        app.buttons["설정"].tap()
        wait(app.staticTexts["동작 버튼·단축어"], "new Settings")
        sleep(1)
        shot("settings-top")

        button("동작 버튼에 연결").tap()
        wait(app.staticTexts["동작 버튼으로 Arca 부르기"], "coach sheet from Settings")
        let title = app.staticTexts["동작 버튼으로 Arca 부르기"]
        title.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)))
        shot("settings-coach-after-swipe")
        let gone = NSPredicate(format: "exists == false")
        wait(for: [expectation(for: gone, evaluatedWith: app.staticTexts["동작 버튼으로 Arca 부르기"])], timeout: 5)

        for (row, title) in [("AI 계정", "AI 계정"), ("연결된 앱", nil), ("저장 공간", nil), ("고급 설정", "고급 설정")] as [(String, String?)] {
            let rowButton = button(row)
            wait(rowButton, "row \(row)")
            if !rowButton.isHittable { app.swipeUp() }
            rowButton.tap()
            sleep(1)
            if let title { wait(app.navigationBars[title], "\(row) opened") }
            XCTAssertFalse(app.staticTexts["동작 버튼·단축어"].isHittable, "\(row) should push a page")
            if row == "고급 설정" { shot("settings-advanced") }
            back()
            wait(app.staticTexts["동작 버튼·단축어"], "back from \(row)")
        }
        app.swipeUp()
        sleep(1)
        shot("settings-bottom")
        app.buttons["완료"].tap()
    }

    // MARK: - Other tabs' bar buttons

    func testChatAndTasksBarButtons() {
        tab("채팅")
        let newChat = app.navigationBars.buttons["새 대화"]
        wait(newChat, "new chat")
        newChat.tap()
        sleep(1)
        shot("chat-keyboard")
        // The keyboard covers the tab bar; a tap on the thread puts it away.
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.34)).tap()
        sleep(1)
        shot("chat")
        tab("할 일")
        let field = app.textFields.matching(NSPredicate(format: "placeholderValue == %@", "할 일 적기")).firstMatch
        wait(field, "quick add")
        field.tap()
        field.typeText("우유 사기")
        app.buttons["할 일 추가"].tap()
        let created = app.descendants(matching: .any).containing(NSPredicate(format: "label CONTAINS %@", "우유 사기")).firstMatch
        if !created.waitForExistence(timeout: 5) { shot("fail-tasks") }
        XCTAssertTrue(created.exists, "quick add creates a task")
        shot("tasks")
        tab("메모리")
        sleep(1)
        shot("memory")
    }
}
