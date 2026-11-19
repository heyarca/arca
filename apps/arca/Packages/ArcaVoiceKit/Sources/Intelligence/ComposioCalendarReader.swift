import Foundation
import ArcaVoiceCore

public struct CalendarAttendeeInfo: Sendable, Codable, Equatable, Hashable {
    public var email: String
    public var displayName: String?

    public init(email: String, displayName: String? = nil) {
        self.email = email
        self.displayName = displayName
    }
}

public struct CalendarEventInfo: Sendable, Codable, Equatable, Identifiable {
    public var id: String
    public var title: String
    public var start: Date
    public var end: Date
    public var attendees: [CalendarAttendeeInfo]
    #if os(macOS)
    public var conferenceLinks: [String]?
    public var location: String?
    #endif

    public init(id: String = UUID().uuidString, title: String, start: Date, end: Date,
                attendees: [CalendarAttendeeInfo] = []) {
        self.id = id
        self.title = title
        self.start = start
        self.end = end
        self.attendees = attendees
    }
}

public enum CalendarOverlapScorer {
    #if os(macOS)
    private enum ConferenceProvider: String {
        case zoom = "Zoom", meet = "Google Meet", teams = "Teams", facetime = "FaceTime"
        case webex = "Webex", slack = "Slack", discord = "Discord"

        init?(app: String) {
            switch app.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
            case "zoom": self = .zoom
            case "google meet", "chrome meeting (meet)", "arc meeting (meet)": self = .meet
            case "teams", "microsoft teams": self = .teams
            case "facetime": self = .facetime
            case "webex", "cisco webex": self = .webex
            case "slack", "slack huddle": self = .slack
            case "discord": self = .discord
            default: return nil
            }
        }

        init?(link: String) {
            if let app = Self(app: link) { self = app; return }
            guard let host = URL(string: link.trimmingCharacters(in: .whitespacesAndNewlines))?.host?.lowercased() else { return nil }
            func belongs(to domain: String) -> Bool { host == domain || host.hasSuffix("." + domain) }
            if belongs(to: "zoom.us") || belongs(to: "zoomgov.com") { self = .zoom }
            else if host == "meet.google.com" { self = .meet }
            else if ["teams.microsoft.com", "teams.live.com", "teams.cloud.microsoft"].contains(host) { self = .teams }
            else if host == "facetime.apple.com" { self = .facetime }
            else if belongs(to: "webex.com") { self = .webex }
            else if belongs(to: "slack.com") { self = .slack }
            else if host == "discord.com" || host == "discord.gg" { self = .discord }
            else { return nil }
        }
    }

    public static func recordingApp(forDetectionLabel label: String) -> String? {
        ConferenceProvider(app: label)?.rawValue
    }

    private static func providers(for event: CalendarEventInfo) -> Set<ConferenceProvider> {
        let links = (event.conferenceLinks ?? []) + [event.location].compactMap { $0 }
        return Set(links.compactMap(ConferenceProvider.init(link:)))
    }

    public static func isCompatible(_ event: CalendarEventInfo, with meetingApp: String?) -> Bool {
        guard let meetingApp, let provider = ConferenceProvider(app: meetingApp) else { return true }
        let providers = providers(for: event)
        return providers.isEmpty || providers.contains(provider)
    }

    /// Picks a unique compatible invitation, not evidence of who joined.
    public static func meetingForRecording(in events: [CalendarEventInfo], at now: Date,
                                           meetingApp: String?) -> CalendarEventInfo? {
        let candidates = events.filter {
            !$0.attendees.isEmpty && $0.end > now && $0.start <= now.addingTimeInterval(10 * 60)
        }
        return uniqueCompatibleInvitation(in: candidates, meetingApp: meetingApp)
    }

    public static func meetingForRecordedSession(in events: [CalendarEventInfo], start: Date, end: Date,
                                                  meetingApp: String?) -> CalendarEventInfo? {
        let candidates = events.filter { overlapSeconds(event: $0, start: start, end: end) > 0 }
        return uniqueCompatibleInvitation(in: candidates, meetingApp: meetingApp)
    }

    private static func uniqueCompatibleInvitation(in candidates: [CalendarEventInfo],
                                                    meetingApp: String?) -> CalendarEventInfo? {
        if let meetingApp, let provider = ConferenceProvider(app: meetingApp) {
            let matches = candidates.filter { providers(for: $0).contains(provider) }
            if matches.count == 1 { return matches[0] }
        }
        guard candidates.count == 1, let candidate = candidates.first,
              isCompatible(candidate, with: meetingApp) else { return nil }
        return candidate
    }
    #endif

    public static func overlapSeconds(event: CalendarEventInfo, start: Date, end: Date) -> TimeInterval {
        let lower = max(event.start.timeIntervalSinceReferenceDate, start.timeIntervalSinceReferenceDate)
        let upper = min(event.end.timeIntervalSinceReferenceDate, end.timeIntervalSinceReferenceDate)
        return max(0, upper - lower)
    }

    public static func bestEvent(overlapping events: [CalendarEventInfo],
                                 start: Date,
                                 end: Date) -> CalendarEventInfo? {
        events
            .map { ($0, overlapSeconds(event: $0, start: start, end: end)) }
            .filter { $0.1 > 0 }
            .max { lhs, rhs in
                if lhs.1 == rhs.1 { return lhs.0.start > rhs.0.start }
                return lhs.1 < rhs.1
            }?
            .0
    }

    /// The meeting a recording starting *now* most likely belongs to.
    ///
    /// Distinct from `bestEvent`, which maximizes overlap with a window and is
    /// right for attributing a finished recording. At the moment someone presses
    /// record, the all-day event they're nominally inside would win on overlap
    /// while the 2pm call they're actually joining hasn't technically started —
    /// so this prefers whatever is running now, shortest first, and otherwise
    /// looks a little way ahead.
    public static func currentOrNext(in events: [CalendarEventInfo],
                                     at now: Date,
                                     lookahead: TimeInterval = 15 * 60) -> CalendarEventInfo? {
        let running = events.filter { $0.start <= now && $0.end > now }
        if let tightest = running.min(by: {
            ($0.end.timeIntervalSince($0.start)) < ($1.end.timeIntervalSince($1.start))
        }) { return tightest }

        return events
            .filter { $0.start > now && $0.start.timeIntervalSince(now) <= lookahead }
            .min { $0.start < $1.start }
    }
}

/// Reads Google Calendar events through the Composio connection in
/// ~/.arca/connections.json. GOOGLECALENDAR_EVENTS_LIST was runtime-verified
/// via GET /api/v3/tools/GOOGLECALENDAR_EVENTS_LIST: its arguments use Google
/// API-style camelCase names including calendarId, timeMin, timeMax, timeZone,
/// singleEvents, orderBy, maxResults, and maxAttendees.
public struct ComposioCalendarReader: Sendable {
    private let apiKey: String
    private let userId: String
    private let connectedAccountId: String
    private let endpoint = URL(string: "\(ArcaCloud.composioBase)/tools/execute/GOOGLECALENDAR_EVENTS_LIST")!

    public init(apiKey: String, userId: String, connectedAccountId: String) {
        self.apiKey = apiKey
        self.userId = userId
        self.connectedAccountId = connectedAccountId
    }

    public static func fromArcaConfig() -> ComposioCalendarReader? {
        guard let connections = ArcaConfig.loadConnections(),
              let apiKey = connections.composioApiKey, !apiKey.isEmpty,
              let calendarAccount = connections.connectedAccounts?["GOOGLECALENDAR"],
              !calendarAccount.isEmpty else {
            return nil
        }
        return ComposioCalendarReader(apiKey: apiKey, userId: connections.userId,
                                      connectedAccountId: calendarAccount)
    }

    public func eventsOverlapping(start: Date, end: Date) async throws -> [CalendarEventInfo] {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]

        var request = URLRequest(url: endpoint)
        request.httpMethod = "POST"
        request.setValue(apiKey, forHTTPHeaderField: "x-api-key")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let body: [String: Any] = [
            "connected_account_id": connectedAccountId,
            "user_id": userId,
            "arguments": [
                "calendarId": "primary",
                "timeMin": formatter.string(from: start),
                "timeMax": formatter.string(from: end),
                "timeZone": TimeZone.current.identifier,
                "singleEvents": true,
                "orderBy": "startTime",
                "maxResults": 20,
                "maxAttendees": 50,
            ] as [String: Any],
        ]
        let payload = try JSONSerialization.data(withJSONObject: body)
        let (data, response) = try await ArcaConnectorAuthorization.data(for: request, body: payload)
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let message = String(data: data, encoding: .utf8) ?? ""
            throw CalendarReaderError.http((response as? HTTPURLResponse)?.statusCode ?? 0,
                                           String(message.prefix(300)))
        }
        guard let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw CalendarReaderError.tool("malformed response")
        }
        if let successful = json["successful"] as? Bool, successful == false {
            let message = ((json["error"] as? [String: Any])?["message"] as? String)
                ?? (json["error"] as? String) ?? "tool error"
            throw CalendarReaderError.tool(message)
        }

        let events = Self.events(from: json)
        return events.filter { CalendarOverlapScorer.overlapSeconds(event: $0, start: start, end: end) > 0 }
    }

    public static func events(from json: [String: Any]) -> [CalendarEventInfo] {
        let items = ((json["data"] as? [String: Any])?["items"] as? [[String: Any]])
            ?? ((json["data"] as? [String: Any])?["response_data"] as? [String: Any])?["items"] as? [[String: Any]]
            ?? (json["items"] as? [[String: Any]])
            ?? []
        return items.compactMap(event(from:))
    }

    private static func event(from item: [String: Any]) -> CalendarEventInfo? {
        guard let start = date(from: item["start"] as? [String: Any], isEnd: false),
              let end = date(from: item["end"] as? [String: Any], isEnd: true) else {
            return nil
        }
        #if os(macOS)
        let accountEmails = [item["organizer"], item["creator"]]
            .compactMap { $0 as? [String: Any] }
            .filter { $0["self"] as? Bool == true }
            .compactMap { ($0["email"] as? String)?.lowercased() }
        #endif
        let attendees = (item["attendees"] as? [[String: Any]] ?? []).compactMap { attendee -> CalendarAttendeeInfo? in
            #if os(macOS)
            guard attendee["self"] as? Bool != true,
                  attendee["resource"] as? Bool != true else { return nil }
            #endif
            guard let email = (attendee["email"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !email.isEmpty else { return nil }
            #if os(macOS)
            guard !accountEmails.contains(email.lowercased()) else { return nil }
            #endif
            let displayName = (attendee["displayName"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
            return CalendarAttendeeInfo(email: email, displayName: displayName?.isEmpty == false ? displayName : nil)
        }
        let event = CalendarEventInfo(
            id: (item["id"] as? String) ?? UUID().uuidString,
            title: (item["summary"] as? String) ?? "Calendar event",
            start: start,
            end: end,
            attendees: attendees
        )
        #if os(macOS)
        var eventWithConference = event
        eventWithConference.conferenceLinks = [item["hangoutLink"] as? String].compactMap { $0 }
            + ((item["conferenceData"] as? [String: Any])?["entryPoints"] as? [[String: Any]] ?? [])
                .compactMap { $0["uri"] as? String }
        eventWithConference.location = item["location"] as? String
        return eventWithConference
        #else
        return event
        #endif
    }

    private static func date(from object: [String: Any]?, isEnd: Bool) -> Date? {
        guard let object else { return nil }
        let iso = ISO8601DateFormatter()
        iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let value = object["dateTime"] as? String {
            return iso.date(from: value) ?? ISO8601DateFormatter().date(from: value)
        }
        if let value = object["date"] as? String {
            let formatter = DateFormatter()
            formatter.locale = Locale(identifier: "en_US_POSIX")
            formatter.timeZone = TimeZone(secondsFromGMT: 0)
            formatter.dateFormat = "yyyy-MM-dd"
            guard let day = formatter.date(from: value) else { return nil }
            return isEnd ? day : day
        }
        return nil
    }

    public enum CalendarReaderError: Error, LocalizedError {
        case http(Int, String)
        case tool(String)

        public var errorDescription: String? {
            switch self {
            case .http(let status, let body): return "Calendar lookup failed (HTTP \(status)): \(body)"
            case .tool(let message): return "Calendar lookup failed: \(message)"
            }
        }
    }
}
