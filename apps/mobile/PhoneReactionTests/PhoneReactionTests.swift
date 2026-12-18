import XCTest
import ArcaVoiceKit

final class PhoneReactionTests: XCTestCase {
    // The same cases as desktop `src/test/reaction.test.ts`, so the two stay in step.
    func testMatchesTheDesktopRules() {
        let cases: [(String, PhoneReaction)] = [
            ("yo", .wave), ("thanks!", .heart), ("고마워", .heart), ("build the release", .bolt),
            ("이거 만들어줘", .bolt), ("why is it slow?", .think), ("the login is broken", .wrench),
            ("ㅋㅋ 대박", .laugh), ("this is perfect", .fire), ("ok", .eyes),
            // first rule wins, as on the desktop
            ("thanks, can you fix it?", .heart),
            // JS `\b` is ASCII-only: Korean next to a keyword still counts as a boundary
            ("bug가 났어", .wrench), ("HELLO there", .wave), ("what now?\n", .think),
            // a keyword inside a longer word does not
            ("rerun", .eyes), ("typo", .eyes),
        ]
        for (text, expected) in cases { XCTAssertEqual(PhoneReaction.of(text), expected, text) }
    }

    func testEveryReactionHasASymbolAndFollowsTheLanguage() {
        ArcaLanguageResolver.apply(.korean)
        XCTAssertEqual(PhoneReaction.heart.label, "Arca의 반응: 하트")
        ArcaLanguageResolver.apply(.english)
        XCTAssertEqual(PhoneReaction.eyes.label, "Arca’s reaction: eyes on it")
        XCTAssertEqual(Set(PhoneReaction.allCases.map(\.symbol)).count, PhoneReaction.allCases.count)
    }
}
