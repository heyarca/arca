import EventKit
import Foundation

// Pure checks of calendar-event.swift on in-memory events: no store save, no
// access request. Run by calendar-event.test.mjs.

@main
enum CalendarEventTest {
    static func main() {
        let store = EKEventStore()
        for (mac, draft) in [("Asia/Seoul", "Asia/Seoul"), ("America/Los_Angeles", "Asia/Seoul"), ("Asia/Seoul", "America/Los_Angeles")] {
            NSTimeZone.default = TimeZone(identifier: mac)!
            var calendar = Calendar(identifier: .gregorian)
            calendar.timeZone = NSTimeZone.default
            guard let day = civilDay("2026-12-24", in: calendar) else { fatalError("no day") }
            let event = EKEvent(eventStore: store)
            // The old helper's order left a time zone after the flag.
            event.timeZone = TimeZone(identifier: draft)
            setAllDay(event, on: day)
            let start = calendar.dateComponents([.year, .month, .day, .hour, .minute], from: event.startDate)
            check(event.isAllDay, "all day on a \(mac) Mac with a \(draft) draft")
            check(event.timeZone == nil, "floating on a \(mac) Mac")
            check(start == DateComponents(year: 2026, month: 12, day: 24, hour: 0, minute: 0), "starts on the civil day on a \(mac) Mac: \(start)")
            check(calendar.isDate(event.endDate, inSameDayAs: day.start), "ends on the same day on a \(mac) Mac")
        }
        check(civilDay("2026-02-30", in: Calendar.current) == nil, "rejects an impossible date")
        check(civilDay("2026-12", in: Calendar.current) == nil, "rejects a partial date")
        let timed = EKEvent(eventStore: store)
        let start = Date(timeIntervalSince1970: 1_797_656_400)
        setTimed(timed, start: start, end: start.addingTimeInterval(5400), timeZone: TimeZone(identifier: "Asia/Seoul")!)
        check(!timed.isAllDay && timed.timeZone?.identifier == "Asia/Seoul" && timed.startDate == start, "a timed event keeps its instant and zone")
        print("calendar-event: ok")
    }

    static func check(_ condition: Bool, _ what: String) {
        if !condition {
            FileHandle.standardError.write(Data("calendar-event: failed: \(what)\n".utf8))
            exit(1)
        }
    }
}
