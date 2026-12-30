import Foundation

// What the notch shows, computed from the daemon's own JSON. The thread rules are a port of
// apps/desktop/src/data/threadStatus.ts so the notch and the sidebar never disagree.

public enum ThreadStatus: String, Equatable, Sendable {
    case approval, input, working, connecting, failed, plan, completed

    /// The person has to act: answer, approve, look at a failure or a plan.
    public var needsYou: Bool { self == .approval || self == .input || self == .failed || self == .plan }
    public var busy: Bool { self == .working || self == .connecting }
}

/// One sidebar row, only the fields the notch reads. Every field is optional: phone chats and old
/// caches carry fewer of them.
public struct ThreadRow: Decodable, Equatable, Sendable {
    public struct Request: Decodable, Equatable, Sendable { public var kind: String?; public var createdAt: String? }
    public struct Run: Decodable, Equatable, Sendable {
        public var status: String?
        public var requestedAt: String?
        public var startedAt: String?
        public var completedAt: String?
    }
    public struct Lineage: Decodable, Equatable, Sendable {
        public var relationshipToParent: String?
        public var sideChat: Bool?
        public var workflowStep: Bool?
    }
    public var id: String
    public var title: String?
    public var status: String?
    public var pendingRuntimeRequest: Request?
    public var latestRun: Run?
    public var lastVisitedAt: String?
    public var lastActivity: String?
    public var updatedAt: String?
    public var interactionMode: String?
    public var hasActionableProposedPlan: Bool?
    public var blockedOnThreadWait: Bool?
    public var lineage: Lineage?
    public var archived: Bool?
    public var snoozedUntil: String?
    public var snoozedAt: String?
    /// The newest visible message in one line (newer daemons only).
    public var lastLine: String?
}

private let working: Set<String> = ["running", "working", "streaming", "busy", "waiting"]
private let connecting: Set<String> = ["preparing", "queued", "starting", "pending"]

/// ISO 8601 with or without fractional seconds, like `Date.parse` in the renderer.
public func parseDate(_ value: String?) -> Date? {
    guard let value, !value.isEmpty else { return nil }
    let plain = ISO8601DateFormatter()
    if let date = plain.date(from: value) { return date }
    let fractional = ISO8601DateFormatter()
    fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    return fractional.date(from: value)
}

extension ThreadRow {
    /// Subagents, side chats and workflow steps live inside their parent, never on their own.
    public var listed: Bool {
        guard let lineage else { return true }
        return lineage.relationshipToParent != "subagent" && lineage.sideChat != true && lineage.workflowStep != true
    }

    var unseenFailure: Bool {
        guard let run = latestRun, run.status == "failed" else { return false }
        guard lastVisitedAt != nil else { return true }
        guard let failed = parseDate(run.completedAt ?? run.startedAt ?? run.requestedAt),
              let visited = parseDate(lastVisitedAt) else { return true }
        return failed > visited
    }

    /// A run finished after the last visit. With no visit on record the thread is old news.
    var unseenCompletion: Bool {
        guard let run = latestRun, let completed = parseDate(run.completedAt),
              !["interrupted", "cancelled", "failed"].contains(run.status ?? "") else { return false }
        guard lastVisitedAt != nil else { return false }
        guard let visited = parseDate(lastVisitedAt) else { return true }
        return completed > visited
    }

    public var threadStatus: ThreadStatus? {
        if let request = pendingRuntimeRequest, let kind = request.kind, kind != "auth_refresh" {
            return kind == "user_input" ? .input : .approval
        }
        let state = (status ?? "").lowercased()
        if working.contains(state) && blockedOnThreadWait != true { return .working }
        if connecting.contains(state) { return .connecting }
        if unseenFailure { return .failed }
        if interactionMode == "plan" && hasActionableProposedPlan == true && !working.contains(state) { return .plan }
        if unseenCompletion { return .completed }
        return nil
    }

    /// Snoozed until its wake time, unless it raised its hand since (T3 threadRaisedHandWhileSnoozed).
    public func snoozed(now: Date) -> Bool {
        guard let until = parseDate(snoozedUntil), until > now else { return false }
        if let kind = pendingRuntimeRequest?.kind, kind != "user_input", kind != "auth_refresh" { return false }
        let at = parseDate(snoozedAt)
        if pendingRuntimeRequest?.kind == "user_input" {
            guard let at, let asked = parseDate(pendingRuntimeRequest?.createdAt), asked <= at else { return false }
        }
        if latestRun?.status == "failed" {
            guard let at else { return false }
            if let failed = parseDate(latestRun?.completedAt), failed > at { return false }
        }
        return true
    }
}

/// Decodes the thread list, skipping a row that does not parse instead of losing the whole list.
public func decodeThreads(_ data: Data) -> [ThreadRow]? {
    struct Lossy: Decodable {
        let row: ThreadRow?
        init(from decoder: Decoder) throws { row = try? ThreadRow(from: decoder) }
    }
    guard let rows = try? JSONDecoder().decode([Lossy].self, from: data) else { return nil }
    return rows.compactMap(\.row)
}

/// `/v3/chat/threads/{id}`, only what says the thread waits on the person. The engine's thread
/// list leaves `pendingRuntimeRequest` empty for persisted threads, so a running thread's own
/// detail is the place an approval or a question shows.
public struct ThreadWaits: Decodable, Equatable, Sendable {
    private struct Item: Decodable, Equatable, Sendable { init(from decoder: Decoder) throws {} }
    private var pendingApprovals: [Item]?
    private var pendingQuestions: [Item]?
    public var status: ThreadStatus? {
        if pendingApprovals?.isEmpty == false { return .approval }
        if pendingQuestions?.isEmpty == false { return .input }
        return nil
    }
}

public struct MeetingRow: Decodable, Equatable, Sendable {
    public var id: String
    /// Milliseconds since 1970.
    public var createdAt: Double
    public var phase: String
    public var title: String?
    public var tldr: String?
}

public struct MeetingPromise: Decodable, Equatable, Sendable {
    public struct Promise: Decodable, Equatable, Sendable { public var who: String; public var what: String; public var due: String? }
    /// The meeting the promise was made in.
    public var id: String
    public var promise: Promise
}

public struct MeetingIndex: Decodable, Equatable, Sendable {
    public var meetings: [MeetingRow]
    public var promises: [MeetingPromise]
}

/// `/v3/meetings/capture/status`.
public struct Capture: Decodable, Equatable, Sendable {
    public var phase: String
    public var elapsedMs: Double
    /// The meeting this recording becomes: a new id is a new recording.
    public var sessionId: String?
    /// False while only the microphone is recorded; system audio can still join. Missing before the
    /// microphone is heard, and from older daemons.
    public var systemAudio: Bool?
    /// The microphone has delivered nothing but digital silence for ten seconds. The recording goes on.
    /// Older daemons leave it out.
    public var microphoneSilent: Bool?
    /// What the recording is missing, the worst first: without sound there may be nothing to keep.
    public var hints: [CaptureHint] {
        (microphoneSilent == true ? [.microphoneSilent] : []) + (systemAudio == false ? [.microphoneOnly] : [])
    }
    public var starting: Bool { phase == "starting" }
    /// Waiting for a microphone that was unplugged or paused by the person: the clock stands still.
    public var waiting: Bool { phase == "paused" || phase == "recovering" }
    /// Record was clicked and the daemon does not know of it yet: macOS may still ask for the microphone.
    public static let requested = Capture(phase: "starting", elapsedMs: 0)
    /// The recorder is busy with a recording, from the click on Record until its audio is saved.
    public var active: Bool { ["starting", "recording", "paused", "recovering", "stopping"].contains(phase) }
}

/// What a running recording is missing.
public enum CaptureHint: Hashable, Sendable { case microphoneSilent, microphoneOnly }

/// Why a recording could not start, as the shell names it (recordingRefusal.ts).
public enum RecordFailure: String, Equatable, Sendable {
    case microphoneDenied, microphoneMissing, microphoneBusy, startFailed
}

/// `/v3/meetings/{id}/share`: `shared` stays null until the person approved the notes.
public struct ShareState: Decodable, Equatable, Sendable {
    public struct Shared: Decodable, Equatable, Sendable { public var approvedAt: Double? }
    public var shared: Shared?
    public var gmail: Bool?
    public var slack: Bool?
    public var awaitingApproval: Bool { shared?.approvedAt == nil }
    public var canSend: Bool { gmail == true || slack == true }
}

/// The finished meeting that may still need an "approve to send": the newest complete one from the
/// last 12 hours. Older notes stop asking; they are still one click away in Memory.
public func notesCandidate(_ meetings: [MeetingRow], now: Date) -> MeetingRow? {
    meetings
        .filter { $0.phase == "complete" && now.timeIntervalSince1970 * 1000 - $0.createdAt < 12 * 3600 * 1000 }
        .max { $0.createdAt < $1.createdAt }
}

/// A meeting that ended and whose notes are not ready yet: the newest one still being worked on.
/// `phase` is the daemon's own (queued, downloading, transcribing, writing, saving). A transcript
/// that waits for the person (`transcriptReady`) and a failure are not "working".
public func notesWorking(_ meetings: [MeetingRow], now: Date) -> MeetingRow? {
    let working: Set<String> = ["queued", "downloading", "transcribing", "writing", "saving"]
    return meetings
        .filter { working.contains($0.phase) && (0..<43_200_000).contains(now.timeIntervalSince1970 * 1000 - $0.createdAt) }
        .max { $0.createdAt < $1.createdAt }
}

public enum Mood: String, Equatable, Sendable { case idle, thinking, needsYou, celebrate, listening }

public struct RunItem: Equatable, Sendable {
    public var id: String
    public var title: String?
    public var status: ThreadStatus
}

/// The sidebar's main chat, as the notch shows it.
public struct MainChat: Equatable, Sendable {
    public var id: String
    public var title: String?
    public var lastLine: String?
    /// nil while it rests.
    public var status: ThreadStatus?
}

public struct NotchSnapshot: Equatable, Sendable {
    public var mood: Mood = .idle
    /// Workers: what runs, waits or just finished, the main chat left out. At most `maxWorkers`.
    public var runs: [RunItem] = []
    public var main: MainChat?
    public var needs = 0
    public var busy = 0
    public var done = 0
    public var capture: Capture?
    /// A meeting that ended and whose notes are still being written ("회의록 정리 중").
    public var notesWorking: MeetingRow?
    /// A finished meeting whose notes wait for the approve-to-send click.
    public var notesReady: MeetingRow?
    public var canSendNotes = false
    public init() {}
}

/// The whole notch state. Face: needs-you, then recording, then thinking, then a fresh result.
/// `asking` holds what a running thread's detail said it waits for; it wins over the list's status.
public let maxWorkers = 5

public func snapshot(threads: [ThreadRow], asking: [String: ThreadStatus] = [:], mainId: String? = nil, capture: Capture?, notes: MeetingRow?, share: ShareState?, working: MeetingRow? = nil, now: Date) -> NotchSnapshot {
    var out = NotchSnapshot()
    if let mainId, let row = threads.first(where: { $0.id == mainId }) {
        out.main = MainChat(id: row.id, title: row.title, lastLine: row.lastLine, status: asking[row.id] ?? row.threadStatus)
    }
    let rows = threads.filter { $0.listed && $0.archived != true && !$0.snoozed(now: now) }
        .compactMap { row in (asking[row.id] ?? row.threadStatus).map { (row, $0) } }
    func rank(_ s: ThreadStatus) -> Int { s.needsYou ? 0 : s.busy ? 1 : 2 }
    let ordered = rows.enumerated().sorted { a, b in
        let (ra, rb) = (rank(a.element.1), rank(b.element.1))
        if ra != rb { return ra < rb }
        let (da, db) = (parseDate(a.element.0.lastActivity ?? a.element.0.updatedAt), parseDate(b.element.0.lastActivity ?? b.element.0.updatedAt))
        if da != db { return (da ?? .distantPast) > (db ?? .distantPast) }
        return a.offset < b.offset
    }
    out.runs = ordered.filter { $0.element.0.id != mainId }.prefix(maxWorkers).map { RunItem(id: $0.element.0.id, title: $0.element.0.title, status: $0.element.1) }
    out.needs = rows.filter { $0.1.needsYou }.count
    out.busy = rows.filter { $0.1.busy }.count
    out.done = rows.filter { $0.1 == .completed }.count
    out.capture = capture?.active == true ? capture : nil
    if let notes, let share, share.awaitingApproval {
        out.notesReady = notes
        out.canSendNotes = share.canSend
    }
    out.notesWorking = working
    out.mood = out.needs > 0 ? .needsYou : out.capture != nil ? .listening : out.busy > 0 || working != nil ? .thinking : out.done > 0 ? .celebrate : .idle
    return out
}

// MARK: To-dos: the Actions place's open asks and promises (apps/desktop/src/data/todos.ts), shortest list first.

/// `GET /v3/chat/asks`: Arca's own tracked promises from chats.
public struct AskRow: Decodable, Equatable, Sendable {
    public var id: String
    public var threadId: String
    public var action: String
    public var state: String
    public var dueLocalDate: String?
    /// Milliseconds since 1970.
    public var createdAt: Double?
    public var overdue: Bool?
}

/// `GET /v3/memory`, only the promises the person owes.
public struct PromiseIndex: Decodable, Equatable, Sendable {
    public struct Source: Decodable, Equatable, Sendable { public var threadId: String?; public var occurredAt: Double? }
    public struct Promise: Decodable, Equatable, Sendable {
        public var id: String
        public var promisorId: String
        public var action: String
        public var status: String
        public var dueAt: Double?
        public var dueLocalDate: String?
        public var source: Source?
    }
    public var ownerId: String
    public var promises: [Promise]
}

public struct TodoItem: Equatable, Sendable {
    public enum Kind: String, Equatable, Sendable { case ask, promise }
    public var kind: Kind
    public var id: String
    /// The chat it came from; nil opens the Actions place instead.
    public var threadId: String?
    public var title: String
    /// YYYY-MM-DD, local.
    public var dueDay: String?
    public var overdue: Bool
    public var createdAt: Double
    public var key: String { "\(kind.rawValue):\(id)" }
}

public let maxTodos = 5

/// YYYY-MM-DD in the current time zone.
public func localDay(_ date: Date, calendar: Calendar = .current) -> String {
    let c = calendar.dateComponents([.year, .month, .day], from: date)
    return String(format: "%04d-%02d-%02d", c.year ?? 0, c.month ?? 0, c.day ?? 0)
}

/// Open asks and open promises, overdue first, then the nearest due day, then the newest.
/// `done` holds keys already checked off here, so a row leaves before the next read.
public func todos(asks: [AskRow], index: PromiseIndex?, done: Set<String> = [], now: Date) -> [TodoItem] {
    let today = localDay(now)
    var items: [TodoItem] = asks.filter { $0.state == "open" || $0.state == "deferred" }.map {
        TodoItem(kind: .ask, id: $0.id, threadId: $0.threadId, title: $0.action, dueDay: $0.dueLocalDate,
                 overdue: $0.overdue ?? false, createdAt: $0.createdAt ?? 0)
    }
    if let index {
        for p in index.promises where p.promisorId == index.ownerId && p.status == "open" {
            let due = p.dueLocalDate ?? p.dueAt.map { localDay(Date(timeIntervalSince1970: $0 / 1000)) }
            // ponytail: the due day is compared in this Mac's zone, not the promise's own (todos.ts isOverdue).
            let overdue = p.dueAt.map { $0 < now.timeIntervalSince1970 * 1000 } ?? due.map { $0 < today } ?? false
            items.append(TodoItem(kind: .promise, id: p.id, threadId: p.source?.threadId, title: p.action, dueDay: due,
                                  overdue: overdue, createdAt: p.source?.occurredAt ?? 0))
        }
    }
    let sorted = items.filter { !done.contains($0.key) && !$0.title.isEmpty }.enumerated().sorted { a, b in
        let (x, y) = (a.element, b.element)
        if x.overdue != y.overdue { return x.overdue }
        switch (x.dueDay, y.dueDay) {
        case let (l?, r?) where l != r: return l < r
        case (_?, nil): return true
        case (nil, _?): return false
        default: break
        }
        if x.createdAt != y.createdAt { return x.createdAt > y.createdAt }
        return a.offset < b.offset
    }
    return sorted.prefix(maxTodos).map(\.element)
}

/// The body that sends one line to the main chat: `POST /v3/chat/threads/{id}/messages`, as the
/// window's composer sends it (a main chat turn carries `captain`). A busy thread queues it.
public func mainMessageBody(text: String, messageId: String, busy: Bool) -> Data? {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty, trimmed.utf8.count <= 8 * 1024 else { return nil }
    var object: [String: Any] = ["text": trimmed, "messageId": messageId, "selection": ["captain": true]]
    if busy { object["dispatchMode"] = ["type": "queue_after_active"] }
    return try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
}
