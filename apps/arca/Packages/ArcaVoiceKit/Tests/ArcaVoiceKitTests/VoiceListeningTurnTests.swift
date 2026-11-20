import ArcaVoiceCore
import XCTest

final class VoiceListeningTurnTests: XCTestCase {
    func testRetryKeepsTurnActiveAndInvalidatesOldAttempt() throws {
        var turn = VoiceListeningTurn()
        let first = try XCTUnwrap(turn.start())
        let retry = try XCTUnwrap(turn.retry(first))
        XCTAssertNotEqual(retry, first)
        XCTAssertEqual(turn.activeAttempt, retry)
        XCTAssertNil(turn.start())
        XCTAssertNil(turn.retry(first))
        XCTAssertNil(turn.retry(retry))
        XCTAssertEqual(turn.activeAttempt, retry)
    }

    func testStopDuringRetryPreventsRestartAndAllowsNewTurn() throws {
        var turn = VoiceListeningTurn()
        let first = try XCTUnwrap(turn.start())
        let oldPending = try XCTUnwrap(turn.retry(first))
        turn.stop()
        XCTAssertNil(turn.activeAttempt)
        XCTAssertNil(turn.retry(oldPending))
        let newAttempt = try XCTUnwrap(turn.start())
        XCTAssertNotEqual(oldPending, newAttempt)
        XCTAssertNotNil(turn.retry(newAttempt))
    }
}
