import EventKit
import Foundation

// The precompiled calendar helper the daemon runs beside itself (Resources/harnessd/
// arca-calendar-helper, built with calendar-event.swift by copy-engine.mjs; in dev by
// build-calendar-helper.sh).
// The hosting app must hold Full Calendar Access; this helper never prompts except for
// the explicit `request-access` mode a person starts from the review form. Read access
// is never treated as consent to write: every write is one confirmed draft.
//
// Modes:
//   calendars      print {"authorization": ..., "calendars": [{id, title}...]}
//   request-access ask the person for Full Calendar Access, print the result
//   write          save one confirmed event from the JSON request on stdin, or adopt
//                  the event a lost reply already saved for the marker
//   find           read-only marker search for an uncertain outcome: {"found": false}
//                  or {"found": true, "eventId": ...}
// The write request carries the resolved draft only: title, start/end in epoch
// milliseconds, the civil date and all-day flag, the time zone and the marker URL. An
// all-day event is saved on that date in this Mac's calendar, without a time zone. No
// notes, no attendees; nothing else leaves the review.
// Exit codes: 0 ok, 65 bad request, 66 unknown calendar, 77 no access, 1 the save failed.
// Built with -parse-as-library together with calendar-event.swift.

func fail(_ code: Int32) -> Never {
    exit(code)
}

func emit(_ payload: [String: Any]) {
    FileHandle.standardOutput.write((try? JSONSerialization.data(withJSONObject: payload)) ?? Data())
}

func authorization() -> String {
    switch EKEventStore.authorizationStatus(for: .event) {
    case .fullAccess: return "fullAccess"
    case .writeOnly: return "writeOnly"
    case .denied: return "denied"
    case .restricted: return "restricted"
    default: return "notDetermined"
    }
}

let store = EKEventStore()
let mode = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : ""

func writableCalendars() -> [EKCalendar] {
    store.calendars(for: .event).filter { $0.allowsContentModifications }
}

func calendar(_ id: String) -> EKCalendar {
    let found = writableCalendars().first { $0.calendarIdentifier == id }
    guard let found else { fail(66) }
    return found
}

struct WriteRequest {
    let calendarId: String
    let title: String
    let start: Date
    let end: Date
    /// The civil day of an all-day event; nil for a timed one.
    let day: (start: Date, end: Date)?
    let timeZone: TimeZone
    let markerUrl: URL
}

func readRequest() -> WriteRequest {
    guard let data = try? JSONSerialization.jsonObject(with: FileHandle.standardInput.readDataToEndOfFile()) as? [String: Any],
          let calendarId = data["calendarId"] as? String,
          let title = data["title"] as? String,
          let date = data["date"] as? String,
          let startMs = data["startMs"] as? Int64,
          let endMs = data["endMs"] as? Int64,
          let allDay = data["allDay"] as? Bool,
          let timeZone = data["timeZone"] as? String,
          let marker = data["marker"] as? String,
          !title.isEmpty,
          startMs < endMs,
          let zone = TimeZone(identifier: timeZone),
          let markerUrl = URL(string: marker), markerUrl.scheme != nil
    else { fail(65) }
    let day = allDay ? civilDay(date, in: Calendar.current.timeZone) : nil
    if allDay && day == nil { fail(65) }
    return WriteRequest(calendarId: calendarId, title: title,
                        start: Date(timeIntervalSince1970: Double(startMs) / 1000),
                        end: Date(timeIntervalSince1970: Double(endMs) / 1000),
                        day: day, timeZone: zone, markerUrl: markerUrl)
}

@main
enum CalendarHelper {
    static func main() {
        switch mode {
        case "calendars":
            emit(["authorization": authorization(),
                  "calendars": authorization() == "fullAccess"
                    ? writableCalendars().map { ["id": $0.calendarIdentifier, "title": $0.title] }
                    : [] as [[String: String]]])
        case "request-access":
            let done = DispatchSemaphore(value: 0)
            var result = authorization()
            store.requestFullAccessToEvents { granted, _ in
                result = granted ? "fullAccess" : authorization()
                done.signal()
            }
            _ = done.wait(timeout: .now() + 120)
            emit(["authorization": result])
        case "find":
            guard authorization() == "fullAccess" else { fail(77) }
            guard let data = try? JSONSerialization.jsonObject(with: FileHandle.standardInput.readDataToEndOfFile()) as? [String: Any],
                  let calendarId = data["calendarId"] as? String,
                  let startMs = data["startMs"] as? Int64,
                  let endMs = data["endMs"] as? Int64,
                  let marker = data["marker"] as? String,
                  let markerUrl = URL(string: marker), markerUrl.scheme != nil
            else { fail(65) }
            let target = calendar(calendarId)
            let start = Date(timeIntervalSince1970: Double(startMs) / 1000)
            let end = Date(timeIntervalSince1970: Double(endMs) / 1000)
            let window = store.predicateForEvents(withStart: start.addingTimeInterval(-86400),
                                                  end: end.addingTimeInterval(86400),
                                                  calendars: [target])
            if let saved = store.events(matching: window).first(where: { $0.url == markerUrl }) {
                emit(["found": true, "eventId": saved.calendarItemIdentifier])
            } else {
                emit(["found": false])
            }
        case "write":
            guard authorization() == "fullAccess" else { fail(77) }
            let request = readRequest()
            let target = calendar(request.calendarId)
            let start = request.day?.start ?? request.start
            let end = request.day?.end ?? request.end
            // A retried key finds the event its lost reply already saved.
            let window = store.predicateForEvents(withStart: min(start, request.start).addingTimeInterval(-86400),
                                                  end: max(end, request.end).addingTimeInterval(86400),
                                                  calendars: [target])
            if let saved = store.events(matching: window).first(where: { $0.url == request.markerUrl }) {
                emit(["outcome": "adopted", "eventId": saved.calendarItemIdentifier])
                exit(0)
            }
            let event = EKEvent(eventStore: store)
            event.calendar = target
            event.title = request.title
            if let day = request.day {
                setAllDay(event, on: day)
            } else {
                setTimed(event, start: start, end: end, timeZone: request.timeZone)
            }
            event.url = request.markerUrl
            do {
                try store.save(event, span: .thisEvent)
            } catch {
                fail(1)
            }
            emit(["outcome": "created", "eventId": event.calendarItemIdentifier])
        default:
            fail(65)
        }
    }
}
