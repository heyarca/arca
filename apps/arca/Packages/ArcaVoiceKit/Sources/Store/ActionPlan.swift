import Foundation

/// One concrete thing ARCA does about an inbound message. A reply is the
/// only outbound step and waits for the user's 보내기; calendar, to-do and
/// follow-up steps are internal and run as soon as the message is triaged.
///
/// The labels are built here from the step's state, not written by the model,
/// so the card can only say "해뒀어요" after the call actually succeeded.
public struct PlanStep: Codable, Equatable, Identifiable, Sendable {
    public enum Kind: String, Codable, Sendable, CaseIterable {
        case calendar, todo, reply, followup
    }

    /// planned → running → done | failed. `needsConnection` and `skipped`
    /// never claim anything happened.
    public enum Status: String, Codable, Sendable {
        case planned, running, done, failed, needsConnection, skipped
    }

    public var kind: Kind
    public var status: Status = .planned
    /// Event title / to-do title / follow-up subject.
    public var title: String = ""
    /// "yyyy-MM-dd'T'HH:mm" (local) or "yyyy-MM-dd" for all-day.
    public var start: String?
    public var durationMinutes: Int?
    public var location: String?
    /// Event notes: contact person, what to bring, source link.
    public var notes: String?
    /// Things the user must bring or prepare (to-do steps).
    public var items: [String]?
    /// When a to-do is due or a follow-up should fire, same formats as start.
    public var due: String?
    /// Why a step was planned but not run (e.g. no time stated).
    public var skipReason: String?
    /// What the step produced: calendar event id, task uid, notification id.
    public var ref: String?
    /// URL that opens the result (calshow:, Google htmlLink).
    public var link: String?
    /// The calendar event already existed and was linked, not created.
    public var linked: Bool?
    public var error: String?
    /// Where the inbound came from ("gmail:<threadId>") — with the kind, the
    /// ledger key that stops a re-triage from repeating this step.
    public var origin: String?

    public var dedupeKey: String? { origin.map { ActionPlan.key(origin: $0, kind: kind) } }

    public var id: String { kind.rawValue }

    public init(kind: Kind, title: String = "", start: String? = nil, durationMinutes: Int? = nil,
                location: String? = nil, notes: String? = nil, items: [String]? = nil,
                due: String? = nil, skipReason: String? = nil) {
        self.kind = kind
        self.title = title
        self.start = start
        self.durationMinutes = durationMinutes
        self.location = location
        self.notes = notes
        self.items = items
        self.due = due
        self.skipReason = skipReason
    }

    public var isInternal: Bool { kind != .reply }

    // MARK: State machine — "done" only after the work succeeded.

    /// Claims the step for execution. False when it's already running, done
    /// or skipped (so a re-triage or a second surface can't run it twice).
    @discardableResult
    public mutating func begin() -> Bool {
        switch status {
        case .planned, .failed, .needsConnection:
            status = .running
            error = nil
            return true
        case .running, .done, .skipped:
            return false
        }
    }

    /// Records success. Only a running step can finish.
    public mutating func finish(ref: String?, link: String? = nil, linked: Bool = false) {
        guard status == .running else { return }
        status = .done
        self.ref = ref
        self.link = link
        self.linked = linked ? true : nil
        error = nil
    }

    public mutating func fail(_ message: String) {
        guard status == .running else { return }
        status = .failed
        error = message
    }

    public mutating func needConnection() {
        guard status == .running || status == .planned else { return }
        status = .needsConnection
    }

    public mutating func skip(_ reason: String) {
        guard status == .running || status == .planned else { return }
        status = .skipped
        skipReason = reason
    }

    // MARK: Labels (Toss tone)

    public var startDate: Date? { PlanDate.resolve(start) }
    public var dueDate: Date? { PlanDate.resolve(due) }
    public var isAllDay: Bool { PlanDate.isDateOnly(start) }

    /// What the card prints for this step. Past tense only when `.done`.
    public func label(korean: Bool = true) -> String {
        switch kind {
        case .calendar: return calendarLabel(korean)
        case .todo: return todoLabel(korean)
        case .reply: return replyLabel(korean)
        case .followup: return followupLabel(korean)
        }
    }

    /// The tappable tail ("다시 시도", "연결하기"), when there is one.
    public func actionLabel(korean: Bool = true) -> String? {
        switch status {
        case .failed where isInternal: return korean ? "다시 시도" : "Retry"
        case .needsConnection: return korean ? "연결하기" : "Connect"
        default: return nil
        }
    }

    private func when(_ korean: Bool) -> String {
        guard let date = startDate else { return "" }
        return PlanDate.display(date, allDay: isAllDay, korean: korean)
    }

    private func calendarLabel(_ k: Bool) -> String {
        switch status {
        case .done:
            if linked == true {
                return k ? "캘린더에 있던 \(when(k)) 일정과 연결해뒀어요" : "Linked the \(when(k)) event already on your calendar"
            }
            return k ? "캘린더에 \(when(k)) 일정을 등록해뒀어요" : "Added \(when(k)) to your calendar"
        case .failed: return k ? "캘린더 등록을 못 했어요" : "Couldn't add it to your calendar"
        case .needsConnection: return k ? "캘린더를 연결하면 일정도 바로 넣어둘게요" : "Connect a calendar and I'll add it right away"
        case .skipped: return skipReason ?? (k ? "시간이 적혀 있지 않아 캘린더엔 넣지 않았어요" : "No time given, so I left the calendar alone")
        case .planned, .running: return k ? "캘린더에 \(when(k)) 일정을 넣고 있어요" : "Adding \(when(k)) to your calendar"
        }
    }

    private var thingsToBring: String {
        let list = (items ?? []).filter { !$0.isEmpty }
        return list.isEmpty ? title : list.joined(separator: "·")
    }

    private func todoLabel(_ k: Bool) -> String {
        let what = thingsToBring
        switch status {
        case .done:
            if let items, !items.isEmpty {
                return k ? "\(what) 챙기기를 할 일에 넣어뒀어요" : "Added bringing \(what) to your to-dos"
            }
            return k ? "할 일에 「\(what)」 넣어뒀어요" : "Added “\(what)” to your to-dos"
        case .failed: return k ? "할 일에 넣지 못했어요" : "Couldn't add it to your to-dos"
        case .needsConnection, .planned, .running: return k ? "할 일에 「\(what)」 넣고 있어요" : "Adding “\(what)” to your to-dos"
        case .skipped: return skipReason ?? (k ? "할 일은 따로 넣지 않았어요" : "No to-do needed")
        }
    }

    private func replyLabel(_ k: Bool) -> String {
        switch status {
        case .done: return k ? "답장 보냈어요" : "Reply sent"
        case .failed: return k ? "답장을 못 보냈어요. 보내기를 누르면 다시 보낼게요" : "Couldn't send. Tap Send to retry"
        case .running: return k ? "답장 보내는 중이에요" : "Sending the reply"
        case .skipped: return k ? "답장은 보내지 않기로 했어요" : "Not replying"
        case .planned, .needsConnection: return k ? "답장은 보내기를 누르면 보낼게요" : "I'll send the reply when you tap Send"
        }
    }

    private func followupLabel(_ k: Bool) -> String {
        let day = dueDate.map { PlanDate.display($0, allDay: true, korean: k, weekday: false) } ?? ""
        switch status {
        case .done, .planned, .running:
            return k ? "회신이 없으면 \(day)에 다시 알려드릴게요" : "If there's no answer, I'll remind you on \(day)"
        case .failed: return k ? "다시 알려드릴 알림을 못 걸었어요" : "Couldn't set the follow-up reminder"
        case .needsConnection: return k ? "알림을 켜면 \(day)에 다시 알려드릴게요" : "Turn on notifications and I'll remind you on \(day)"
        case .skipped: return skipReason ?? (k ? "다시 알려드릴 일은 없어요" : "No follow-up needed")
        }
    }
}

/// An inbound's ordered plan, stored as JSON on the proposal/task (one
/// optional String column, so the SwiftData migration stays lightweight).
public enum ActionPlan {
    /// Display order: what ARCA already did, then what waits on the user,
    /// then what ARCA will do later.
    public static func ordered(_ steps: [PlanStep]) -> [PlanStep] {
        let rank: [PlanStep.Kind: Int] = [.calendar: 0, .todo: 1, .reply: 2, .followup: 3]
        return steps.enumerated()
            .sorted { (rank[$0.element.kind] ?? 9, $0.offset) < (rank[$1.element.kind] ?? 9, $1.offset) }
            .map(\.element)
    }

    public static func decode(_ json: String?) -> [PlanStep] {
        guard let json, let data = json.data(using: .utf8),
              let steps = try? JSONDecoder().decode([PlanStep].self, from: data) else { return [] }
        return steps
    }

    public static func encode(_ steps: [PlanStep]) -> String? {
        guard !steps.isEmpty, let data = try? JSONEncoder().encode(steps) else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// Builds steps from the triage tool's `plan` array. Unknown kinds and
    /// empty titles are dropped, one step per kind is kept, a calendar step
    /// without a resolvable start is kept as skipped (with the model's
    /// reason), and a reply step is added when the inbound wants a reply.
    public static func parse(_ raw: [[String: Any]], wantsReply: Bool,
                             timeZone: TimeZone = .current, reference: Date = .now) -> [PlanStep] {
        var steps: [PlanStep] = []
        var kinds = Set<PlanStep.Kind>()
        for d in raw {
            guard let kindRaw = (d["kind"] as? String)?.lowercased(),
                  let kind = PlanStep.Kind(rawValue: kindRaw == "follow_up" ? "followup" : kindRaw),
                  kind != .reply, !kinds.contains(kind) else { continue }
            let title = ((d["title"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            let items = (d["items"] as? [String])?.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
            guard !title.isEmpty || !(items ?? []).isEmpty else { continue }
            var step = PlanStep(
                kind: kind, title: title,
                start: nonEmpty(d["start"]),
                durationMinutes: d["durationMinutes"] as? Int,
                location: nonEmpty(d["location"]),
                notes: nonEmpty(d["notes"]),
                items: (items?.isEmpty ?? true) ? nil : items,
                due: nonEmpty(d["due"]),
                skipReason: nonEmpty(d["skipReason"]))
            // Normalize whatever date shape came back to the canonical form.
            if let s = step.start { step.start = PlanDate.canonical(s, timeZone: timeZone, reference: reference) }
            if let s = step.due { step.due = PlanDate.canonical(s, timeZone: timeZone, reference: reference) }
            switch kind {
            case .calendar where PlanDate.resolve(step.start, timeZone: timeZone, reference: reference) == nil:
                step.status = .skipped
                if step.skipReason == nil { step.skipReason = "시간이 적혀 있지 않아 캘린더엔 넣지 않았어요" }
            case .followup where PlanDate.resolve(step.due, timeZone: timeZone, reference: reference) == nil:
                continue
            default: break
            }
            kinds.insert(kind)
            steps.append(step)
        }
        if wantsReply { steps.append(PlanStep(kind: .reply)) }
        return ordered(steps)
    }

    /// Ledger key so re-triage never repeats a step: source + thread + kind.
    /// Falls back to a stable hash of the message when there's no thread id.
    public static func dedupeKey(source: String, thread: String, body: String, kind: PlanStep.Kind) -> String {
        key(origin: origin(source: source, thread: thread, body: body), kind: kind)
    }

    public static func origin(source: String, thread: String, body: String) -> String {
        let anchor = thread.isEmpty ? "h\(stableHash(String(body.prefix(400))))" : thread
        return "\(source):\(anchor)"
    }

    public static func key(origin: String, kind: PlanStep.Kind) -> String { "\(origin):\(kind.rawValue)" }

    /// Stamps every step with the inbound's origin.
    public static func stamped(_ steps: [PlanStep], origin: String) -> [PlanStep] {
        steps.map { var s = $0; s.origin = origin; return s }
    }

    /// FNV-1a — Swift's `hashValue` is seeded per launch and can't key a ledger.
    public static func stableHash(_ text: String) -> String {
        var hash: UInt64 = 0xcbf29ce484222325
        for byte in text.utf8 {
            hash ^= UInt64(byte)
            hash = hash &* 0x100000001b3
        }
        return String(hash, radix: 16)
    }

    /// One-line summary for a card whose reply went out
    /// ("답장 보냈어요 · 캘린더 등록 완료").
    public static func sentSummary(_ steps: [PlanStep], korean: Bool = true) -> String {
        var parts = [korean ? "답장 보냈어요" : "Reply sent"]
        for step in ordered(steps) where step.status == .done {
            switch step.kind {
            case .calendar: parts.append(korean ? "캘린더 등록 완료" : "on your calendar")
            case .todo: parts.append(korean ? "할 일 추가 완료" : "to-do added")
            case .followup, .reply: break
            }
        }
        return parts.joined(separator: " · ")
    }

    private static func nonEmpty(_ value: Any?) -> String? {
        guard let s = (value as? String)?.trimmingCharacters(in: .whitespacesAndNewlines), !s.isEmpty else { return nil }
        return s
    }
}

/// Existing calendar entries, for linking instead of creating a duplicate.
public struct PlanCalendarEntry: Sendable, Equatable {
    public var id: String
    public var title: String
    public var start: Date
    public var location: String?
    public var link: String?

    public init(id: String, title: String, start: Date, location: String? = nil, link: String? = nil) {
        self.id = id
        self.title = title
        self.start = start
        self.location = location
        self.link = link
    }
}

public enum CalendarDedupe {
    /// Same day, start within ±2h, and a similar title or location.
    public static func match(in entries: [PlanCalendarEntry], title: String, start: Date,
                             location: String?, calendar: Calendar = .current) -> PlanCalendarEntry? {
        entries.first { entry in
            calendar.isDate(entry.start, inSameDayAs: start)
                && abs(entry.start.timeIntervalSince(start)) <= 2 * 3600
                && (similar(entry.title, title) || similar(entry.location ?? "", location ?? ""))
        }
    }

    /// One contains the other, or they share a meaningful word —
    /// "한미은행 방문" vs "한미은행 서울사무소 방문 일정".
    static func similar(_ a: String, _ b: String) -> Bool {
        let x = normalize(a), y = normalize(b)
        guard !x.isEmpty, !y.isEmpty else { return false }
        if x.contains(y) || y.contains(x) { return true }
        return !words(a).isDisjoint(with: words(b))
    }

    private static func normalize(_ s: String) -> String {
        s.lowercased().filter { $0.isLetter || $0.isNumber }
    }

    private static let stopWords: Set<String> = ["일정", "미팅", "회의", "방문", "meeting", "call", "the", "with"]

    private static func words(_ s: String) -> Set<String> {
        Set(s.lowercased()
            .components(separatedBy: CharacterSet.alphanumerics.inverted)
            .filter { $0.count >= 2 && !stopWords.contains($0) })
    }
}

/// Plan dates are local wall-clock strings, resolved in the user's time zone.
public enum PlanDate {
    private static func formatter(_ format: String, _ tz: TimeZone) -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = Calendar(identifier: .gregorian)
        f.timeZone = tz
        f.dateFormat = format
        return f
    }

    public static func isDateOnly(_ string: String?) -> Bool {
        guard let string else { return false }
        return string.count == 10 && formatter("yyyy-MM-dd", .current).date(from: string) != nil
    }

    /// ISO-ish local strings first, then natural Korean ("11월 2일(월) 오전 10시").
    public static func resolve(_ string: String?, timeZone: TimeZone = .current, reference: Date = .now) -> Date? {
        guard let s = string?.trimmingCharacters(in: .whitespaces), !s.isEmpty else { return nil }
        for format in ["yyyy-MM-dd'T'HH:mm", "yyyy-MM-dd'T'HH:mm:ss", "yyyy-MM-dd HH:mm", "yyyy-MM-dd"] {
            if let date = formatter(format, timeZone).date(from: s) { return date }
        }
        if let date = ISO8601DateFormatter().date(from: s) { return date }
        return parseKorean(s, timeZone: timeZone, reference: reference)?.date
    }

    /// Rewrites any accepted shape to "yyyy-MM-dd'T'HH:mm" / "yyyy-MM-dd".
    public static func canonical(_ string: String, timeZone: TimeZone = .current, reference: Date = .now) -> String {
        let trimmed = string.trimmingCharacters(in: .whitespaces)
        if trimmed.count == 10, formatter("yyyy-MM-dd", timeZone).date(from: trimmed) != nil { return trimmed }
        for format in ["yyyy-MM-dd'T'HH:mm", "yyyy-MM-dd'T'HH:mm:ss", "yyyy-MM-dd HH:mm"] {
            if let date = formatter(format, timeZone).date(from: trimmed) {
                return formatter("yyyy-MM-dd'T'HH:mm", timeZone).string(from: date)
            }
        }
        if let date = ISO8601DateFormatter().date(from: trimmed) {
            return formatter("yyyy-MM-dd'T'HH:mm", timeZone).string(from: date)
        }
        if let korean = parseKorean(trimmed, timeZone: timeZone, reference: reference) {
            return formatter(korean.hasTime ? "yyyy-MM-dd'T'HH:mm" : "yyyy-MM-dd", timeZone).string(from: korean.date)
        }
        return trimmed
    }

    /// "11월 2일(월) 오전 10시", "11/2 오후 3시 30분", "11월 2일 14:00".
    /// The year is the reference year, rolled forward when that date is more
    /// than a month in the past (a December mail about "1월 5일").
    public static func parseKorean(_ text: String, timeZone: TimeZone = .current,
                                   reference: Date = .now) -> (date: Date, hasTime: Bool)? {
        let pattern = #"(?:(\d{4})\s*[년./-]\s*)?(\d{1,2})\s*(?:월|/|\.)\s*(\d{1,2})\s*일?\s*(?:\([^)]*\))?\s*(?:(오전|오후|낮|저녁|밤|새벽|아침)?\s*(\d{1,2})\s*(?:시|:)\s*(?:(\d{1,2})\s*분?|(반))?)?"#
        guard let regex = try? NSRegularExpression(pattern: pattern),
              let m = regex.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)) else { return nil }
        func group(_ i: Int) -> String? {
            guard let r = Range(m.range(at: i), in: text) else { return nil }
            return String(text[r])
        }
        guard let month = group(2).flatMap(Int.init), let day = group(3).flatMap(Int.init),
              (1...12).contains(month), (1...31).contains(day) else { return nil }
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = timeZone
        var comps = DateComponents()
        comps.year = group(1).flatMap(Int.init) ?? cal.component(.year, from: reference)
        comps.month = month
        comps.day = day
        var hasTime = false
        // A stated time that can't exist ("25시", "10시 75분") is no date,
        // not a silently all-day one.
        if let stated = group(5).flatMap(Int.init), stated > 24 { return nil }
        // "새벽" is 0-6 ("새벽 12시" = 0시 of that day) and "아침" is 5-11, both
        // taken as stated on that day. An hour outside that range ("새벽 9시",
        // "아침 3시") or a minute over 59 is ambiguous: keep the day, drop the
        // time, never guess.
        let early: ClosedRange<Int>? = ["새벽": 0...6, "아침": 5...11][group(4) ?? ""]
        let earlyHour = group(5).flatMap(Int.init).map { group(4) == "새벽" && $0 == 12 ? 0 : $0 }
        let earlyMinute = group(7) != nil ? 30 : (group(6).flatMap(Int.init) ?? 0)
        // "아침 11시 100분": the match stops inside a number; that is no stated time.
        let cutInNumber = Range(m.range, in: text).map { text[$0.upperBound...].first?.isNumber == true } ?? true
        if let early, let earlyHour, early.contains(earlyHour), (0...59).contains(earlyMinute), !cutInNumber {
            comps.hour = earlyHour
            comps.minute = earlyMinute
            hasTime = true
        } else if early != nil {
            comps.hour = 0
            comps.minute = 0
        } else if var hour = group(5).flatMap(Int.init), hour <= 24 {
            let meridiem = group(4)
            let stated = hour
            if let meridiem, ["오후", "저녁", "밤"].contains(meridiem), hour < 12 { hour += 12 }
            // "밤 12시" is midnight at the end of that day, not noon.
            if meridiem == "밤", stated == 12 { hour = 24 }
            if meridiem == "낮", hour < 6 { hour += 12 }
            if meridiem == "오전", hour == 12 { hour = 0 }
            comps.hour = hour
            comps.minute = group(7) != nil ? 30 : (group(6).flatMap(Int.init) ?? 0)
            guard (0...59).contains(comps.minute ?? 0) else { return nil }
            hasTime = true
        } else {
            comps.hour = 0
            comps.minute = 0
        }
        guard let first = cal.date(from: comps) else { return nil }
        if group(1) == nil, first < reference.addingTimeInterval(-31 * 86400) {
            comps.year = (comps.year ?? 0) + 1
        }
        // Calendar is lenient ("11월 31일" -> 12월 1일, "2월 30일" -> 3월 2일):
        // a day that doesn't exist in that year is no date, never another day.
        var day0 = comps
        day0.hour = 0
        day0.minute = 0
        guard let midnight = cal.date(from: day0),
              cal.component(.month, from: midnight) == month,
              cal.component(.day, from: midnight) == day,
              let date = cal.date(from: comps) else { return nil }
        return (date, hasTime)
    }

    /// "11월 2일(월) 오전 10시" / "Mon, Nov 2, 10:00 AM".
    public static func display(_ date: Date, allDay: Bool, korean: Bool = true, weekday: Bool = true,
                               timeZone: TimeZone = .current) -> String {
        let f = DateFormatter()
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = timeZone
        f.calendar = cal
        f.timeZone = timeZone
        if korean {
            f.locale = Locale(identifier: "ko_KR")
            let minute = cal.component(.minute, from: date)
            let day = weekday ? "M월 d일(E)" : "M월 d일"
            if allDay { f.dateFormat = day }
            else { f.dateFormat = minute == 0 ? "\(day) a h시" : "\(day) a h시 m분" }
        } else {
            f.locale = Locale(identifier: "en_US")
            f.dateFormat = allDay ? (weekday ? "EEE, MMM d" : "MMM d") : (weekday ? "EEE, MMM d, h:mm a" : "MMM d, h:mm a")
        }
        return f.string(from: date)
    }
}
