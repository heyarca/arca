import Foundation
import SwiftData
import ArcaVoiceKit

/// One screen's worth of Actions-tab data, derived from the live store.
/// Pure derivation, no UI: the phone tab, the receipt screen and the macOS
/// render previews all read the same board.
@MainActor
struct ActionsBoard {

    /// A card in the "확인이 필요해요" section — anything that stops until
    /// the owner answers.
    enum NeedsYou: Identifiable {
        case proposal(ReplyProposal)   // drafted reply waiting for 보내기 (or a failed send)
        case draftTask(TodoTask)       // needsUser: the deliverable is ready to review
        case failedTask(TodoTask)      // a run or send that failed
        case manualTask(TodoTask)      // the owner's own open to-do

        var id: UUID {
            switch self {
            case .proposal(let p): return p.uid
            case .draftTask(let t), .failedTask(let t), .manualTask(let t): return t.uid
            }
        }
    }

    /// A meeting and everything that grew out of it — the project card with
    /// the follow-up timeline. Tasks link back through `sourceRaw`
    /// "meeting:<directoryName>"; items another participant owns never became
    /// tasks and close the loop from the notes.
    struct Project: Identifiable {
        let session: RecordingSession
        /// The draft/send follow-up that drives the draft and send steps.
        let primary: TodoTask?
        /// Open meeting work the timeline doesn't already stand for.
        let openTasks: [TodoTask]
        /// Action items another participant owns (stayed in the notes).
        let others: [MeetingNotes.ActionItem]

        var id: String { session.directoryName }
        var meetingSource: String { "meeting:\(session.directoryName)" }
        var decisions: [String] { MeetingNoteMarkdown.decodeDecisions(from: session.note?.decisionsJSON) }
        var sendComplete: Bool {
            guard let primary, primary.state == .done else { return false }
            return ![TaskActionKind.research, .manual].contains(primary.actionKind)
        }
    }

    /// Meetings that still carry work, newest first. Shared with the receipt
    /// screen, which re-derives one project after a send.
    static func projects(sessions: [RecordingSession], tasks: [TodoTask]) -> [Project] {
        var projects: [Project] = []
        let tasksBySource = Dictionary(grouping: tasks, by: \.sourceRaw)
        for session in sessions where session.note != nil {
            let source = "meeting:\(session.directoryName)"
            let meetingTasks = tasksBySource[source] ?? []
            guard !meetingTasks.isEmpty else { continue }
            let primary = meetingTasks.first { $0.state == .needsUser && !$0.actionKind.isManual }
                ?? meetingTasks.first { [.draft, .send, .broad].contains($0.actionKind)
                    && [.open, .running, .tossed, .failed].contains($0.state) }
                ?? meetingTasks.first { [.draft, .send, .broad].contains($0.actionKind) && $0.state == .done }
            let items = (try? session.note?.actionItemsJSON.flatMap {
                try JSONDecoder().decode([MeetingNotes.ActionItem].self, from: $0)
            }) ?? []
            let others = items.filter { item in
                guard let name = item.assigneeName, !name.isEmpty else { return false }
                return !MeetingDelegation.isMine(name) && item.todoTaskUID == nil
            }
            let openTasks = meetingTasks
                .filter { $0.uid != primary?.uid || [.open, .running, .tossed].contains($0.state) }
                .filter { ![TaskState.done.rawValue, TaskState.trashed.rawValue].contains($0.stateRaw) }
            if primary != nil || !openTasks.isEmpty || meetingTasks.contains(where: { $0.state == .done }) {
                projects.append(Project(session: session, primary: primary,
                                        openTasks: openTasks, others: others))
            }
        }
        projects.sort { $0.session.createdAt > $1.session.createdAt }
        return projects
    }

    let openTitles: [String]
    let needsYou: [NeedsYou]
    /// Delegated work in flight plus suggestions still asking to be tossed.
    let workingTasks: [TodoTask]
    let sendingProposals: [ReplyProposal]
    let projects: [Project]
    /// Replies that left the device in the last 12 hours.
    let doneProposals: [ReplyProposal]
    let doneTasks: [TodoTask]
    let completedCount: Int

    var isEmpty: Bool {
        needsYou.isEmpty && workingTasks.isEmpty && sendingProposals.isEmpty
            && projects.isEmpty && doneProposals.isEmpty && doneTasks.isEmpty
    }

    init(proposals: [ReplyProposal], tasks: [TodoTask], completedTasks: [TodoTask],
         sessions: [RecordingSession], now: Date = .now) {
        openTitles = tasks.filter { $0.state != .done && $0.state != .trashed }.map(\.title)
        // MARK: projects — meetings that produced open work. Meeting tasks
        // live on their project card; everything else fills the sections.
        let projects = Self.projects(sessions: sessions, tasks: tasks + completedTasks)
        self.projects = projects.filter { project in
            if !project.openTasks.isEmpty { return true }
            guard let primary = project.primary else { return false }
            if primary.state != .done { return true }
            return !project.others.isEmpty && primary.updatedAt > now.addingTimeInterval(-12 * 3600)
        }
        let meetingSources = Set(projects.map(\.meetingSource))

        func isMeetingWork(_ task: TodoTask) -> Bool {
            task.sourceRaw.hasPrefix("meeting:") && meetingSources.contains(task.sourceRaw)
        }

        // MARK: proposals
        var needs: [NeedsYou] = []
        var sending: [ReplyProposal] = []
        var doneProposals: [ReplyProposal] = []
        for proposal in proposals {
            switch proposal.stateRaw {
            case "proposed", "failed":
                needs.append(.proposal(proposal))
            case "sending":
                sending.append(proposal)
            case "sent":
                if let sent = proposal.sentAt, Calendar.current.isDate(sent, inSameDayAs: now) {
                    doneProposals.append(proposal)
                }
            default:
                break
            }
        }

        // MARK: tasks by section
        var working: [TodoTask] = []
        for task in tasks {
            switch task.state {
            case .running, .tossed:
                // A running meeting follow-up shows on its project timeline.
                if !isMeetingWork(task) { working.append(task) }
            case .needsUser, .failed:
                // A review card even when the project timeline repeats it.
                needs.append(task.state == .needsUser ? .draftTask(task) : .failedTask(task))
            case .open:
                if task.actionKind.isManual || TodoTriage.isHuman(task) {
                    if !isMeetingWork(task) { needs.append(.manualTask(task)) }
                } else if !isMeetingWork(task) {
                    working.append(task)
                }
            case .done, .trashed:
                break
            }
        }

        self.workingTasks = working.sorted {
            if $0.urgency.rank != $1.urgency.rank { return $0.urgency.rank < $1.urgency.rank }
            return $0.createdAt > $1.createdAt
        }
        self.sendingProposals = sending
        self.doneProposals = doneProposals.sorted { ($0.sentAt ?? .distantPast) > ($1.sentAt ?? .distantPast) }

        // Needs-you order: replies first (a draft is already on the table),
        // then ready drafts, then failures, then the owner's own to-dos —
        // urgency first inside each group.
        func rank(_ item: NeedsYou) -> Int {
            switch item {
            case .proposal: return 0
            case .draftTask: return 1
            case .failedTask: return 2
            case .manualTask: return 3
            }
        }
        func urgency(_ item: NeedsYou) -> Int {
            switch item {
            case .proposal: return 9
            case .draftTask(let t), .failedTask(let t), .manualTask(let t): return t.urgency.rank
            }
        }
        self.needsYou = needs.sorted {
            if rank($0) != rank($1) { return rank($0) < rank($1) }
            if urgency($0) != urgency($1) { return urgency($0) < urgency($1) }
            switch ($0, $1) {
            case let (.proposal(a), .proposal(b)): return a.createdAt > b.createdAt
            case let (.manualTask(a), .manualTask(b)): return TodoTriage.humanOrder(a, b)
            default: return false
            }
        }
        self.doneTasks = completedTasks.filter { Calendar.current.isDate($0.updatedAt, inSameDayAs: now) }
            .sorted { $0.updatedAt > $1.updatedAt }
        self.completedCount = completedTasks.count + proposals.filter { $0.stateRaw == "sent" }.count
    }
}

/// The five-step follow-up timeline of a project card: source recording,
/// decisions, draft, send, external feedback. Steps without data behind them
/// are simply absent.
@MainActor
struct ProjectTimeline {
    enum StepState { case done, now, next }

    struct Step: Identifiable {
        let id: String
        var state: StepState
        var title: String
        var detail: String
        /// The "Waiting for your review" / "Waiting for Kim" accent line.
        var accentDetail = false
        /// A step standing for a draft that waits for review opens it.
        var reviewTask: TodoTask?
        var receiptTask: TodoTask?
        var recordingDirectory: String?
    }

    let steps: [Step]

    var doneCount: Int { steps.filter { $0.state == .done }.count }
    var hasNow: Bool { steps.contains { $0.state == .now } }
    var nextStep: Step? { steps.first { $0.state == .next } }

    init(project: ActionsBoard.Project) {
        var steps: [Step] = []
        let korean = ArcaLanguageResolver.isKorean

        // 1 · the source recording
        let dateStyle: Date.FormatStyle = Calendar.current.isDateInToday(project.session.createdAt)
            ? .dateTime.hour().minute() : .dateTime.month().day().hour().minute()
        let recorded = project.session.createdAt.formatted(
            dateStyle.locale(Locale(identifier: korean ? "ko_KR" : "en_US")))
        let minutes = Int(project.session.duration / 60)
        let length = minutes >= 1
            ? L("\(minutes)분", "\(minutes) min")
            : L("\(Int(project.session.duration))초", "\(Int(project.session.duration)) s")
        steps.append(Step(id: "recording", state: .done,
                          title: L("회의 녹음 완료", "Meeting recorded"),
                          detail: "\(recorded) · \(length)", recordingDirectory: project.session.directoryName))

        // 2 · decisions the note captured
        let decisions = project.decisions
        if !decisions.isEmpty {
            steps.append(Step(id: "decisions", state: .done,
                              title: L("결정 \(decisions.count)개 기록",
                                       decisions.count == 1 ? "1 decision captured"
                                                            : "\(decisions.count) decisions captured"),
                              detail: String(decisions[0].prefix(60)), recordingDirectory: project.session.directoryName))
        }

        // 3 + 4 · the follow-up draft and its send
        if let primary = project.primary {
            let hasDraft = ActionsTaskInfo.hasDraftInLatestRun(primary)
            switch primary.state {
            case .needsUser:
                if primary.resultMarkdown?.isEmpty == false {
                    steps.append(Step(id: "draft", state: .done,
                                      title: L("후속 초안 준비됨", "Follow-up drafted"), detail: primary.title))
                }
                steps.append(Step(id: "send", state: .now,
                                  title: L("초안 보내기", "Send the follow-up"),
                                  detail: L("확인을 기다려요", "Waiting for your review"),
                                  accentDetail: true, reviewTask: primary))
            case .running:
                steps.append(Step(id: "followup", state: .now,
                                  title: L("후속 작업 진행 중", "Follow-up in progress"), detail: primary.title))
            case .tossed:
                steps.append(Step(id: "followup", state: .now,
                                  title: L("맥에서 처리 중", "With your Mac"), detail: primary.title))
            case .done:
                if hasDraft, primary.resultMarkdown?.isEmpty == false {
                    steps.append(Step(id: "draft", state: .done,
                                      title: L("후속 초안 준비됨", "Follow-up drafted"), detail: primary.title))
                }
                let when = primary.updatedAt.formatted(
                    .dateTime.hour().minute().locale(Locale(identifier: korean ? "ko_KR" : "en_US")))
                steps.append(Step(id: "send", state: .done,
                                  title: L("후속 작업 완료", "Follow-up completed"), detail: when,
                                  receiptTask: primary))
            case .open:
                steps.append(Step(id: "draft", state: .next, title: L("후속 초안", "Follow-up draft"),
                                  detail: primary.title))
                steps.append(Step(id: "send", state: .next, title: L("보내기", "Send"),
                                  detail: L("초안이 준비되면 알려드려요", "I'll tell you when the draft is ready")))
            case .failed:
                if hasDraft {
                    steps.append(Step(id: "draft", state: .done,
                                      title: L("후속 초안 준비됨", "Follow-up drafted"), detail: primary.title))
                }
                steps.append(Step(id: "followup", state: .now, title: L("후속 작업", "Follow-up"),
                                  detail: L("다시 시도해야 해요", "Needs another try"), accentDetail: true))
            case .trashed:
                break
            }
        }

        // 5 · feedback someone else owes
        if let other = project.others.first {
            let who = other.assigneeName ?? ""
            var detail = L("\(who) 기다리는 중", "Waiting for \(who)")
            if let due = other.dueText ?? other.due?.formatted(
                .dateTime.month().day().locale(Locale(identifier: korean ? "ko_KR" : "en_US"))) {
                detail += " · \(due)"
            }
            steps.append(Step(id: "feedback", state: project.sendComplete ? .now : .next,
                              title: other.text, detail: detail,
                              accentDetail: project.sendComplete))
        }

        self.steps = steps
    }
}
