import EventKit
import Foundation
import ArcaVoiceKit

enum CalendarProvider: String {
    case apple, google
}

/// Which calendar ARCA writes to — and reads, so it never adds a meeting the
/// user already has. Chosen once in Settings → 연결 → 캘린더 (or onboarding);
/// until then plan steps say "캘린더를 연결하면 일정도 바로 넣어둘게요".
@MainActor
@Observable
final class CalendarConnection {
    static let shared = CalendarConnection()
    private static let defaultsKey = "calendarProvider"

    var provider: CalendarProvider? {
        didSet { UserDefaults.standard.set(provider?.rawValue, forKey: Self.defaultsKey) }
    }
    private(set) var appleStatus: EKAuthorizationStatus = EKEventStore.authorizationStatus(for: .event)
    private(set) var googleConnected = false

    private init() {
        provider = UserDefaults.standard.string(forKey: Self.defaultsKey).flatMap(CalendarProvider.init)
    }

    var appleConnected: Bool { appleStatus == .fullAccess || appleStatus == .writeOnly }
    /// Full access lets ARCA read the day for dedupe; write-only can't.
    var appleCanRead: Bool { appleStatus == .fullAccess }

    var isConnected: Bool {
        switch provider {
        case .apple: return appleConnected
        case .google: return googleConnected
        case nil: return false
        }
    }

    func refresh() async {
        appleStatus = EKEventStore.authorizationStatus(for: .event)
        googleConnected = await AmbientOps.shared.hasAccount("googlecalendar")
        // Installs from before this screen existed keep the calendar they had.
        if provider == nil {
            if appleConnected { provider = .apple } else if googleConnected { provider = .google }
        }
    }

    @discardableResult
    func connectApple() async -> Bool {
        let granted = (try? await EKEventStore().requestFullAccessToEvents()) ?? false
        appleStatus = EKEventStore.authorizationStatus(for: .event)
        if granted { provider = .apple }
        return granted
    }

    func useGoogle() {
        guard googleConnected else { return }
        provider = .google
    }
}

/// One door to the user's calendar: Google Calendar through Composio when
/// that's the chosen connection, the system calendar via EventKit otherwise.
/// Shared by chat calendar actions, action items and action-plan steps.
@MainActor
enum CalendarEventCreator {
    struct Created {
        var id: String
        var link: String?
    }

    @discardableResult
    static func create(title: String, start: Date, durationMinutes: Int = 60,
                       location: String? = nil, description: String = "") async throws -> String {
        try await createEvent(title: title, start: start, allDay: false, durationMinutes: durationMinutes,
                              location: location, notes: description, alarms: []).id
    }

    /// Creates the event. `alarms` are offsets before the start in seconds
    /// (EventKit only — Google applies the calendar's default reminders).
    static func createEvent(title: String, start: Date, allDay: Bool, durationMinutes: Int,
                            location: String?, notes: String, alarms: [TimeInterval]) async throws -> Created {
        let connection = CalendarConnection.shared
        if connection.provider == .google || (connection.provider == nil && ComposioCalendar.fromArcaConfig() != nil) {
            return try await createGoogle(title: title, start: start, allDay: allDay,
                                          durationMinutes: durationMinutes, location: location, notes: notes)
        }
        let store = EKEventStore()
        if !connection.appleConnected {
            let granted = try await store.requestWriteOnlyAccessToEvents()
            guard granted else { throw CalendarCreateError.accessDenied }
        }
        let resolvedStart = allDay ? Calendar.current.startOfDay(for: start) : ComposioCalendar.eventStart(for: start)
        let event = EKEvent(eventStore: store)
        event.title = title
        event.notes = notes.isEmpty ? nil : notes
        event.location = location
        event.isAllDay = allDay
        event.startDate = resolvedStart
        event.endDate = allDay
            ? resolvedStart.addingTimeInterval(86_400)
            : resolvedStart.addingTimeInterval(TimeInterval(max(durationMinutes, 5) * 60))
        for offset in alarms { event.addAlarm(EKAlarm(relativeOffset: -offset)) }
        event.calendar = store.defaultCalendarForNewEvents
        try store.save(event, span: .thisEvent)
        return Created(id: event.eventIdentifier ?? UUID().uuidString, link: calshowLink(resolvedStart))
    }

    /// Events on the same day, for linking instead of duplicating. nil when
    /// the connected calendar can't be read (write-only access, API error) —
    /// the caller then relies on its own ledger.
    static func events(onDayOf date: Date) async -> [PlanCalendarEntry]? {
        let dayStart = Calendar.current.startOfDay(for: date)
        let dayEnd = dayStart.addingTimeInterval(86_400)
        let connection = CalendarConnection.shared
        if connection.provider == .google {
            let iso = ISO8601DateFormatter()
            guard let data = try? await AmbientOps.shared.execute(
                "GOOGLECALENDAR_EVENTS_LIST", toolkit: "googlecalendar",
                arguments: ["calendarId": "primary", "timeMin": iso.string(from: dayStart),
                            "timeMax": iso.string(from: dayEnd), "singleEvents": true,
                            "orderBy": "startTime", "maxResults": 50,
                            "timeZone": TimeZone.current.identifier]) else { return nil }
            let items = (data["items"] as? [[String: Any]])
                ?? ((data["response_data"] as? [String: Any])?["items"] as? [[String: Any]]) ?? []
            return items.compactMap { item in
                guard let info = ComposioCalendarReader.events(from: ["items": [item]]).first else { return nil }
                return PlanCalendarEntry(id: info.id, title: info.title, start: info.start,
                                         location: item["location"] as? String, link: item["htmlLink"] as? String)
            }
        }
        guard connection.appleCanRead else { return nil }
        let store = EKEventStore()
        let predicate = store.predicateForEvents(withStart: dayStart, end: dayEnd, calendars: nil)
        return store.events(matching: predicate).map {
            PlanCalendarEntry(id: $0.eventIdentifier ?? UUID().uuidString, title: $0.title ?? "",
                              start: $0.startDate, location: $0.location, link: calshowLink($0.startDate))
        }
    }

    static func calshowLink(_ date: Date) -> String {
        "calshow:\(Int(date.timeIntervalSinceReferenceDate))"
    }

    private static func createGoogle(title: String, start: Date, allDay: Bool, durationMinutes: Int,
                                     location: String?, notes: String) async throws -> Created {
        // Composio's GOOGLECALENDAR_CREATE_EVENT: naive local start plus an
        // IANA timezone. It has no all-day flag, so an all-day step lands at
        // 09:00 for an hour.
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = .current
        formatter.dateFormat = "yyyy-MM-dd'T'HH:mm:ss"
        let resolved = allDay
            ? (Calendar.current.date(bySettingHour: 9, minute: 0, second: 0, of: start) ?? start)
            : ComposioCalendar.eventStart(for: start)
        let minutes = allDay ? 60 : max(durationMinutes, 5)
        var arguments: [String: Any] = [
            "calendar_id": "primary",
            "summary": title,
            "description": notes,
            "start_datetime": formatter.string(from: resolved),
            "timezone": TimeZone.current.identifier,
            "event_duration_hour": minutes / 60,
            "event_duration_minutes": minutes % 60,
        ]
        if let location, !location.isEmpty { arguments["location"] = location }
        let data = try await AmbientOps.shared.execute("GOOGLECALENDAR_CREATE_EVENT", toolkit: "googlecalendar",
                                                       arguments: arguments)
        let event = (data["response_data"] as? [String: Any]) ?? (data["event"] as? [String: Any]) ?? data
        guard let id = event["id"] as? String, !id.isEmpty else {
            throw ComposioCalendar.CalendarError.tool("created event id missing")
        }
        return Created(id: id, link: event["htmlLink"] as? String)
    }

    enum CalendarCreateError: LocalizedError {
        case accessDenied

        var errorDescription: String? {
            switch self {
            case .accessDenied: return L("캘린더 접근이 꺼져 있어요", "Calendar access denied")
            }
        }
    }
}
