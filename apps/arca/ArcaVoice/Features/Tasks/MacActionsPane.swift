#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct MacActionsPane: View {
    let onCommand: (MacShellCommand) -> Void
    let onOpenRecording: (String) -> Void
    @Query(sort: \TodoTask.createdAt, order: .reverse) private var tasks: [TodoTask]
    @Query(sort: \ReplyProposal.createdAt, order: .reverse) private var replies: [ReplyProposal]
    @Query(sort: \ActionProposal.createdAt, order: .reverse) private var proposals: [ActionProposal]
    @Query(sort: \RecordingSession.createdAt, order: .reverse) private var sessions: [RecordingSession]

    var body: some View {
        MacActionsContent(tasks: tasks, replies: replies, proposals: proposals, sessions: sessions,
                          onCommand: onCommand, onOpenRecording: onOpenRecording)
    }
}

struct MacActionsContent: View {
    enum Segment: CaseIterable {
        case needsYou, running, done
        var label: String {
            switch self {
            case .needsYou: return L("확인이 필요해요", "Needs you")
            case .running: return L("진행 중", "Running")
            case .done: return L("완료", "Done")
            }
        }
    }
    enum Selection {
        case task(TodoTask), reply(ReplyProposal), proposal(ActionProposal)
        var id: UUID {
            switch self {
            case .task(let t): return t.uid
            case .reply(let p): return p.uid
            case .proposal(let p): return p.uid
            }
        }
    }
    let tasks: [TodoTask]
    let replies: [ReplyProposal]
    let proposals: [ActionProposal]
    let sessions: [RecordingSession]
    var onCommand: (MacShellCommand) -> Void = { _ in }
    var onOpenRecording: (String) -> Void = { _ in }
    @State var segment: Segment = .needsYou
    @State var selection: Selection?
    @State private var draft = ""
    @State private var taskDetails: TodoTask?
    @State private var result: TodoTask?
    @State private var replyControls: ReplyProposal?
    @Environment(\.modelContext) private var context
    @AppStorage("autonomyLevel") private var autonomyRaw = AutonomyLevel.readOnly.rawValue

    private var level: AutonomyLevel { AutonomyLevel(rawValue: autonomyRaw) ?? .readOnly }
    private var pendingReplies: [ReplyProposal] { replies.filter { ["proposed", "failed"].contains($0.stateRaw) } }
    private var pendingProposals: [ActionProposal] { proposals.filter { ["proposed", "failed"].contains($0.stateRaw) } }
    private var needsTasks: [TodoTask] {
        tasks.filter { $0.state == .needsUser || $0.state == .failed
            || ($0.state == .open && (TodoTriage.needsHuman($0) || !$0.isTossable(at: level))) }
            .sorted(by: TodoTriage.humanOrder)
    }
    private var suggestions: [TodoTask] {
        tasks.filter { $0.state == .open && !TodoTriage.needsHuman($0) && $0.isTossable(at: level) }
    }
    private var runningTasks: [TodoTask] { tasks.filter { $0.state == .running || $0.state == .tossed } }
    private var visible: [Selection] {
        switch segment {
        case .needsYou:
            return pendingReplies.map(Selection.reply) + pendingProposals.map(Selection.proposal)
                + needsTasks.map(Selection.task) + suggestions.map(Selection.task)
        case .running:
            return runningTasks.map(Selection.task) + replies.filter { $0.stateRaw == "sending" }.map(Selection.reply)
        case .done:
            return tasks.filter { $0.state == .done }.sorted { $0.updatedAt > $1.updatedAt }.map(Selection.task)
                + replies.filter { $0.stateRaw == "sent" }.map(Selection.reply)
        }
    }
    private var active: Selection? {
        if let selection {
            if visible.contains(where: { $0.id == selection.id }) { return selection }
            if segment == .needsYou {
                switch selection {
                case .reply(let reply) where reply.stateRaw == "sending": return selection
                case .task(let task) where task.state == .running: return selection
                default: break
                }
            }
        }
        return visible.first
    }

    var body: some View {
        GeometryReader { geometry in
            HStack(spacing: 0) {
                list.frame(width: geometry.size.width < 1000 ? 300 : 374)
                Rectangle().fill(ArcaTheme.line).frame(width: 1)
                detail.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
        .onChange(of: visible.map(\.id), initial: true) {
            selection = active
        }
        .sheet(item: $taskDetails) { task in
            ActionsTaskSheet(task: task) { selection = .task($0); taskDetails = nil }
                .frame(width: 460, height: 640)
        }
        .sheet(item: $result) { TaskResultSheet(task: $0).frame(width: 540, height: 640) }
        .popover(item: $replyControls) { reply in
            ReplyApprovalRow(proposal: reply)
                .padding(20).frame(width: 420)
                .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
        }
    }

    private var list: some View {
        VStack(spacing: 14) {
            HStack {
                Text(L("할 일", "Actions"))
                    .arcaTypography(size: 22, lineHeight: 28, weight: .bold, tracking: -0.352)
                    .hidden()
                    .overlay {
                        Menu {
                            Button(L("받은 편지 다시 읽기", "Re-read inbox")) { onCommand(.refreshInbox) }
                            Button(L("메일이나 메시지 붙여넣기", "Paste a mail or message")) { onCommand(.pasteMessage) }
                        } label: { Color.clear }
                        .menuStyle(.borderlessButton).menuIndicator(.hidden)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .accessibilityLabel(L("할 일 메뉴", "Actions menu"))
                    }
                    .overlay(alignment: .leading) {
                        Text(L("할 일", "Actions"))
                            .arcaTypography(size: 22, lineHeight: 28, weight: .bold, tracking: -0.352)
                            .foregroundStyle(ArcaTheme.ink).allowsHitTesting(false)
                    }
                Spacer()
            }
            .padding(.leading, 8).frame(height: 44)
            HStack(spacing: 0) {
                ForEach(Segment.allCases, id: \.self) { item in
                    Button { segment = item; selection = nil } label: {
                        Text(item.label)
                            .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                            .foregroundStyle(segment == item ? ArcaTheme.ink : ArcaTheme.mute)
                            .frame(maxWidth: .infinity).frame(height: 36)
                            .background(segment == item ? ArcaTheme.surface3 : .clear, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(segment == item ? .isSelected : [])
                }
            }
            .padding(4).arcaGlass(radius: 22, desktop: true)
            ScrollView {
                LazyVStack(spacing: 12) {
                    if visible.isEmpty {
                        Text(segment == .needsYou ? L("지금 확인할 일이 없어요", "Nothing needs you right now")
                             : segment == .running ? L("진행 중인 일이 없어요", "Nothing running") : L("완료한 일이 없어요", "No completed tasks yet"))
                            .arcaTypography(size: 15, lineHeight: 20)
                            .foregroundStyle(ArcaTheme.mute).padding(20)
                    }
                    ForEach(visible, id: \.id) { item in
                        if segment == .needsYou, item.id == suggestions.first?.uid {
                            ActionsSectionHeader(title: L("ARCA의 제안", "ARCA suggestions"), count: suggestions.count)
                                .padding(.top, 8)
                        }
                        card(item)
                    }
                }.padding(.horizontal, 4).padding(.vertical, 2)
            }.scrollIndicators(.hidden)
            HStack(spacing: 11) {
                TextField(L("맡길 일을 적어주세요", "Hand something off"), text: $draft)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
                    .onSubmit(add)
                ArcaPrimaryRoundButton(symbol: "arrow.up", label: L("할 일 추가", "Add task"), action: add)
                    .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .padding(.leading, 20).padding(.trailing, 7).frame(height: 52)
            .arcaGlass(radius: 26, desktop: true).padding(.horizontal, 4)
        }
        .padding(.horizontal, 12).padding(.top, 14).padding(.bottom, 12)
    }

    @ViewBuilder
    private func card(_ item: Selection) -> some View {
        Group {
            switch item {
            case .reply(let reply):
                ArcaActionCard(caption: "\(reply.sourceRaw == "gmail" ? L("메일", "Email") : "Slack") · \(reply.author.isEmpty ? reply.channel : reply.author)",
                               symbol: reply.stateRaw == "sent" ? "checkmark.circle" : "envelope") {
                    selectButton(item, title: reply.stateRaw == "sent" ? L("자세히 보기", "View details")
                        : reply.stateRaw == "sending" ? L("보내는 중", "Sending")
                        : ChatDraftLabels.status + " · " + (reply.sourceRaw == "gmail" ? ChatDraftLabels.reviewEmail : ChatDraftLabels.review))
                }
            case .proposal(let proposal):
                ArcaActionCard(caption: proposal.summary.isEmpty ? proposal.subject : proposal.summary,
                               symbol: proposal.kindRaw == "calendar" ? "calendar" : "checklist") {
                    selectButton(item, title: L("제안 확인", "Review action"))
                }
            case .task(let task):
                ArcaActionCard(caption: task.title, symbol: task.state == .done ? "checkmark.circle" : task.state == .needsUser ? "envelope" : "checklist",
                               captionNote: ActionsTaskInfo.urgencyAndDue(task),
                               captionNoteAccent: task.urgency == .now || task.urgency == .today) {
                    if suggestions.contains(where: { $0.uid == task.uid }) {
                        Button {
                            guard task.isTossable(at: level), task.state == .open else { return }
                            TaskEngine.shared.toss(task)
                            segment = .running
                            selection = .task(task)
                        } label: {
                            Text(L("맡기기", "Let ARCA do it"))
                                .frame(maxWidth: .infinity, minHeight: 50).contentShape(Capsule())
                        }.buttonStyle(.plain)
                    } else {
                        selectButton(item, title: task.state == .needsUser ? ChatDraftLabels.status + " · " + ChatDraftLabels.review
                            : task.state == .running || task.state == .tossed ? L("진행 상황", "View progress")
                            : task.state == .done ? L("결과 보기", "View result")
                            : L("할 일 확인", "Review task"))
                    }
                }
                .contextMenu {
                    ActionsTaskMenu(task: task, onEvent: handle)
                    if !task.autonomyRationale.isEmpty { Text(task.autonomyRationale) }
                }
            }
        }
        .overlay {
            RoundedRectangle(cornerRadius: 26, style: .continuous)
                .strokeBorder(active?.id == item.id ? ArcaTheme.ink.opacity(0.85) : .clear, lineWidth: 1.5)
                .allowsHitTesting(false)
        }
    }

    private func selectButton(_ item: Selection, title: String) -> some View {
        Button { selection = item } label: {
            Text(title).frame(maxWidth: .infinity, minHeight: 50).contentShape(Capsule())
        }.buttonStyle(.plain)
    }

    @ViewBuilder private var detail: some View {
        if let active {
            switch active {
            case .reply(let reply):
                if reply.stateRaw == "sent" {
                    receipt(.proposal(reply))
                } else {
                    ActionsReviewBody(subject: .proposal(reply), onSent: sent, onClose: { selection = nil },
                                      onOpenRecording: onOpenRecording, desktop: true, onEvent: handle)
                        .id(reply.uid)
                }
            case .task(let task):
                if task.state == .needsUser || (task.state == .failed && ActionsTaskInfo.hasDraftInLatestRun(task))
                    || (segment == .needsYou && task.state == .running && task.resultMarkdown?.isEmpty == false) {
                    ActionsReviewBody(subject: .task(task), onSent: sent, onClose: { selection = nil },
                                      onOpenRecording: onOpenRecording, desktop: true, project: project(task), onEvent: handle)
                        .id(task.uid)
                } else if task.state == .done {
                    receipt(.task(task), project: project(task))
                } else {
                    VStack(spacing: 0) {
                        detailHeader(L("할 일", "Task"))
                        ScrollView {
                            Group {
                                if suggestions.contains(where: { $0.uid == task.uid }) {
                                    ArcaInfoCard {
                                        Text(task.title).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                                        Text(task.autonomyRationale).arcaTypography(size: 15, lineHeight: 20)
                                            .foregroundStyle(ArcaTheme.dim)
                                        if let plan = ActionsTaskInfo.planLine(task) {
                                            Text(plan).arcaTypography(size: 13, lineHeight: 18)
                                                .foregroundStyle(ArcaTheme.mute)
                                        }
                                    }
                                } else {
                                    TodoTaskRow(task: task, level: level, adaptiveStyle: true)
                                }
                            }
                            .padding(20).frame(maxWidth: 434)
                            .frame(maxWidth: .infinity)
                        }
                    }
                    .contextMenu { ActionsTaskMenu(task: task, onEvent: handle) }
                }
            case .proposal(let proposal):
                VStack(spacing: 0) {
                    detailHeader(L("제안 확인", "Review action"), showsMenu: false)
                    ScrollView {
                        ProposalCard(proposal: proposal).padding(20).frame(maxWidth: 434)
                            .arcaLegacyDark().frame(maxWidth: .infinity)
                    }
                }
            }
        } else {
            VStack {
                detailHeader(segment.label)
                Spacer()
                Text(L("목록에서 할 일을 골라주세요", "Choose an action from the list"))
                    .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.mute)
                Spacer()
            }
        }
    }

    private func detailHeader(_ title: String, showsMenu: Bool = true) -> some View {
        HStack {
            Spacer()
            ArcaHeaderTitlePill(title: title)
            Spacer()
        }
        .overlay(alignment: .trailing) {
            if let active, showsMenu {
                Menu {
                    switch active {
                    case .reply(let reply):
                        Button(L("답장 컨트롤", "Reply controls")) { replyControls = reply }
                    case .task(let task):
                        ActionsTaskMenu(task: task, onEvent: handle)
                        if task.resultMarkdown?.isEmpty == false {
                            Button(L("결과 보기", "View result")) { result = task }
                        }
                    case .proposal:
                        EmptyView()
                    }
                } label: {
                    Image(systemName: "ellipsis")
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden)
                .font(.system(size: 18, weight: .medium))
                .frame(width: 43, height: 43).arcaGlass(radius: 21.5, desktop: true)
                .accessibilityLabel(L("더 보기", "More"))
            }
        }
        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8).frame(height: 65)
    }

    private func receipt(_ subject: ActionsReceiptScreen.Subject, project: ActionsBoard.Project? = nil) -> some View {
        VStack(spacing: 0) {
            detailHeader(L("완료", "Completed"))
            ScrollView { ActionsReceiptBody(subject: subject, project: project, onEvent: handle).padding(.top, 4) }
        }
    }

    private func project(_ task: TodoTask) -> ActionsBoard.Project? {
        ActionsBoard.projects(sessions: sessions, tasks: tasks).first { $0.meetingSource == task.sourceRaw }
    }

    private func sent(_ subject: ActionsReviewScreen.Subject) {
        segment = .done
        switch subject {
        case .proposal(let p): selection = .reply(p)
        case .task(let t): selection = .task(t)
        }
    }

    private func handle(_ event: ActionsEvent) {
        switch event {
        case .reviewProposal(let p): segment = .needsYou; selection = .reply(p)
        case .reviewTask(let t): segment = .needsYou; selection = .task(t)
        case .receipt(let p): segment = .done; selection = .reply(p)
        case .receiptTask(let t): segment = .done; selection = .task(t)
        case .openTask(let t): taskDetails = t
        case .result(let t): result = t
        case .completedHistory: segment = .done
        case .recording(let directory): onOpenRecording(directory)
        case .addTask: break
        }
    }

    private func add() {
        let title = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        let task = TodoTask(title: title)
        context.insert(task)
        try? context.save()
        draft = ""
        segment = .needsYou
        selection = .task(task)
        Task { await TaskEngine.shared.classify(task) }
    }
}
#endif
