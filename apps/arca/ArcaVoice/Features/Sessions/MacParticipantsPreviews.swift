#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import ArcaVoiceKit

@MainActor
enum MacParticipantsPreviews {
    static func render(to directory: URL) {
        let name = "Fictional Alexandria Montgomery-Worthington"
        let email = "alexandria.montgomery-worthington@example.com"
        let attendee = CalendarAttendeeInfo(email: email, displayName: name)
        let date = Date(timeIntervalSince1970: 1_800_000_000)
        let event = CalendarEventInfo(id: "fictional-participants", title: "Fictional customer research and product planning review",
                                      start: date, end: date.addingTimeInterval(1800), attendees: [attendee])
        let participants = [SessionParticipant(name: name, email: email, isSegmentSpeaker: true),
                            SessionParticipant(name: "Fictional Rowan", email: nil, isSegmentSpeaker: true)]
        for scheme in [ColorScheme.light, .dark] {
            let appearance = scheme == .light ? "light" : "dark"
            let cards: [(String, ParticipantsCard)] = [
                ("empty", .preview(participants: [])),
                ("loading", .preview(participants: [], isFetching: true)),
                ("error", .preview(participants: [], calendarError: "Fictional preview: Connect Google Calendar in Connectors to pull attendees.")),
                ("long", .preview(participants: participants, suggestedEvent: event))
            ]
            for (state, card) in cards {
                MacWindowPreviews.capture(
                    VStack { card; Spacer(minLength: 0) }.padding(16).background(ArcaTheme.bg),
                    size: NSSize(width: 480, height: 360), scheme: scheme,
                    to: directory.appendingPathComponent("mac-participant-card-\(state)-\(appearance).png"))
            }
            let requests: [(String, SpeakerEditRequest)] = [
                ("existing", SpeakerEditRequest(mode: .existing(oldName: "Fictional Rowan"), name: "Fictional Rowan", email: "", selectedSpeakerName: "Fictional Rowan")),
                ("long", SpeakerEditRequest(mode: .suggestion(attendee: attendee), name: name, email: email, selectedSpeakerName: name)),
                ("empty", SpeakerEditRequest(mode: .suggestion(attendee: attendee), name: "", email: "", selectedSpeakerName: nil))
            ]
            for (state, request) in requests {
                MacWindowPreviews.capture(
                    VStack {
                        SpeakerAssignmentPopover(request: request, speakerNames: [name, "Fictional Rowan"],
                                                 onCancel: {}, onSave: { _ in })
                            .frame(width: 320)
                        Spacer(minLength: 0)
                    }.padding(16).background(ArcaTheme.bg),
                    size: NSSize(width: 352, height: 410), scheme: scheme,
                    to: directory.appendingPathComponent("mac-speaker-assignment-\(state)-narrow-\(appearance).png"))
            }
        }
    }
}
#endif
