import XCTest
@testable import ArcaVoiceCore

final class WikiTitleTests: XCTestCase {
    func testNamedOwnersKeepTheirNameInBothLanguages() {
        XCTAssertEqual(WikiTitle.display("민지님", korean: true), "민지님의 위키")
        XCTAssertEqual(WikiTitle.display("민지님", korean: false), "민지님's Wiki")
        XCTAssertEqual(WikiTitle.display("Brian", korean: false), "Brian's Wiki")
        XCTAssertEqual(WikiTitle.display("Brian님", korean: true), "Brian님의 위키")
    }

    func testBlankOwnerFallsBackToFirstPersonInBothLanguages() {
        for raw in ["", "   ", "\n\t "] {
            XCTAssertEqual(WikiTitle.display(raw, korean: true), "내 위키", raw.debugDescription)
            XCTAssertEqual(WikiTitle.display(raw, korean: false), "My Wiki", raw.debugDescription)
        }
    }

    func testDisplayNameTrimsWhitespaceBeforeBuildingTheTitle() {
        XCTAssertEqual(WikiTitle.display("  민지님  ", korean: true), "민지님의 위키")
        XCTAssertEqual(WikiTitle.display(" Brian ", korean: false), "Brian's Wiki")
    }

    func testOwnerLabelStaysGrammaticalMidSentence() {
        XCTAssertEqual(WikiTitle.ownerLabel("민지님", korean: true), "민지님")
        XCTAssertEqual(WikiTitle.ownerLabel("민지님", korean: false), "민지님")
        XCTAssertEqual(WikiTitle.ownerLabel("", korean: true), "나")
        XCTAssertEqual(WikiTitle.ownerLabel("", korean: false), "me")
        XCTAssertEqual(WikiTitle.ownerLabel("   ", korean: true), "나")
    }

    func testDefaultLanguageParameterFollowsTheResolver() {
        let title = WikiTitle.display("민지님")
        XCTAssertTrue(title == "민지님의 위키" || title == "민지님's Wiki", title)
    }
}
