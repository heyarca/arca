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

    func testPlannedNameOnlyRowDisplaysUnambiguousRememberedAddressWithoutAdoptingIt() throws {
        let planned = MeetingParticipant(name: "Rowan", origin: .typed)
        let rows = MacSessionParticipant.rows(speakerNames: ["ROWAN"], planned: [planned],
                                              remembered: [("Rowan", "rowan@example.invalid")])
        XCTAssertEqual(rows.count, 1)
        let row = try XCTUnwrap(rows.first)
        XCTAssertEqual(row.email, "rowan@example.invalid")
        XCTAssertEqual(row.origin, .typed)
        XCTAssertNil(row.emailOrigin, "The speaker record has no stored address provenance")
        XCTAssertNil(row.emailForEditing, "Saving an unchanged planned row must not adopt a remembered address")
        XCTAssertEqual(row.plannedParticipantID, planned.id)
        XCTAssertTrue(row.isSegmentSpeaker)
        XCTAssertNil(planned.email)
    }

    func testParticipantDisplayDoesNotJoinAmbiguousOrConflictingSameNameRows() throws {
        let noAddress = MeetingParticipant(name: "Rowan")
        let planned = MeetingParticipant(name: "Rowan", email: "new@example.invalid", origin: .calendar)
        let remembered = [("Rowan", Optional("old@example.invalid"))]
        let rows = MacSessionParticipant.rows(speakerNames: ["Rowan"], planned: [noAddress, planned], remembered: remembered)
        XCTAssertEqual(rows.map(\.email), ["old@example.invalid", nil, "new@example.invalid"])
        XCTAssertEqual(rows.map(\.isSegmentSpeaker), [true, false, false])
        XCTAssertEqual(Set(rows.map(\.id)).count, rows.count)
        XCTAssertEqual(rows.last?.emailOrigin, .calendar)
        XCTAssertEqual(rows.last?.emailForEditing, "new@example.invalid")

        let ambiguous = MacSessionParticipant.rows(speakerNames: ["Rowan"], planned: [noAddress],
            remembered: remembered + [("ROWAN", "second@example.invalid")])
        XCTAssertEqual(ambiguous.count, 2)
        XCTAssertTrue(ambiguous.allSatisfy { $0.email == nil })
        let sameAddress = MacSessionParticipant.rows(speakerNames: ["Alias"], planned: [planned],
            remembered: [("Alias", "NEW@example.invalid")])
        XCTAssertEqual(sameAddress.count, 1)
        XCTAssertTrue(try XCTUnwrap(sameAddress.first).isSegmentSpeaker)
        XCTAssertEqual(sameAddress.first?.emailOrigin, .calendar)
    }

    func testExplicitPlannedAddressWinsOverUnselectedRememberedRecommendation() throws {
        let typed = MeetingParticipant(name: "Typed contact", email: "ADDRESS@example.invalid")
        let remembered = [MeetingParticipant(name: "Rowan", email: "address@example.invalid"),
                          MeetingParticipant(name: "ROWAN", email: "different@example.invalid")]
        for order in [remembered, Array(remembered.reversed())] {
            let options = MeetingEmailRecipient.options(planned: [typed], remembered: order,
                fallback: "address@example.invalid", fallbackName: "Default")
            let result = try XCTUnwrap(options.first { $0.id == "address@example.invalid" })
            XCTAssertEqual(result.name, typed.name)
            XCTAssertTrue(result.isInitiallySelected)
            XCTAssertFalse(result.isFallback)
            XCTAssertFalse(try XCTUnwrap(options.first { $0.id == "different@example.invalid" }).isInitiallySelected)
        }
    }

    func testCalendarVetoWinsInBothOrdersAndFallbackCannotReenableConflictedAddress() throws {
        let typed = MeetingParticipant(name: "Typed contact", email: "ADDRESS@example.invalid")
        let calendar = MeetingParticipant(name: "Calendar contact", email: "address@example.invalid", origin: .calendar)
        let remembered = [MeetingParticipant(name: "Rowan", email: "address@example.invalid"),
                          MeetingParticipant(name: "ROWAN", email: "different@example.invalid"),
                          MeetingParticipant(name: "Unconflicted label", email: "ADDRESS@example.invalid")]
        for order in [remembered, Array(remembered.reversed())] {
            let fallbackOnly = MeetingEmailRecipient.options(planned: [], remembered: order,
                fallback: "ADDRESS@example.invalid", fallbackName: "Default")
            XCTAssertTrue(fallbackOnly.allSatisfy { !$0.isInitiallySelected })
            XCTAssertTrue(fallbackOnly.allSatisfy { !$0.isFallback })
            for planned in [[typed, calendar], [calendar, typed]] {
                let options = MeetingEmailRecipient.options(planned: planned, remembered: order,
                    fallback: "address@example.invalid", fallbackName: "Default")
                let result = try XCTUnwrap(options.first { $0.id == "address@example.invalid" })
                XCTAssertTrue(result.isCalendar)
                XCTAssertFalse(result.isInitiallySelected)
            }
        }
        let soleDefault = MeetingEmailRecipient.options(planned: [], remembered: [],
            fallback: "address@example.invalid", fallbackName: "Default")
        XCTAssertTrue(try XCTUnwrap(soleDefault.first).isInitiallySelected)
        XCTAssertTrue(try XCTUnwrap(soleDefault.first).isFallback)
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
