#if os(macOS)
import XCTest
@testable import ArcaVoiceCore

final class ParticipantEmailSelectionTests: XCTestCase {
    func testTypedAddressSelectedButCalendarAddressRequiresConsent() {
        XCTAssertTrue(MeetingParticipant(name: "Rowan", email: "rowan@example.com", origin: .typed).isInitiallySelectedForEmail)
        XCTAssertFalse(MeetingParticipant(name: "Juniper", email: "juniper@example.com", origin: .calendar).isInitiallySelectedForEmail)
        XCTAssertFalse(MeetingParticipant(name: "No address").isInitiallySelectedForEmail)
    }

    func testCalendarEmailAddedToTypedNameStillRequiresConsent() throws {
        let typed = MeetingParticipant(name: "Rowan")
        let calendar = MeetingParticipant(name: "Rowan", email: "rowan@example.com", origin: .calendar)
        let merged = [typed].merging([calendar])
        XCTAssertEqual(merged.first?.origin, .typed)
        XCTAssertEqual(merged.first?.emailOrigin, .calendar)
        XCTAssertFalse(try XCTUnwrap(merged.first).isInitiallySelectedForEmail)
        let restored = try JSONDecoder().decode([MeetingParticipant].self, from: JSONEncoder().encode(merged))
        XCTAssertFalse(try XCTUnwrap(restored.first).isInitiallySelectedForEmail)
    }

    func testLegacyCalendarAddressRemainsUnselectedAfterTypedNameMerge() throws {
        let data = Data(#"{"name":"Rowan","email":"rowan@example.com","origin":"calendar"}"#.utf8)
        let legacy = try JSONDecoder().decode(MeetingParticipant.self, from: data)
        XCTAssertFalse(legacy.isInitiallySelectedForEmail)
        let merged = [legacy].merging([MeetingParticipant(name: "Rowan")])
        XCTAssertEqual(merged.first?.origin, .typed)
        XCTAssertFalse(try XCTUnwrap(merged.first).isInitiallySelectedForEmail)
    }

    func testTypedNameDoesNotConfirmExistingCalendarAddress() throws {
        let calendar = MeetingParticipant(name: "Rowan", email: "rowan@example.com", origin: .calendar)
        let merged = [calendar].merging([MeetingParticipant(name: "Rowan")])
        XCTAssertEqual(merged.first?.origin, .typed)
        XCTAssertEqual(merged.first?.emailOrigin, .calendar)
        XCTAssertFalse(try XCTUnwrap(merged.first).isInitiallySelectedForEmail)
    }

    func testLegacyTypedAddressKeepsExistingDefault() throws {
        let data = Data(#"{"name":"Rowan","email":"rowan@example.com","origin":"typed"}"#.utf8)
        let legacy = try JSONDecoder().decode(MeetingParticipant.self, from: data)
        XCTAssertTrue(legacy.isInitiallySelectedForEmail)
    }

    func testExistingTypedAddressRemainsSelectedWhenCalendarMatches() throws {
        let typed = MeetingParticipant(name: "Rowan", email: "rowan@example.com")
        let calendar = MeetingParticipant(name: "Rowan", email: "rowan@example.com", origin: .calendar)
        XCTAssertTrue(try XCTUnwrap([typed].merging([calendar]).first).isInitiallySelectedForEmail)
    }
}
#endif
