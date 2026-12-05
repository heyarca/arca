#if os(macOS)
import SwiftUI
import AppKit
import SwiftData
import ArcaVoiceKit

struct MacActionsPane: View {
    let onCommand: (MacShellCommand) -> Void
    let onOpenRecording: (String) -> Void
    @Query(sort: \TodoTask.createdAt, order: .reverse) private var tasks: [TodoTask]
    @Query(sort: \ReplyProposal.createdAt, order: .reverse) private var replies: [ReplyProposal]
    @Query(sort: \ActionProposal.createdAt, order: .reverse) private var proposals: [ActionProposal]
    @Query(sort: \RecordingSession.createdAt, order: .reverse) private var sessions: [RecordingSession]

    @State private var showToday = false
    /// Today opens by itself once per launch, only when something waits.
    @MainActor static var todayShown = false

    var body: some View {
        MacActionsContent(tasks: tasks, replies: replies, proposals: proposals, sessions: sessions,
                          onCommand: onCommand, onOpenRecording: onOpenRecording)
            .accessibilityHidden(showToday)
            .overlay(alignment: .bottomTrailing) {
                if !showToday {
                    Button { showToday = true } label: {
                        Image("TodayPetDone").resizable().scaledToFit().frame(width: 40, height: 40)
                            .frame(width: 48, height: 48).contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .help(L("오늘 할 일 하나씩 보기", "Open Today"))
                    .accessibilityLabel(L("오늘 할 일 하나씩 보기", "Open Today"))
                    .accessibilityIdentifier("actions.today")
                    .padding(20)
                }
            }
            .overlay {
                if showToday {
                    TodayView(compact: false, onOpen: { route in
                        // Every route Today can return lands somewhere real on the Mac:
                        // settings and chat by command, the rest is this Tasks pane itself.
                        showToday = false
                        if route == "settings" { onCommand(.settings) }
                        if route == "chat" { onCommand(.newChat) }
                    }, onClose: { showToday = false })
                    .accessibilityAddTraits(.isModal)
                    .transition(.opacity)
                }
            }
            .animation(.easeOut(duration: 0.25), value: showToday)
            .task {
                #if DEBUG
                if TodayFixture.isActive { showToday = true; return }
                #endif
                guard !Self.todayShown,
                      TodayModel.hasWaiting(tasks: tasks, replies: replies, proposals: proposals) else { return }
                Self.todayShown = true
                showToday = true
            }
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
    typealias Selection = TodoTriage.NeedsYouItem
    let tasks: [TodoTask]
    let replies: [ReplyProposal]
    let proposals: [ActionProposal]
    let sessions: [RecordingSession]
    let onCommand: (MacShellCommand) -> Void
    let onOpenRecording: (String) -> Void
    @State private var segment: Segment = .needsYou
    @State private var selection: Selection?
    @State private var reviewFocusRequest: UUID?
    @State private var focusNextAutomaticReview = true
    @State private var draft = ""
    @FocusState private var composerFocused: Bool
    @State private var showQuickAdd = false
    @State private var taskDetails: TodoTask?
    @State private var result: TodoTask?
    @State private var replyControls: ReplyProposal?
    @Environment(\.modelContext) private var context
    @AppStorage("autonomyLevel") private var autonomyRaw = AutonomyLevel.readOnly.rawValue

    private var level: AutonomyLevel { AutonomyLevel(rawValue: autonomyRaw) ?? .readOnly }
    private var needsYou: [Selection] {
        TodoTriage.needsYou(tasks: tasks, replies: replies, proposals: proposals, level: level)
    }
    private var suggestions: [TodoTask] {
        let waiting = Set(needsYou.map(\.id))
        return tasks.filter { $0.state == .open && !waiting.contains($0.uid) }
    }
    private var runningTasks: [TodoTask] { tasks.filter { $0.state == .running || $0.state == .tossed } }
    private var visible: [Selection] {
        switch segment {
        case .needsYou:
            return needsYou + suggestions.map(Selection.task)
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
            if segment != .done {
                switch selection {
                case .reply(let reply) where ["sending", "sent"].contains(reply.stateRaw): return selection
                case .task(let task) where task.state == .running || task.state == .done: return selection
                default: break
                }
            }
        }
        return visible.first
    }

    private var selectedReplyState: String? {
        if case .reply(let reply)? = selection { return reply.stateRaw }
        return nil
    }

    private var selectedTaskState: String? {
        if case .task(let task)? = selection { return task.stateRaw }
        return nil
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
            selectAutomatically(active)
        }
        .onChange(of: selectedReplyState) { _, state in
            if state == "sent", case .reply(let reply)? = selection { sent(.proposal(reply)) }
        }
        .onChange(of: selectedTaskState) { old, state in
            guard case .task(let task)? = selection else { return }
            if state == TaskState.done.rawValue {
                if old == TaskState.running.rawValue {
                    sent(.task(task))
                } else if !visible.contains(where: { $0.id == task.uid }) {
                    selectAutomatically(visible.first)
                }
            }
        }
        .sheet(isPresented: $showQuickAdd) {
            ActionsQuickAddSheet().frame(width: 460, height: 300)
        }
        .sheet(item: $taskDetails) { task in
            ActionsTaskSheet(task: task) { select(.task($0)); taskDetails = nil }
                .frame(width: 460, height: 640)
        }
        .sheet(item: $result) { TaskResultSheet(task: $0).frame(width: 540, height: 640) }
    }

    private var list: some View {
        VStack(spacing: 14) {
            HStack {
                ArcaTitleMenu(title: L("할 일", "Actions"), size: 22, lineHeight: 28,
                              weight: .bold, tracking: -0.352) {
                    Button(L("할 일 추가", "Add task")) { showQuickAdd = true }
                    Button(L("받은 편지 다시 읽기", "Re-read inbox")) { onCommand(.refreshInbox) }
                    Button(L("메일이나 메시지 붙여넣기", "Paste a mail or message")) { onCommand(.pasteMessage) }
                }
                Spacer()
            }
            .padding(.leading, 8).frame(height: 44)
            HStack(spacing: 0) {
                ForEach(Segment.allCases, id: \.self) { item in
                    Button { segment = item; focusNextAutomaticReview = false; reviewFocusRequest = nil; selection = nil } label: {
                        Text(item.label)
                            .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                            .foregroundStyle(segment == item ? ArcaTheme.ink : ArcaTheme.mute)
                            .frame(maxWidth: .infinity).frame(height: 36)
                            .contentShape(Capsule())
                            .background(segment == item ? ArcaTheme.surface3 : .clear, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .arcaInteractiveCursor()
                    .accessibilityAddTraits(segment == item ? .isSelected : [])
                }
            }
            .padding(4).arcaGlass(radius: 22, desktop: true)
            ScrollView {
                let suggested = suggestions
                let suggestedIDs = Set(suggested.map(\.uid))
                let primaryItems = segment == .needsYou ? visible.filter { !suggestedIDs.contains($0.id) } : visible
                LazyVStack(alignment: .leading, spacing: 14) {
                    if visible.isEmpty {
                        Text(segment == .needsYou ? L("지금 확인할 일이 없어요", "Nothing needs you right now")
                             : segment == .running ? L("진행 중인 일이 없어요", "Nothing running") : L("완료한 일이 없어요", "No completed tasks yet"))
                            .arcaTypography(size: 15, lineHeight: 20)
                            .foregroundStyle(ArcaTheme.mute).padding(20)
                    }
                    if !primaryItems.isEmpty {
                        LazyVStack(alignment: .leading, spacing: 12) {
                            ForEach(primaryItems, id: \.id) { card($0).frame(maxWidth: 342) }
                        }
                    }
                    if segment == .needsYou, !suggested.isEmpty {
                        ActionsSectionHeader(title: L("Arca의 제안", "Arca suggestions"), count: suggested.count)
                            .frame(height: 16).padding(.top, 4)
                        LazyVStack(alignment: .leading, spacing: 12) {
                            ForEach(suggested) { card(.task($0)).frame(maxWidth: 342) }
                        }
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.scrollIndicators(.hidden)
            HStack(spacing: 11) {
                TextField("", text: $draft)
                    .focused($composerFocused)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
                    .arcaPlaceholder(L("맡길 일을 적어주세요", "Hand something off"), isEmpty: draft.isEmpty)
                    .onSubmit(add)
                ArcaPrimaryRoundButton(symbol: "arrow.up", label: L("할 일 추가", "Add task"), action: add)
                    .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .padding(.leading, 20).padding(.trailing, 7).frame(height: 52)
            .arcaGlass(radius: 26, floating: true, desktop: true)
            .frame(maxWidth: 342).frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 12).padding(.top, 14).padding(.bottom, 12)
    }

    @ViewBuilder
    private func card(_ item: Selection) -> some View {
        Group {
            switch item {
            case .reply(let reply):
                ArcaActionCard(caption: "\(reply.sourceRaw == "gmail" ? L("메일", "Email") : "Slack") · \(reply.author.isEmpty ? reply.channel : reply.author)",
                               symbol: reply.stateRaw == "failed" ? "exclamationmark.circle" : "envelope",
                               symbolAsset: reply.stateRaw == "failed" ? "MacActionsAlert"
                                : reply.stateRaw == "sent" ? "MacActionsDone"
                                : reply.sourceRaw == "gmail" ? "MacChatMail" : "MacActionsMessage", captionLineLimit: 1,
                               captionInsets: EdgeInsets(top: 0, leading: 2.67, bottom: 0, trailing: 2),
                               selected: active?.id == item.id) {
                    selectButton(item, muted: reply.stateRaw == "proposed" ? ChatDraftLabels.status + " · " : nil,
                                 title: reply.stateRaw == "sent" ? L("자세히 보기", "View details")
                        : reply.stateRaw == "sending" ? L("보내는 중", "Sending")
                        : reply.stateRaw == "failed" ? L("다시 보내기", "Send again")
                        : reply.sourceRaw == "gmail" ? ChatDraftLabels.reviewEmail : ChatDraftLabels.review)
                }
            case .proposal(let proposal):
                ArcaActionCard(caption: proposal.summary.isEmpty ? proposal.subject : proposal.summary,
                               symbol: proposal.kindRaw == "calendar" ? "calendar" : "checklist",
                               symbolAsset: proposal.kindRaw == "calendar" ? "MacActionsCalendar" : "MacActionsChecklist", captionLineLimit: 1,
                               captionInsets: EdgeInsets(top: 0, leading: 2.67, bottom: 0, trailing: 2),
                               selected: active?.id == item.id, captionIsMarkdown: !proposal.summary.isEmpty) {
                    selectButton(item, title: L("제안 확인", "Review action"))
                }
            case .task(let task):
                ArcaActionCard(caption: task.title, symbol: task.state == .failed ? "exclamationmark.circle" : "checklist",
                               symbolAsset: task.state == .failed ? "MacActionsAlert" : task.state == .done ? "MacActionsDone"
                                : task.state == .needsUser ? "MacChatMail" : "MacActionsChecklist", captionLineLimit: 1,
                               captionInsets: EdgeInsets(top: 0, leading: 2.67, bottom: 0, trailing: 2),
                               selected: active?.id == item.id) {
                    if suggestions.contains(where: { $0.uid == task.uid }) {
                        Button {
                            guard task.isTossable(at: level), task.state == .open else { return }
                            TaskEngine.shared.toss(task)
                            segment = .running
                            selection = .task(task)
                        } label: {
                            pillText(muted: ActionsTaskInfo.urgencyAndDue(task) + " · ",
                                     title: L("맡기기", "Let Arca do it"))
                        }.buttonStyle(.plain)
                        .arcaInteractiveCursor(enabled: task.isTossable(at: level) && task.state == .open)
                    } else {
                        selectButton(item,
                                     muted: task.state == .done || task.state == .failed ? nil
                                        : (task.state == .needsUser ? ChatDraftLabels.status + " · " : "")
                                            + ActionsTaskInfo.urgencyAndDue(task) + " · ",
                                     title: task.state == .needsUser ? ChatDraftLabels.review
                                        : task.state == .failed ? L("다시 시도", "Try again")
                                        : task.state == .running || task.state == .tossed ? L("진행 상황", "View progress")
                                        : task.state == .done ? L("결과 보기", "View result") : L("할 일 확인", "Review task"))
                    }
                }
                .contextMenu {
                    ActionsTaskMenu(task: task, onEvent: handle)
                    if !task.autonomyRationale.isEmpty { Text(task.autonomyRationale) }
                }
            }
        }
        .contentShape(RoundedRectangle(cornerRadius: 26))
        .onTapGesture { select(item) }
        .arcaInteractiveCursor()
    }

    private func selectButton(_ item: Selection, muted: String? = nil, title: String) -> some View {
        Button { select(item) } label: { pillText(muted: muted, title: title) }.buttonStyle(.plain)
            .arcaInteractiveCursor()
    }

    private func isReview(_ item: Selection) -> Bool {
        switch item {
        case .reply(let reply): return ["proposed", "failed", "sending"].contains(reply.stateRaw)
        case .task(let task): return shouldReview(task)
        case .proposal: return false
        }
    }

    private var editableFieldHasFocus: Bool {
        if composerFocused || showQuickAdd { return true }
        let responder = NSApplication.shared.keyWindow?.firstResponder
        if let editor = responder as? NSTextView { return editor.isEditable }
        if let field = responder as? NSTextField { return field.isEditable && field.isEnabled }
        return false
    }

    private func select(_ item: Selection) {
        focusNextAutomaticReview = false
        selection = item
        reviewFocusRequest = isReview(item) ? UUID() : nil
    }

    private func selectAutomatically(_ item: Selection?) {
        let mayFocus = focusNextAutomaticReview
        focusNextAutomaticReview = false
        let changed = selection?.id != item?.id
        selection = item
        guard changed else { return }
        reviewFocusRequest = nil
        guard mayFocus, !editableFieldHasFocus, let item, isReview(item) else { return }
        reviewFocusRequest = UUID()
    }

    private func skippedReview() {
        focusNextAutomaticReview = true
        reviewFocusRequest = nil
        selection = nil
    }

    private func focusRequest(for id: UUID) -> Binding<UUID?> {
        Binding(get: { selection?.id == id ? reviewFocusRequest : nil },
                set: { if selection?.id == id { reviewFocusRequest = $0 } })
    }

    private func shouldReview(_ task: TodoTask) -> Bool {
        task.state == .needsUser || (task.state == .failed && ActionsTaskInfo.hasDraftInLatestRun(task))
            || (segment == .needsYou && task.state == .running && ActionsTaskInfo.hasDraftInLatestRun(task))
    }

    private func pillText(muted: String?, title: String) -> some View {
        HStack(spacing: 0) {
            if let muted { Text(muted).foregroundStyle(ArcaTheme.mute).fontWeight(.regular) }
            Text(title)
        }
        .frame(maxWidth: .infinity, minHeight: 50).contentShape(Capsule())
    }

    @ViewBuilder private var detail: some View {
        if let active {
            switch active {
            case .reply(let reply):
                if reply.stateRaw == "sent" {
                    receipt(.proposal(reply))
                } else {
                    ActionsReviewBody(subject: .proposal(reply), onSent: sent, onClose: skippedReview,
                                      onOpenRecording: onOpenRecording, desktop: true, onEvent: handle,
                                      focusRequest: focusRequest(for: reply.uid))
                        .id(reply.uid)
                }
            case .task(let task):
                if shouldReview(task) {
                    ActionsReviewBody(subject: .task(task), onSent: sent, onClose: skippedReview,
                                      onOpenRecording: onOpenRecording, desktop: true, project: project(task),
                                      sourceSession: sourceSession(task), onEvent: handle,
                                      focusRequest: focusRequest(for: task.uid))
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
                                        if !task.autonomyRationale.isEmpty {
                                            Text(task.autonomyRationale).arcaTypography(size: 15, lineHeight: 20)
                                                .foregroundStyle(ArcaTheme.dim)
                                        }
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
                        ProposalCard(proposal: proposal).id(proposal.uid).padding(20).frame(maxWidth: 434)
                            .frame(maxWidth: .infinity)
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
            ArcaHeaderTitlePill(title: title, desktop: true)
            Spacer()
        }
        .overlay(alignment: .trailing) {
            if let active, showsMenu {
                ArcaHeaderRoundMenu(label: L("더 보기", "More")) {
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
                }
                .popover(item: $replyControls) { reply in
                    ReplyApprovalRow(proposal: reply, adaptiveStyle: true)
                        .padding(20).frame(width: 420)
                        .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
                }
            }
        }
        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8).frame(height: 65)
    }

    private func receipt(_ subject: ActionsReceiptScreen.Subject, project: ActionsBoard.Project? = nil) -> some View {
        let title: String
        switch subject {
        case .proposal: title = L("보냈어요", "Sent")
        case .task: title = L("완료", "Completed")
        }
        return VStack(spacing: 0) {
            detailHeader(title)
            ScrollView { ActionsReceiptBody(subject: subject, project: project, onEvent: handle).padding(.top, 4) }
        }
    }

    private func sourceSession(_ task: TodoTask) -> RecordingSession? {
        guard task.sourceRaw.hasPrefix("meeting:") else { return nil }
        let directory = String(task.sourceRaw.dropFirst("meeting:".count))
        return sessions.first { $0.directoryName == directory }
    }

    private func project(_ task: TodoTask) -> ActionsBoard.Project? {
        guard task.sourceRaw.hasPrefix("meeting:") else { return nil }
        return ActionsBoard.projects(sessions: sessions, tasks: tasks).first { $0.meetingSource == task.sourceRaw }
    }

    private func sent(_ subject: ActionsReviewScreen.Subject) {
        let id: UUID
        switch subject {
        case .proposal(let reply): id = reply.uid
        case .task(let task): id = task.uid
        }
        guard selection?.id == id, segment != .done else { return }
        focusNextAutomaticReview = false
        reviewFocusRequest = nil
        segment = .done
        switch subject {
        case .proposal(let p): selection = .reply(p)
        case .task(let t): selection = .task(t)
        }
    }

    private func handle(_ event: ActionsEvent) {
        switch event {
        case .reviewProposal(let p): segment = .needsYou; select(.reply(p))
        case .reviewTask(let t): segment = .needsYou; select(.task(t))
        case .receipt(let p): segment = .done; selection = .reply(p)
        case .receiptTask(let t): segment = .done; selection = .task(t)
        case .openTask(let t): taskDetails = t
        case .result(let t): result = t
        case .completedHistory: segment = .done
        case .recording(let directory): onOpenRecording(directory)
        case .addTask: showQuickAdd = true
        }
    }

    private func add() {
        let title = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        let task = TodoTask(title: title)
        context.insert(task)
        try? context.save()
        draft = ""
        focusNextAutomaticReview = false
        reviewFocusRequest = nil
        segment = .needsYou
        selection = .task(task)
        Task { await TaskEngine.shared.classify(task) }
    }
}

#if DEBUG
extension MacActionsContent {
    static func preview(tasks: [TodoTask], replies: [ReplyProposal], proposals: [ActionProposal],
                        sessions: [RecordingSession], segment: Segment = .needsYou,
                        selection: Selection? = nil) -> MacActionsContent {
        var view = MacActionsContent(tasks: tasks, replies: replies, proposals: proposals, sessions: sessions,
                                     onCommand: { _ in }, onOpenRecording: { _ in })
        view._segment = State(initialValue: segment)
        view._selection = State(initialValue: selection)
        return view
    }
}
#endif
#endif
