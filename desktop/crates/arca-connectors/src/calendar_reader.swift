import EventKit
import Foundation

// The hosting process must already have Full Calendar Access. This reader never prompts.
guard EKEventStore.authorizationStatus(for: .event) == .fullAccess else {
    exit(77)
}
let store = EKEventStore()
let now = Date()
let predicate = store.predicateForEvents(
    withStart: now.addingTimeInterval(-7 * 86400),
    end: now.addingTimeInterval(30 * 86400),
    calendars: nil
)
let events = store.events(matching: predicate).filter { $0.status != .canceled }
func identity(_ attendee: EKParticipant) -> [String: String] {
    let email = attendee.url.scheme == "mailto" ? String(attendee.url.absoluteString.dropFirst(7)) : ""
    return ["name": attendee.name ?? email, "email": email]
}
let output: [[String: Any]] = events.map { event in
    let start = Int64(event.startDate.timeIntervalSince1970 * 1000)
    let occurrence = Int64((event.occurrenceDate ?? event.startDate).timeIntervalSince1970 * 1000)
    let id = event.calendarItemIdentifier
    let recorder = event.attendees?.first(where: { $0.isCurrentUser })
    return [
        "id": event.hasRecurrenceRules ? "\(id)/\(occurrence)" : id,
        "account": event.calendar.calendarIdentifier,
        "title": event.title ?? "",
        "start": start,
        "end": Int64(event.endDate.timeIntervalSince1970 * 1000),
        "recorder": recorder.map(identity) ?? [:],
        "participants": (event.attendees ?? []).filter {
            !$0.isCurrentUser && $0.participantStatus != .declined
                && $0.participantType != .room && $0.participantType != .resource
        }.map(identity)
    ]
}
FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: output))
