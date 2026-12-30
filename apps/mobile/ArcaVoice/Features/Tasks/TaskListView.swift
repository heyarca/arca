#if os(iOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

private let doneStateRaw = TaskState.done.rawValue
private let trashedStateRaw = TaskState.trashed.rawValue
private let skippedProposalRaw = "skipped"

/// Pushed destinations of the Actions tab.
enum ActionsRoute: Hashable {
    case reviewProposal(UUID)
    case reviewTask(UUID)
    case receiptProposal(UUID)
    case receiptTask(UUID)
    case promises
    case completedHistory
    case recording(String)
}

/// iPhone Actions tab — what needs the owner, what ARCA is doing, and the
/// follow-up timeline of every meeting that still carries work. Toss
/// anything ARCA can run on its own; the rest waits here.
struct TaskListView: View {
    @Environment(\.modelContext) private var context
    @State private var path: [ActionsRoute] = []
    private struct TaskReference: Identifiable {
        let id: UUID
    }

    @State private var taskSheet: TaskReference?
    @State private var resultSheet: TaskReference?
    @State private var showAdd = false
    @State private var showToday = false
    /// Today opens by itself once per launch, only when something waits.
    @MainActor static var todayShown = false

    @Query(filter: #Predicate<TodoTask> { $0.stateRaw != doneStateRaw && $0.stateRaw != trashedStateRaw },
           sort: \TodoTask.createdAt, order: .reverse)
    private var tasks: [TodoTask]

    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == doneStateRaw },
           sort: \TodoTask.updatedAt, order: .reverse)
    private var completedTasks: [TodoTask]

    // proposed | sending | sent | failed — everything but skipped.
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw != skippedProposalRaw },
           sort: \ReplyProposal.createdAt, order: .reverse)
    private var allProposals: [ReplyProposal]

    @Query(filter: #Predicate<ActionProposal> { $0.stateRaw == "proposed" })
    private var actionProposals: [ActionProposal]

    @Query(sort: \RecordingSession.createdAt, order: .reverse)
    private var sessions: [RecordingSession]

    private var board: ActionsBoard {
        ActionsBoard(proposals: allProposals, tasks: tasks,
                     completedTasks: completedTasks, sessions: sessions)
    }

    var body: some View {
        NavigationStack(path: $path) {
            ActionsPageContent(board: board) { handle($0) }
                .analyticsPrivate()
                .toolbar(.hidden, for: .navigationBar)
                .navigationDestination(for: ActionsRoute.self) { destination($0) }
                // The header's empty leading slot reopens Today.
                .overlay(alignment: .topLeading) {
                    if path.isEmpty {
                        Button { showToday = true } label: {
                            Image("ArcaCurrentCharacter").resizable().scaledToFit().frame(width: 34, height: 34)
                                .frame(width: 44, height: 44).contentShape(Circle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L("오늘 할 일 하나씩 보기", "Open Today"))
                        .accessibilityIdentifier("actions.today")
                        .padding(.leading, 16).padding(.top, 6)
                    }
                }
        }
        .onChange(of: PhoneMemory.shared.focus, initial: true) { _, id in
            guard id != nil else { return }
            path = []
            taskSheet = nil
            resultSheet = nil
            showAdd = false
            showToday = false
            TaskListView.todayShown = true
        }
        .sheet(item: $taskSheet) { reference in
            ActionsTaskResolver(id: reference.id, inSheet: true) { task in
                ActionsTaskSheet(task: task) { reviewed in
                    taskSheet = nil
                    handle(.reviewTask(reviewed))
                }
            }
                #if DEBUG && targetEnvironment(simulator)
                .task { await debugDeleteSheetTaskIfRequested(reference.id) }
                #endif
        }
        .sheet(item: $resultSheet) { reference in
            ActionsTaskResolver(id: reference.id, inSheet: true) { TaskResultSheet(task: $0) }
                #if DEBUG && targetEnvironment(simulator)
                .task { await debugDeleteSheetTaskIfRequested(reference.id) }
                #endif
        }
        .sheet(isPresented: $showAdd) { ActionsQuickAddSheet() }
        // Today: one waiting decision at a time, opened over the list.
        .fullScreenCover(isPresented: $showToday) {
            TodayView(onOpen: { route in
                showToday = false
                AppServices.shared.pendingRoute = route
            }, onClose: { showToday = false })
        }
        .task {
            #if DEBUG
            if TodayFixture.isActive { showToday = true; return }
            #endif
            guard PhoneMemory.shared.focus == nil, !TaskListView.todayShown,
                  TodayModel.hasWaiting(tasks: tasks, replies: allProposals, proposals: actionProposals) else { return }
            TaskListView.todayShown = true
            showToday = true
        }
        #if DEBUG
        .task { debugOpenRequestedScreen() }
        #endif
    }

    #if DEBUG
    /// `-arcaOpenReview` / `-arcaOpenReceipt` (Debug builds only): push the
    /// seeded screens directly — Simulator screenshots have no way to tap.
    private func debugOpenRequestedScreen() {
        let args = ProcessInfo.processInfo.arguments
        #if targetEnvironment(simulator)
        if let mode = UserDefaults.standard.string(forKey: "arcaActionsSheetPreview"),
           ["task", "result", "task-gone", "result-gone", "failed-draft", "failed-run", "running", "tossed", "project-running", "plain-urgency", "task-due", "later-step", "legacy-failure", "toss-failed", "no-steps-failed", "reopened-failed"].contains(mode) {
            let task = TodoTask(title: "Fictional task", actionKind: .manual, source: "user")
            task.resultMarkdown = "Fixture result. Nothing was sent."
            context.insert(task)
            if mode.hasPrefix("failed") || ["later-step", "legacy-failure", "toss-failed", "no-steps-failed", "reopened-failed"].contains(mode) {
                task.state = .failed
                task.actionKind = .send
                let noPlan = mode == "toss-failed" || mode == "no-steps-failed"
                if !noPlan {
                    context.insert(TaskStep(taskUID: task.uid, text: "Started", kind: .plan, at: .now.addingTimeInterval(-3)))
                }
                if ["failed-draft", "later-step", "legacy-failure", "toss-failed", "reopened-failed"].contains(mode) {
                    task.resultMarkdown = "To: juniper@example.com\n\nFictional Juniper draft. Nothing was sent."
                    if !noPlan {
                        context.insert(TaskStep(taskUID: task.uid, text: "Draft ready", kind: .draft, at: .now.addingTimeInterval(-2)))
                    }
                } else {
                    task.resultMarkdown = "Execution failed before creating a draft."
                }
                if mode != "no-steps-failed" {
                    context.insert(TaskStep(taskUID: task.uid, text: "Working", kind: .step, at: .now.addingTimeInterval(-1)))
                    context.insert(TaskStep(taskUID: task.uid, text: "Fictional delivery service is unavailable.",
                                            kind: mode == "reopened-failed" ? .done : .failed))
                }
                if mode == "reopened-failed" { task.resultMarkdown = "Fictional rerun failed. This is not a draft." }
            } else if ["running", "tossed", "project-running"].contains(mode) {
                task.actionKind = .broad
                task.state = mode == "tossed" ? .tossed : .running
                task.resultMarkdown = nil
                if mode == "project-running" {
                    let meeting = RecordingSession(title: "Fictional Juniper meeting", source: .voiceMemo,
                                                   directoryName: "fixture-juniper-meeting")
                    meeting.note = SessionNote()
                    context.insert(meeting)
                    task.sourceRaw = "meeting:\(meeting.directoryName)"
                    let completed = TodoTask(title: "Earlier fictional follow-up", actionKind: .send,
                                             source: task.sourceRaw)
                    completed.state = .done
                    context.insert(completed)
                    let projects = ActionsBoard.projects(sessions: [meeting], tasks: [completed, task])
                    assert(projects.first?.primary?.uid == task.uid)
                    assert(projects.first?.sendComplete == false)
                }
            }
            if mode == "plain-urgency" || mode == "task-due" {
                task.title = "Fictional due task"
                task.urgency = .today
                task.dueAt = Calendar.current.date(byAdding: .day, value: 1, to: .now)
                if mode == "plain-urgency" {
                    let undated = TodoTask(title: "Fictional undated task", actionKind: .manual, source: "user")
                    undated.urgency = .soon
                    context.insert(undated)
                }
            }
            if mode == "later-step" {
                task.resultMarkdown = "Fictional execution update. This is not a draft."
                context.insert(TaskStep(taskUID: task.uid, text: "Later update", kind: .step, at: .now.addingTimeInterval(1)))
            }
            if mode == "no-steps-failed", UserDefaults.standard.bool(forKey: "arcaActionsLongFailurePreview") {
                task.resultMarkdown = (1...12).map { "Fictional failure detail \($0): the local preview did not execute any task or send any request." }
                    .joined(separator: "\n\n") + "\n\nEnd of fictional failure details."
            }
            try? context.save()
            if mode == "failed-draft" || mode == "toss-failed" { assert(ActionsTaskInfo.hasDraftInLatestRun(task)) }
            if ["failed-run", "no-steps-failed", "reopened-failed"].contains(mode) { assert(!ActionsTaskInfo.hasDraftInLatestRun(task)) }
            if mode == "later-step" { assert(!ActionsTaskInfo.hasDraftInLatestRun(task)) }
            if mode == "legacy-failure" { assert(ActionsTaskInfo.hasDraftInLatestRun(task)) }
            if mode == "project-running" || mode == "plain-urgency" { return }
            if ["failed-draft", "toss-failed", "no-steps-failed", "reopened-failed", "failed-run"].contains(mode),
               UserDefaults.standard.bool(forKey: "arcaActionsRetryPreview") {
                handle(ActionsTaskInfo.hasDraftInLatestRun(task) ? .reviewTask(task) : .openTask(task))
            } else if mode.hasPrefix("result") || UserDefaults.standard.bool(forKey: "arcaActionsResultPreview") {
                resultSheet = TaskReference(id: task.uid)
            } else {
                taskSheet = TaskReference(id: task.uid)
            }
            return
        }
        #endif
        guard args.contains("-arcaOpenReview") || args.contains("-arcaOpenReceipt")
            || args.contains("-arcaOpenTaskReview") || args.contains("-arcaOpenHistory")
            || args.contains("-arcaOpenActionsRecording") || args.contains("-arcaOpenActionsGone") else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(3))
            if args.contains("-arcaOpenHistory") { path = [.completedHistory] }
            if args.contains("-arcaOpenActionsRecording"), let session = sessions.first {
                path = [.recording(session.directoryName)]
            }
            if args.contains("-arcaOpenActionsGone") { path = [.recording("debug-missing-recording")] }
            if args.contains("-arcaOpenTaskReview"), let task = tasks.first(where: { $0.state == .needsUser || $0.state == .failed }) {
                path = [.reviewTask(task.uid)]
            }
            if args.contains("-arcaOpenReview"), let proposal = board.doneProposals.first {
                path = [.reviewProposal(proposal.uid)]
            }
            if args.contains("-arcaOpenReview"), let first = board.needsYou.first {
                switch first {
                case .proposal(let p): path = [.reviewProposal(p.uid)]
                case .draftTask(let t), .failedTask(let t), .manualTask(let t):
                    path = [.reviewTask(t.uid)]
                }
            }
            if args.contains("-arcaOpenReceipt") {
                if let task = board.doneTasks.first(where: { $0.sourceRaw.hasPrefix("meeting:") }) {
                    path = [.receiptTask(task.uid)]
                } else if let proposal = board.doneProposals.first {
                    path = [.receiptProposal(proposal.uid)]
                }
            }
        }
    }
    #endif

    #if DEBUG && targetEnvironment(simulator)
    private func debugDeleteSheetTaskIfRequested(_ id: UUID) async {
        guard UserDefaults.standard.string(forKey: "arcaActionsSheetPreview")?.hasSuffix("-gone") == true else { return }
        await Task.yield()
        let query = FetchDescriptor<TodoTask>(predicate: #Predicate { $0.uid == id })
        if let task = try? context.fetch(query).first {
            context.delete(task)
            try? context.save()
        }
    }
    #endif

    // MARK: Events

    private func handle(_ event: ActionsEvent) {
        switch event {
        case .reviewProposal(let p): path.append(.reviewProposal(p.uid))
        case .reviewTask(let t): path.append(.reviewTask(t.uid))
        case .receipt(let p): path.append(.receiptProposal(p.uid))
        case .receiptTask(let t):
            if path.last == .receiptTask(t.uid) { resultSheet = TaskReference(id: t.uid) }
            else { path.append(.receiptTask(t.uid)) }
        case .openTask(let t): taskSheet = TaskReference(id: t.uid)
        case .result(let t): resultSheet = TaskReference(id: t.uid)
        case .addTask: showAdd = true
        case .completedHistory: path.append(.completedHistory)
        case .recording(let directory): path.append(.recording(directory))
        }
    }

    private func sent(_ subject: ActionsReviewScreen.Subject) {
        switch subject {
        case .proposal(let p): path = [.receiptProposal(p.uid)]
        case .task(let t): path = [.receiptTask(t.uid)]
        }
    }

    @ViewBuilder
    private func destination(_ route: ActionsRoute) -> some View {
        switch route {
        case .reviewProposal(let id):
            ActionsProposalResolver(id: id) { ActionsReviewScreen(subject: .proposal($0), onSent: sent,
                onOpenRecording: { handle(.recording($0)) }) }
        case .reviewTask(let id):
            ActionsTaskResolver(id: id) { ActionsReviewScreen(subject: .task($0), onSent: sent,
                onOpenRecording: { handle(.recording($0)) }) }
        case .receiptProposal(let id):
            ActionsProposalResolver(id: id) { ActionsReceiptScreen(subject: .proposal($0), onEvent: handle) }
        case .receiptTask(let id):
            ActionsTaskResolver(id: id) { ActionsReceiptScreen(subject: .task($0), onEvent: handle) }
        case .recording(let directory):
            RecordingDestination(directory: directory) { ActionsGoneView() }
        case .promises:
            AllPromises(openTitles: board.openTitles)
        case .completedHistory:
            ActionsCompletedList(tasks: completedTasks,
                                 proposals: allProposals.filter { $0.stateRaw == "sent" }, onEvent: handle)
        }
    }
}

/// Resolves a pushed route's model from the store; the card may have been
/// deleted on another device while the screen was open.
private struct ActionsProposalResolver<Content: View>: View {
    let id: UUID
    @ViewBuilder var content: (ReplyProposal) -> Content
    @Query private var found: [ReplyProposal]

    init(id: UUID, @ViewBuilder content: @escaping (ReplyProposal) -> Content) {
        self.id = id
        _found = Query(filter: #Predicate<ReplyProposal> { $0.uid == id })
        self.content = content
    }

    var body: some View {
        if let proposal = found.first {
            content(proposal)
        } else {
            ActionsGoneView()
        }
    }
}

private struct ActionsTaskResolver<Content: View>: View {
    let id: UUID
    let inSheet: Bool
    @ViewBuilder var content: (TodoTask) -> Content
    @Query private var found: [TodoTask]

    init(id: UUID, inSheet: Bool = false, @ViewBuilder content: @escaping (TodoTask) -> Content) {
        self.id = id
        self.inSheet = inSheet
        _found = Query(filter: #Predicate<TodoTask> { $0.uid == id })
        self.content = content
    }

    var body: some View {
        if let task = found.first {
            content(task)
        } else if inSheet {
            ChatUnavailableView()
        } else {
            ActionsGoneView()
        }
    }
}

/// The honest answer when the thing behind a pushed screen is gone.
struct ActionsGoneView: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Text(L("사라진 항목이에요.", "This one is gone."))
            .arcaTypography(size: 15, lineHeight: 20)
            .foregroundStyle(ArcaTheme.mute)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ArcaBackground())
            .safeAreaInset(edge: .top, spacing: 0) {
                ArcaFloatingHeader {
                    ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) { dismiss() }
                } center: {
                    ArcaHeaderTitlePill(title: L("액션", "Actions"))
                } trailing: {
                    EmptyView()
                }
                .padding(.horizontal, 16)
                .padding(.top, 6).padding(.bottom, 10)
                .background(ArcaTheme.bg.ignoresSafeArea(edges: .top))
            }
            .toolbar(.hidden, for: .navigationBar)
    }
}
#endif
