#if os(macOS)
import XCTest
@testable import Intelligence

final class CalendarRecordingSelectionTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func event(_ id: String, start: Double = -60, end: Double = 600,
                       attendees: Bool = true, links: [String]? = nil, location: String? = nil) -> CalendarEventInfo {
        var event = CalendarEventInfo(id: id, title: id, start: now.addingTimeInterval(start), end: now.addingTimeInterval(end),
            attendees: attendees ? [.init(email: "rowan@example.com", displayName: "Rowan Kim")] : [])
        event.conferenceLinks = links
        event.location = location
        return event
    }

    func testOnlyUnambiguousEligibleInvitationIsSelected() {
        let running = event("running")
        let next = event("next", start: 600, end: 1200)
        let tooLate = event("late", start: 601, end: 1200)
        let ended = event("ended", start: -1200, end: 0)
        let alone = event("alone", attendees: false)
        XCTAssertEqual(CalendarOverlapScorer.meetingForRecording(in: [running, tooLate, ended, alone], at: now, meetingApp: nil)?.id, "running")
        XCTAssertEqual(CalendarOverlapScorer.meetingForRecording(in: [next], at: now, meetingApp: nil)?.id, "next")
        XCTAssertNil(CalendarOverlapScorer.meetingForRecording(in: [running, next], at: now, meetingApp: nil))
        XCTAssertNil(CalendarOverlapScorer.meetingForRecording(in: [tooLate, ended, alone], at: now, meetingApp: nil))
    }

    func testUniqueAppMatchWinsButMultipleMatchesDoNot() {
        let zoom = event("zoom", links: ["https://company.zoom.us/j/123"])
        let meet = event("meet", location: "https://meet.google.com/abc-defg-hij")
        let otherZoom = event("otherZoom", links: ["https://zoom.us/j/456"])
        let locationZoom = event("locationZoom", location: "Zoom")
        let teams = event("teams", links: ["https://teams.microsoft.com/l/meetup-join/example"])
        XCTAssertEqual(CalendarOverlapScorer.meetingForRecording(in: [locationZoom, meet], at: now, meetingApp: "Zoom")?.id, "locationZoom")
        XCTAssertEqual(CalendarOverlapScorer.meetingForRecording(in: [teams, meet], at: now, meetingApp: "Teams")?.id, "teams")
        XCTAssertEqual(CalendarOverlapScorer.meetingForRecording(in: [zoom, meet], at: now, meetingApp: "Zoom")?.id, "zoom")
        XCTAssertEqual(CalendarOverlapScorer.meetingForRecording(in: [zoom, meet], at: now, meetingApp: "Google Meet")?.id, "meet")
        XCTAssertNil(CalendarOverlapScorer.meetingForRecording(in: [zoom, otherZoom, meet], at: now, meetingApp: "Zoom"))
        XCTAssertNil(CalendarOverlapScorer.meetingForRecording(in: [zoom, meet], at: now, meetingApp: "Unknown"))
        let fake = event("fake", links: ["https://zoom.us.example.com/j/123"])
        XCTAssertNil(CalendarOverlapScorer.meetingForRecording(in: [fake, meet], at: now, meetingApp: "Zoom"))
    }

    func testDetectedBrowserMeetProviderIsSharedByPrepAndRecording() {
        let zoom = event("zoom", links: ["https://zoom.us/j/123"])
        let meet = event("meet", links: ["https://meet.google.com/abc-defg-hij"])
        for label in ["Chrome meeting (Meet)", "Arc meeting (Meet)"] {
            let provider = CalendarOverlapScorer.recordingApp(forDetectionLabel: label)
            XCTAssertEqual(provider, "Google Meet")
            XCTAssertNil(CalendarOverlapScorer.meetingForRecording(in: [zoom], at: now, meetingApp: provider))
            XCTAssertEqual(CalendarOverlapScorer.meetingForRecording(in: [zoom, meet], at: now, meetingApp: provider)?.id, "meet")
        }
        XCTAssertNil(CalendarOverlapScorer.recordingApp(forDetectionLabel: "Safari meeting"))
        XCTAssertEqual(CalendarOverlapScorer.recordingApp(forDetectionLabel: "Slack Huddle"), "Slack")
    }

    func testKnownProviderMismatchIsNotAValidFallback() {
        let meet = event("meet", links: ["https://meet.google.com/synthetic"])
        let unmarked = event("unmarked", location: "Fictional room")
        XCTAssertNil(CalendarOverlapScorer.meetingForRecording(in: [meet], at: now, meetingApp: "Zoom"))
        XCTAssertFalse(CalendarOverlapScorer.isCompatible(meet, with: "FaceTime"))
        XCTAssertFalse(CalendarOverlapScorer.isCompatible(meet, with: "Slack"))
        XCTAssertFalse(CalendarOverlapScorer.isCompatible(meet, with: "Discord"))
        XCTAssertTrue(CalendarOverlapScorer.isCompatible(meet, with: nil))
        XCTAssertNil(CalendarOverlapScorer.meetingForRecording(in: [unmarked, meet], at: now, meetingApp: "Zoom"))
        XCTAssertEqual(CalendarOverlapScorer.meetingForRecording(in: [unmarked], at: now, meetingApp: "Zoom")?.id, "unmarked")
    }

    func testRecordedSessionRequiresAnUnambiguousInvitation() {
        let zoom = event("zoom", links: ["https://zoom.us/j/123"])
        let otherZoom = event("otherZoom", start: -30, links: ["https://zoom.us/j/456"])
        let meet = event("meet", links: ["https://meet.google.com/abc-defg-hij"])
        let unmarked = event("unmarked")
        let outside = event("outside", start: 700, end: 900)
        let end = now.addingTimeInterval(300)
        func selected(_ events: [CalendarEventInfo], _ app: String?) -> String? {
            CalendarOverlapScorer.meetingForRecordedSession(in: events, start: now, end: end, meetingApp: app)?.id
        }
        XCTAssertEqual(selected([zoom, unmarked, meet], "Zoom"), "zoom")
        XCTAssertNil(selected([otherZoom, zoom, meet], "Zoom"))
        XCTAssertNil(selected([meet, zoom, otherZoom], "Zoom"))
        XCTAssertNil(selected([unmarked, meet], "Zoom"))
        XCTAssertNil(selected([zoom, meet], nil))
        XCTAssertEqual(selected([outside, unmarked], "Zoom"), "unmarked")
        XCTAssertNil(selected([outside], nil))
    }

    func testReaderDropsSelfResourcesAndAccountEmailAndRetainsConferenceData() {
        let item: [String: Any] = [
            "id": "meeting", "summary": "Synthetic meeting",
            "start": ["dateTime": "2026-11-17T14:00:00Z"],
            "end": ["dateTime": "2026-11-17T15:00:00Z"],
            "organizer": ["self": true, "email": "me@example.com"],
            "attendees": [
                ["email": "display@example.com", "displayName": "Different Zoom Name", "self": true],
                ["email": "room@example.com", "resource": true],
                ["email": "ME@example.com"],
                ["email": "rowan@example.com", "displayName": "Rowan Kim"],
            ],
            "hangoutLink": "https://meet.google.com/abc-defg-hij",
            "conferenceData": ["entryPoints": [["uri": "https://company.zoom.us/j/123"]]],
            "location": "Fictional room",
        ]
        let event = ComposioCalendarReader.events(from: ["data": ["items": [item]]]).first
        XCTAssertEqual(event?.attendees.map(\.email), ["rowan@example.com"])
        XCTAssertEqual(event?.conferenceLinks, ["https://meet.google.com/abc-defg-hij", "https://company.zoom.us/j/123"])
        XCTAssertEqual(event?.location, "Fictional room")
    }

    func testSelfOnlyInviteCannotSupplyTheRemoteName() {
        let items: [[String: Any]] = [[
            "start": ["dateTime": "2026-11-17T14:00:00Z"], "end": ["dateTime": "2026-11-17T15:00:00Z"],
            "attendees": [["email": "me@example.com", "self": true]]
        ]]
        let events = ComposioCalendarReader.events(from: ["items": items])
        let date = ISO8601DateFormatter().date(from: "2026-11-17T14:30:00Z")!
        XCTAssertNil(CalendarOverlapScorer.meetingForRecording(in: events, at: date, meetingApp: "Zoom"))
    }
}
#endif
