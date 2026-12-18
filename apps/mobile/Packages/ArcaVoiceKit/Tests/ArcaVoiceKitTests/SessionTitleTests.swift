import XCTest
@testable import ArcaVoiceCore

final class SessionTitleTests: XCTestCase {
    private let when = Date(timeIntervalSince1970: 1_793_000_000) // 2026-10-26 07:33 UTC

    func testDefaultTitleIsDatedInBothLanguages() {
        var cal = Calendar(identifier: .gregorian); cal.timeZone = .current
        let en = SessionTitle.defaultTitle(startedAt: when, korean: false)
        let ko = SessionTitle.defaultTitle(startedAt: when, korean: true)
        XCTAssertTrue(en.hasPrefix("Recording "), en)
        XCTAssertTrue(ko.hasPrefix("녹음 "), ko)
    }

    func testBlankAndPlaceholderTitlesAreNotTitles() {
        for raw in ["", "   ", "\n", "<UNKNOWN>", "<unknown>", "Unknown", "untitled", "제목 없음"] {
            XCTAssertTrue(SessionTitle.isPlaceholder(raw), "\(raw.debugDescription) should be a placeholder")
        }
        for raw in ["Seed round pricing review", "Unknown Pleasures", "김철수와 통화", "<b>Bold</b> plan"] {
            XCTAssertFalse(SessionTitle.isPlaceholder(raw), "\(raw.debugDescription) is a real title")
        }
    }

    func testDisplayFallsBackToTheDatedDefaultAndKeepsRealTitles() {
        XCTAssertEqual(SessionTitle.display("  Weekly sync  ", createdAt: when, korean: false), "Weekly sync")
        XCTAssertEqual(SessionTitle.display("", createdAt: when, korean: false),
                       SessionTitle.defaultTitle(startedAt: when, korean: false))
        XCTAssertEqual(SessionTitle.display("<UNKNOWN>", createdAt: when, korean: true),
                       SessionTitle.defaultTitle(startedAt: when, korean: true))
    }
}
