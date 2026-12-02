import Foundation
import SwiftData
import ArcaVoiceCore

/// How autonomously ARCA may act on the user's behalf. Ascending trust.
/// Stored as the app's global setting AND used to gate whether a task is
/// "tossable" (ARCA can run it in the background without asking).
public enum AutonomyLevel: Int, Codable, Sendable, CaseIterable, Comparable {
    case off = 0            // ARCA never acts on its own
    case readOnly = 1       // gather/summarize/draft only — no outbound actions
    case draftComms = 2     // + prepare messages/emails as drafts (not sent)
    case sendRoutine = 3    // + send routine comms, schedule, file things
    case fullDelegate = 4   // + act end-to-end on most tasks ("arca it")

    public static func < (lhs: AutonomyLevel, rhs: AutonomyLevel) -> Bool {
        lhs.rawValue < rhs.rawValue
    }

    public var label: String {
        switch self {
        case .off: return L("Off (suggestions only)", ko: "끄기 (제안만)")
        case .readOnly: return L("Read & organize only", ko: "읽기·정리만")
        case .draftComms: return L("Draft only", ko: "초안까지만")
        case .sendRoutine: return L("Handle routine tasks and send", ko: "반복되는 일은 알아서 처리")
        case .fullDelegate: return L("Full delegation (arca it)", ko: "완전 위임 (arca it)")
        }
    }

    public var detail: String {
        switch self {
        case .off:
            return L("Arca won't act on its own. It only suggests.",
                     ko: "Arca는 직접 움직이지 않아요. 제안만 해요.")
        case .readOnly:
            return L("Only gathers, summarizes and researches. Sends nothing out.",
                     ko: "정보를 모으고 요약하고 찾아보기만 해요. 밖으로 보내는 일은 하지 않아요.")
        case .draftComms:
            return L("Writes email and message drafts. You send them yourself.",
                     ko: "메일과 메시지 초안까지만 써요. 보내기는 직접 해주세요.")
        case .sendRoutine:
            return L("Handles routine replies, scheduling and filing on its own. Sends routine documents, like a business registration, and tells you after.",
                     ko: "반복되는 답장, 일정, 정리는 알아서 해요. 사업자등록증 같은 서류 요청은 보내고 나서 알려줘요.")
        case .fullDelegate:
            return L("Handles most tasks from start to finish.",
                     ko: "대부분의 일을 끝까지 알아서 해요.")
        }
    }

    /// The current level (kept in sync with UserDefaults by the app).
    /// NOTE: a missing key reads as integer 0, which is a VALID rawValue
    /// (.off) — so an unset value must be detected explicitly or every
    /// engine-side autonomy check silently lands on "never act".
    public static var current: AutonomyLevel {
        guard UserDefaults.standard.object(forKey: "autonomyLevel") != nil else {
            return .readOnly
        }
        return AutonomyLevel(rawValue: UserDefaults.standard.integer(forKey: "autonomyLevel")) ?? .readOnly
    }
}

/// ARCA's own judgment of when a task needs to happen — assigned by the
/// classifier alongside the autonomy call, used to order the quest log.
public enum TaskUrgency: String, Codable, Sendable, CaseIterable {
    case now        // blocking or deadline-critical — do first
    case today      // should happen before the day ends
    case soon       // this week
    case someday    // no real time pressure

    /// Sort order: most urgent first.
    public var rank: Int {
        switch self {
        case .now: return 0
        case .today: return 1
        case .soon: return 2
        case .someday: return 3
        }
    }

    public var label: String {
        switch self {
        case .now: return L("지금", "Now")
        case .today: return L("오늘", "Today")
        case .soon: return L("곧", "Soon")
        case .someday: return L("언젠가", "Someday")
        }
    }
}

public enum TaskState: String, Codable, Sendable {
    case open, tossed, running, done, needsUser, failed
    /// Deleted by the user. Kept as a tombstone (not hard-deleted) so relay
    /// merge propagates the deletion instead of resurrecting the task from
    /// the other device; pruned after a week.
    case trashed
}

/// The kind of action a task requires — sets the minimum autonomy level ARCA
/// needs before it may "toss" (auto-run) the task.
public enum TaskActionKind: String, Codable, Sendable {
    case research       // read-only lookup/summary → readOnly
    case draft          // prepare a message/doc → draftComms
    case send           // send/schedule/file → sendRoutine
    case broad          // multi-step, ambiguous → fullDelegate
    case manual         // inherently needs the user (a decision, a meeting)

    public var minimumAutonomy: AutonomyLevel {
        switch self {
        case .research: return .readOnly
        case .draft: return .draftComms
        case .send: return .sendRoutine
        case .broad: return .fullDelegate
        case .manual: return .off // never auto; .off means "never tossable"
        }
    }

    public var isManual: Bool { self == .manual }
}

@Model
public final class TodoTask {
    /// Stable cross-device identity for relay sync.
    public var uid: UUID = UUID()
    public var title: String = ""
    public var detail: String = ""
    public var createdAt: Date = Date.now
    /// Last local mutation — relay merge is last-writer-wins on ties.
    public var updatedAt: Date = Date.now
    public var stateRaw: String = "open"
    public var actionKindRaw: String = "manual"
    public var urgencyRaw: String = "soon"
    /// ARCA's one-line reasoning for the autonomy judgment (why tossable or not).
    public var autonomyRationale: String = ""
    /// Result/log after ARCA runs it.
    public var resultMarkdown: String?
    /// Where it came from: user, zone (a captured notification), iphone, mac…
    public var sourceRaw: String = "user"
    /// When this needs to be done, if known (meeting action items carry one;
    /// user tasks get one when stated). Drives the D-day chip.
    public var dueAt: Date?
    /// The action plan of the inbound this task came from (`[PlanStep]` as
    /// JSON) — what ARCA already did and what it will do next.
    public var planJSON: String?

    public var state: TaskState {
        get { TaskState(rawValue: stateRaw) ?? .open }
        set { stateRaw = newValue.rawValue }
    }
    public var actionKind: TaskActionKind {
        get { TaskActionKind(rawValue: actionKindRaw) ?? .manual }
        set { actionKindRaw = newValue.rawValue }
    }
    public var urgency: TaskUrgency {
        get { TaskUrgency(rawValue: urgencyRaw) ?? .soon }
        set { urgencyRaw = newValue.rawValue }
    }

    public init(title: String, detail: String = "", actionKind: TaskActionKind = .manual,
                autonomyRationale: String = "", source: String = "user", createdAt: Date = .now) {
        self.uid = UUID()
        self.title = title
        self.detail = detail
        self.createdAt = createdAt
        self.updatedAt = createdAt
        self.stateRaw = TaskState.open.rawValue
        self.actionKindRaw = actionKind.rawValue
        self.autonomyRationale = autonomyRationale
        self.resultMarkdown = nil
        self.sourceRaw = source
    }

    /// Whether ARCA may auto-run this at the current (or given) autonomy level.
    public func isTossable(at level: AutonomyLevel = .current) -> Bool {
        guard !actionKind.isManual, level != .off else { return false }
        return level >= actionKind.minimumAutonomy
    }

    /// Mark the record as locally mutated (call after any user/agent change).
    public func touch() { updatedAt = .now }

    /// How far along the task's lifecycle a state is — merge keeps the winner.
    public static func rank(of state: TaskState) -> Int {
        switch state {
        case .open: return 0
        case .tossed: return 1
        case .running: return 2
        case .needsUser, .failed: return 3
        case .done: return 4
        case .trashed: return 5   // a deletion beats everything
        }
    }
}

// MARK: - Hand-off to ARCA on the Mac mini

/// "ARCA한테 시키기": the phone is the remote, the always-on Mac mini runs the
/// work. Contract on the relay (no schema change):
/// - `sourceRaw` starts with `arca:` (e.g. `arca:meeting:<session>`) — the Mac
///   mini pickup (`pickle_pickup.py`) dispatches open `arca:*` tasks to the
///   Hermes ARCA agent exactly once.
/// - `autonomyRationale` is non-empty, so a Mac running the ARCA app never
///   classifies or auto-runs it (`runRelayedTasks` only takes empty ones).
/// - The Mac mini writes `running` when it starts, then `done`, `needsUser`
///   (waiting on approval) or `failed` — all higher merge ranks than `open`,
///   so its writes always win the relay merge.
extension TodoTask {
    public static let macMiniHandoffPrefix = "arca:"

    public var isMacMiniHandoff: Bool { sourceRaw.hasPrefix(Self.macMiniHandoffPrefix) }

    /// Still with the Mac mini (sent, or being worked on).
    public var isHandoffInFlight: Bool {
        isMacMiniHandoff && (state == .open || state == .running || state == .tossed)
    }

    /// Marks this task for the Mac mini. The caller saves and syncs.
    public func handToMacMini() {
        if !isMacMiniHandoff { sourceRaw = Self.macMiniHandoffPrefix + sourceRaw }
        state = .open
        autonomyRationale = L("Mac mini Arca가 처리", "Arca on the Mac mini handles this")
        touch()
    }
}

/// Wire format for the relay (JSON in the arca-brain repo).
public struct TaskWire: Codable, Sendable {
    public var uid: UUID
    public var title: String
    public var detail: String
    public var createdAt: Date
    public var updatedAt: Date
    public var stateRaw: String
    public var actionKindRaw: String
    /// Optional so relay payloads written before urgency existed still decode.
    public var urgencyRaw: String?
    public var autonomyRationale: String
    public var resultMarkdown: String?
    public var sourceRaw: String

    public init(_ task: TodoTask) {
        uid = task.uid
        title = task.title
        detail = task.detail
        createdAt = task.createdAt
        updatedAt = task.updatedAt
        stateRaw = task.stateRaw
        actionKindRaw = task.actionKindRaw
        urgencyRaw = task.urgencyRaw
        autonomyRationale = task.autonomyRationale
        resultMarkdown = task.resultMarkdown
        sourceRaw = task.sourceRaw
    }

    /// Copies the wire's fields onto a local record (identity excluded).
    public func apply(to task: TodoTask) {
        task.title = title
        task.detail = detail
        task.createdAt = createdAt
        task.updatedAt = updatedAt
        task.stateRaw = stateRaw
        task.actionKindRaw = actionKindRaw
        if let urgencyRaw { task.urgencyRaw = urgencyRaw }
        task.autonomyRationale = autonomyRationale
        task.resultMarkdown = resultMarkdown
        task.sourceRaw = sourceRaw
    }
}

/// A persisted line in the running conversation with ARCA (for the hover log).
@Model
public final class ChatLogEntry {
    public var roleRaw: String
    public var text: String
    public var createdAt: Date
    /// Conversation this turn belongs to. Older rows migrate into "legacy".
    public var conversationId: String = "legacy"
    /// Optional project grouping for the companion home chat rail.
    public var projectName: String?
    /// Optional for lightweight migration of existing local conversations.
    public var libraryMessageID: String?
    public var libraryThreadID: String?
    /// Optional attached image (a screenshot the turn was about), JPEG.
    public var imageData: Data?
    /// Task cards this turn carried (TodoTask uids, comma-separated), so a
    /// reopened chat shows the same live cards.
    public var taskUIDs: String?

    public init(role: String, text: String, conversationId: String = UUID().uuidString,
                projectName: String? = nil, imageData: Data? = nil, taskUIDs: [UUID] = [],
                createdAt: Date = .now) {
        self.roleRaw = role
        self.text = text
        self.conversationId = conversationId
        self.projectName = projectName
        self.imageData = imageData
        self.taskUIDs = taskUIDs.isEmpty ? nil : taskUIDs.map(\.uuidString).joined(separator: ",")
        self.createdAt = createdAt
    }

    public var taskIDs: [UUID] {
        (taskUIDs ?? "").split(separator: ",").compactMap { UUID(uuidString: String($0)) }
    }
}

public enum TaskStepKind: String, Codable, Sendable {
    case plan, step, draft, done, failed, interrupted, cancelled, sending, sendUnconfirmed
}

/// One line in a task's work log — what ARCA did and when. Local to the
/// device that ran the task; the relay only carries the task itself.
@Model
public final class TaskStep {
    public var taskUID: UUID = UUID()
    public var at: Date = Date.now
    public var text: String = ""
    public var kindRaw: String = "step"

    public var kind: TaskStepKind {
        get { TaskStepKind(rawValue: kindRaw) ?? .step }
        set { kindRaw = newValue.rawValue }
    }

    public init(taskUID: UUID, text: String, kind: TaskStepKind = .step, at: Date = .now) {
        self.taskUID = taskUID
        self.text = text
        self.kindRaw = kind.rawValue
        self.at = at
    }
}
