import EventKit
import Foundation

// How the calendar helper sets a confirmed event's times. No store access here.

/// The civil day `YYYY-MM-DD` (a Gregorian date, whatever calendar the Mac
/// shows) as midnight to the next midnight in `timeZone`; nil when it is not a
/// real date.
func civilDay(_ date: String, in timeZone: TimeZone) -> (start: Date, end: Date)? {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = timeZone
    let parts = date.split(separator: "-", omittingEmptySubsequences: false).map { Int($0) }
    guard parts.count == 3, let year = parts[0], let month = parts[1], let day = parts[2],
          let start = calendar.date(from: DateComponents(year: year, month: month, day: day)),
          calendar.dateComponents([.year, .month, .day], from: start) == DateComponents(year: year, month: month, day: day),
          let end = calendar.date(byAdding: .day, value: 1, to: start)
    else { return nil }
    return (calendar.startOfDay(for: start), end)
}

/// An all-day event floats on its civil day in the Mac's own calendar. It
/// carries no time zone, and `isAllDay` goes last: a time zone set after it
/// turns the event back into a timed one.
func setAllDay(_ event: EKEvent, on day: (start: Date, end: Date)) {
    event.startDate = day.start
    event.endDate = day.end
    event.timeZone = nil
    event.isAllDay = true
}

/// A timed event keeps the instants and the zone the person reviewed.
func setTimed(_ event: EKEvent, start: Date, end: Date, timeZone: TimeZone) {
    event.startDate = start
    event.endDate = end
    event.timeZone = timeZone
}
