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
    case completedHistory
}

/// iPhone Actions tab — what needs the owner, what ARCA is doing, and the
/// follow-up timeline of every meeting that still carries work. Toss
/// anything ARCA can run on its own; the rest waits here.
struct TaskListView: View {
    @Environment(\.modelContext) private var context
    @State private var path: [ActionsRoute] = []
    @State private var taskSheet: TodoTask?
    @State private var resultSheet: TodoTask?
    @State private var showAdd = false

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
        }
        .sheet(item: $taskSheet) { ActionsTaskSheet(task: $0) }
        .sheet(item: $resultSheet) { TaskResultSheet(task: $0) }
        .sheet(isPresented: $showAdd) { ActionsQuickAddSheet() }
        #if DEBUG
        .task { debugOpenRequestedScreen() }
        #endif
    }

    #if DEBUG
    /// `-arcaOpenReview` / `-arcaOpenReceipt` (Debug builds only): push the
    /// seeded screens directly — Simulator screenshots have no way to tap.
    private func debugOpenRequestedScreen() {
        let args = ProcessInfo.processInfo.arguments
        guard args.contains("-arcaOpenReview") || args.contains("-arcaOpenReceipt")
            || args.contains("-arcaOpenTaskReview") || args.contains("-arcaOpenHistory") else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(3))
            if args.contains("-arcaOpenHistory") { path = [.completedHistory] }
            if args.contains("-arcaOpenTaskReview"), let task = tasks.first(where: { $0.state == .needsUser || $0.state == .failed }) {
                path = [.reviewTask(task.uid)]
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

    // MARK: Events

    private func handle(_ event: ActionsEvent) {
        switch event {
        case .reviewProposal(let p): path.append(.reviewProposal(p.uid))
        case .reviewTask(let t): path.append(.reviewTask(t.uid))
        case .receipt(let p): path.append(.receiptProposal(p.uid))
        case .receiptTask(let t):
            if path.last == .receiptTask(t.uid) { resultSheet = t }
            else { path.append(.receiptTask(t.uid)) }
        case .openTask(let t): taskSheet = t
        case .result(let t): resultSheet = t
        case .addTask: showAdd = true
        case .completedHistory: path.append(.completedHistory)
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
            ActionsProposalResolver(id: id) { ActionsReviewScreen(subject: .proposal($0), onSent: sent) }
        case .reviewTask(let id):
            ActionsTaskResolver(id: id) { ActionsReviewScreen(subject: .task($0), onSent: sent) }
        case .receiptProposal(let id):
            ActionsProposalResolver(id: id) { ActionsReceiptScreen(subject: .proposal($0), onEvent: handle) }
        case .receiptTask(let id):
            ActionsTaskResolver(id: id) { ActionsReceiptScreen(subject: .task($0), onEvent: handle) }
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
    @ViewBuilder var content: (TodoTask) -> Content
    @Query private var found: [TodoTask]

    init(id: UUID, @ViewBuilder content: @escaping (TodoTask) -> Content) {
        self.id = id
        _found = Query(filter: #Predicate<TodoTask> { $0.uid == id })
        self.content = content
    }

    var body: some View {
        if let task = found.first {
            content(task)
        } else {
            ActionsGoneView()
        }
    }
}

/// The honest answer when the thing behind a pushed screen is gone.
struct ActionsGoneView: View {
    var body: some View {
        Text(L("사라진 항목이에요.", "This one is gone."))
            .arcaTypography(size: 15, lineHeight: 20)
            .foregroundStyle(ArcaTheme.mute)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ArcaBackground())
    }
}
#endif
