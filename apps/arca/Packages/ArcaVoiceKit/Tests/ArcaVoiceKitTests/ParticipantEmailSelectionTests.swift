#if os(macOS)
import XCTest
@testable import ArcaVoiceCore
import Store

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

    func testRemovingAnInvitationFromStoredParticipantsKeepsTypedNameAndTranscript() throws {
        let session = RecordingSession(title: "Synthetic meeting", source: .macMeeting, directoryName: "fixture")
        let typed = MeetingParticipant(name: "Rowan")
        let attached = MeetingParticipant(name: "Rowan", email: "rowan@example.invalid", origin: .calendar)
        let calendarOnly = MeetingParticipant(name: "Juniper", email: "juniper@example.invalid", origin: .calendar)
        let keep = MeetingParticipant(name: "Ash", email: "ash@example.invalid")
        session.participants = [typed, keep].merging([attached, calendarOnly])
        session.segments = [StoredSegment(text: "Synthetic utterance", start: 0, end: 1,
            channel: .systemAudio, speakerKey: "Juniper", isFinal: true)]

        session.participants = session.participants.removingCalendarFields(for: [attached.id, calendarOnly.id])

        XCTAssertEqual(session.participants, [typed, keep])
        XCTAssertEqual(session.segments.first?.speakerKey, "Juniper")
    }

    func testEditingCalendarSuggestionChangesOnlyEditedFieldProvenance() throws {
        let suggestion = MeetingParticipant(name: "Juniper", email: "juniper@example.invalid", origin: .calendar)
        let renamed = suggestion.editing(name: "Juniper Vale", email: "JUNIPER@example.invalid")
        XCTAssertEqual(renamed.origin, .typed)
        XCTAssertTrue(renamed.isCalendarAddress)
        let readdressed = suggestion.editing(name: "Juniper", email: "juniper.new@example.invalid")
        XCTAssertEqual(readdressed.origin, .calendar)
        XCTAssertEqual(readdressed.emailOrigin, .typed)
        XCTAssertFalse(readdressed.isCalendarAddress)
    }

    func testActualRecipientOptionsRequireSelectionForSameNameConflictAndCalendarDuplicate() {
        let planned = [MeetingParticipant(name: "Rowan", email: "rowan.new@example.invalid", origin: .calendar),
                       MeetingParticipant(name: "Ash", email: "ash@example.invalid")]
        let remembered = [MeetingParticipant(name: "ROWAN", email: "rowan.old@example.invalid"),
                          MeetingParticipant(name: "Other label", email: "ROWAN.NEW@example.invalid")]
        let options = MeetingEmailRecipient.options(planned: planned, remembered: remembered,
            fallback: "rowan.new@example.invalid", fallbackName: "Default")
        XCTAssertEqual(Set(options.map(\.id)), ["rowan.new@example.invalid", "rowan.old@example.invalid", "ash@example.invalid"])
        XCTAssertEqual(options.filter(\.isInitiallySelected).map(\.id), ["ash@example.invalid"])
        XCTAssertEqual(options.filter(\.isCalendar).map(\.id), ["rowan.new@example.invalid"])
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
