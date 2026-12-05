#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct CompanionTodoRail: View {
    var onHide: (() -> Void)? = nil
    @Environment(\.modelContext) private var context
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw != "trashed" },
           sort: \TodoTask.updatedAt, order: .reverse) private var allTasks: [TodoTask]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "proposed" || $0.stateRaw == "failed" },
           sort: \ReplyProposal.createdAt, order: .reverse) private var pendingReplies: [ReplyProposal]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "sent" && $0.planJSON != nil },
           sort: \ReplyProposal.createdAt, order: .reverse) private var sentReplies: [ReplyProposal]
    private var sentProposals: [ReplyProposal] {
        sentReplies.filter { ($0.sentAt ?? .distantPast) > .now.addingTimeInterval(-12 * 3600) }
    }
    @Query(filter: #Predicate<ActionProposal> { $0.stateRaw == "proposed" || $0.stateRaw == "failed" },
           sort: \ActionProposal.createdAt, order: .reverse) private var actionProposals: [ActionProposal]
    @AppStorage("autonomyLevel") private var autonomyRaw = AutonomyLevel.readOnly.rawValue
    @State private var draft = ""
    @State private var showProcessed = true
    @State private var showSuggestions = false
    @State private var showQuickAdd = false

    private var level: AutonomyLevel { AutonomyLevel(rawValue: autonomyRaw) ?? .readOnly }
    private var processed: [TodoTask] {
        allTasks.filter { $0.state == .done }.prefix(8).map { $0 }
    }
    private var needsYou: [TodoTriage.NeedsYouItem] {
        TodoTriage.needsYou(tasks: allTasks, replies: pendingReplies, proposals: actionProposals, level: level)
    }
    private var runningTasks: [TodoTask] {
        allTasks.filter { $0.state == .running || $0.state == .tossed }
    }
    private var suggestions: [TodoTask] {
        let waiting = Set(needsYou.map(\.id))
        return allTasks.filter { $0.state == .open && !waiting.contains($0.uid) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                ArcaTitleMenu(title: L("확인이 필요해요", "Needs you"), size: 16, lineHeight: 20,
                              weight: .semibold, tracking: -0.16) {
                    Button(L("할 일 추가", "Add task")) { showQuickAdd = true }
                    Button(L("Arca의 제안 \(suggestions.count)개", "\(suggestions.count) Arca suggestions")) { showSuggestions = true }
                    Toggle(L("대신 처리한 일 보기", "Show handled tasks"), isOn: $showProcessed)
                }
                .help(L("할 일 추가 및 Arca의 제안", "Add tasks and view Arca suggestions"))
                .accessibilityLabel(L("확인 패널 메뉴", "Needs you menu"))
                .accessibilityValue(L("제안 \(suggestions.count)개", "\(suggestions.count) suggestions"))
                Spacer()
                if let onHide {
                    Button(action: onHide) {
                        Image("MacInspector").renderingMode(.template).resizable()
                            .frame(width: 20, height: 20)
                            .frame(width: 36, height: 36).arcaGlass(radius: 18, desktop: true)
                    }
                    .buttonStyle(.plain)
                    .arcaInteractiveCursor()
                    .accessibilityLabel(L("확인 패널 숨기기", "Hide inspector"))
                    .help(L("확인 패널 숨기기", "Hide inspector"))
                }
            }
            .padding(.leading, 4)
            .frame(height: 43)

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    if needsYou.isEmpty {
                        emptyLine(L("지금 확인할 일이 없어요. 메일이 오면 일정과 마감을 읽어서 여기서 물어볼게요.",
                                    "Nothing needs you right now. When mail arrives, I’ll ask about dates and deadlines here."))
                    }
                    ForEach(needsYou) { item in
                        switch item {
                        case .reply(let reply): CompanionReplyCard(proposal: reply)
                        case .proposal(let proposal): CompanionActionProposalCard(proposal: proposal)
                        case .task(let task): CompanionInspectorTaskCard(task: task, level: level)
                        }
                    }
                    if !runningTasks.isEmpty {
                        sectionLabel(L("진행 중", "Running"), count: runningTasks.count)
                        ForEach(runningTasks) { task in
                            CompanionInspectorTaskCard(task: task, level: level)
                        }
                    }
                    processedSection
                }
                .padding(.bottom, 16)
            }
            .scrollIndicators(.hidden)
        }
        .padding(.horizontal, 16)
        .padding(.top, 14)
        .foregroundStyle(ArcaTheme.ink)
        .tint(ArcaTheme.ember)
        .background(ArcaTheme.bg)
        .sheet(isPresented: $showQuickAdd) { quickAddSheet }
        .sheet(isPresented: $showSuggestions) { suggestionsSheet }
    }

    private var quickAddSheet: some View {
        CompanionTaskQuickAddSheet(draft: $draft, add: add) { showQuickAdd = false }
    }

    private var suggestionsSheet: some View {
        CompanionTaskSuggestionsSheet(tasks: suggestions, level: level) { showSuggestions = false }
    }

    private func sectionLabel(_ title: String, count: Int) -> some View {
        HStack(spacing: 8) {
            Text(title)
            Spacer()
            Text(count.formatted()).monospacedDigit()
        }
        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
        .foregroundStyle(ArcaTheme.mute)
        .padding(.horizontal, 8)
        .padding(.top, 4)
    }

    private var processedSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            sectionLabel(L("대신 처리했어요", "Handled for you"),
                         count: processed.count + sentProposals.count)
                .contextMenu {
                    Toggle(L("대신 처리한 일 보기", "Show handled tasks"), isOn: $showProcessed)
                }
            if showProcessed {
                if processed.isEmpty && sentProposals.isEmpty {
                    emptyLine(L("대신 처리한 일이 생기면 여기에 보여요.", "Tasks I handle for you show up here."))
                } else {
                    VStack(spacing: 0) {
                        ForEach(processed) { task in
                            CompanionHandledTaskRow(task: task)
                            if task.id != processed.last?.id {
                                Rectangle().fill(ArcaTheme.line).frame(height: 1)
                            }
                        }
                        ForEach(sentProposals) { proposal in
                            ReplyApprovalRow(proposal: proposal, adaptiveStyle: true)
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 4)
                    .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
                }
            }
        }
    }

    private func emptyLine(_ text: String) -> some View {
        Text(text)
            .arcaTypography(size: 13, lineHeight: 18)
            .foregroundStyle(ArcaTheme.mute)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
    }

    private func add() {
        let title = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        draft = ""
        let task = TodoTask(title: title)
        context.insert(task)
        try? context.save()
        Task { await TaskEngine.shared.classify(task) }
    }
}

struct CompanionTaskQuickAddSheet: View {
    @Binding var draft: String
    var add: () -> Void
    var close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            CompanionTaskHelperHeader(title: L("할 일 추가", "Add task"), close: close)
            ArcaComposerShell(desktop: true) {
                TextField("", text: $draft)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
                    .arcaPlaceholder(L("맡길 일을 적어주세요", "Add something to hand off"),
                                     isEmpty: draft.isEmpty, size: 16, lineHeight: 20, tracking: -0.16)
                    .onSubmit(add)
                ArcaPrimaryRoundButton(symbol: "plus", label: L("할 일 추가", "Add task"), action: add)
                    .opacity(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? 0.4 : 1)
                    .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(24)
        .frame(width: 420)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
    }
}

struct CompanionTaskSuggestionsSheet: View {
    var tasks: [TodoTask]
    var level: AutonomyLevel
    var close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            CompanionTaskHelperHeader(title: L("Arca의 제안", "Arca suggestions"), close: close)
            ScrollView {
                VStack(spacing: 12) {
                    if tasks.isEmpty {
                        Text(L("아직 제안이 없어요", "No suggestions yet"))
                            .arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.mute)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(16)
                            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
                    }
                    ForEach(tasks) { task in
                        TodoTaskRow(task: task, level: level, adaptiveStyle: true)
                    }
                }
            }
        }
        .padding(24)
        .frame(width: 420, height: 480)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
    }
}

private struct CompanionTaskHelperHeader: View {
    var title: String
    var close: () -> Void

    var body: some View {
        ArcaFloatingHeader {
            ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close"), desktop: true, action: close)
                .keyboardShortcut(.cancelAction)
        } center: {
            ArcaHeaderTitlePill(title: title, desktop: true)
        } trailing: {
            EmptyView()
        }
    }
}

private struct CompanionInspectorTaskCard: View {
    let task: TodoTask
    let level: AutonomyLevel
    @State private var expanded = false
    @State private var reviewingFailedDraft = false

    private var steps: [PlanStep] { ActionPlan.ordered(ActionPlan.decode(task.planJSON)) }
    private var isDraftReview: Bool { task.state == .needsUser }

    var body: some View {
        Group {
            if task.state == .running {
                Button { reviewingFailedDraft = false; expanded = true } label: { runningCard }
                    .buttonStyle(.plain)
                    .arcaInteractiveCursor()
                    .accessibilityLabel(L("작업 검토: \(task.title)", "Review task: \(task.title)"))
            } else {
                ArcaActionCard(caption: task.title, symbol: task.state == .failed ? "exclamationmark.circle" : isDraftReview ? "envelope" : "checklist",
                               symbolAsset: task.state == .failed ? "MacActionsAlert" : isDraftReview ? "MacChatMail" : nil,
                               captionNote: ActionsTaskInfo.urgencyAndDue(task),
                               captionNoteAccent: task.urgency == .now || task.urgency == .today) {
                    Button { reviewingFailedDraft = false; expanded = true } label: {
                        HStack(spacing: 0) {
                            if isDraftReview {
                                Text(ChatDraftLabels.status + " · ")
                                    .foregroundStyle(ArcaTheme.mute).fontWeight(.regular)
                            }
                            Text(task.state == .failed ? L("다시 시도", "Try again")
                                 : isDraftReview ? ChatDraftLabels.review : L("할 일 확인", "Review task"))
                        }
                        .frame(maxWidth: .infinity, minHeight: 50)
                        .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .arcaInteractiveCursor()
                }
            }
        }
        .contextMenu {
            Button(L("할 일 확인", "Review task")) { reviewingFailedDraft = false; expanded = true }
        }
        .popover(isPresented: $expanded) {
            if reviewingFailedDraft {
                ActionsReviewScreen(subject: .task(task), onSent: { _ in expanded = false })
                    .frame(width: 460, height: 640)
            } else if task.state == .failed {
                ActionsTaskSheet(task: task, onReview: { _ in reviewingFailedDraft = true })
                    .frame(width: 460, height: 640)
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    if isDraftReview, let draft = task.resultMarkdown {
                        ScrollView {
                            Group {
                                if ActionsTaskInfo.resultIsMarkdown(task) {
                                    MarkdownText(draft, font: ArcaFont.font(15), tint: ArcaTheme.link)
                                } else {
                                    Text(draft).arcaTypography(size: 15, lineHeight: 20)
                                }
                            }
                                .foregroundStyle(ArcaTheme.ink)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(maxHeight: 320)
                    }
                    TodoTaskRow(task: task, level: level, adaptiveStyle: true)
                }
                .padding(16)
                .frame(width: 420)
                .foregroundStyle(ArcaTheme.ink)
                .background(ArcaTheme.bg)
            }
        }
    }

    private var runningCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                ArcaPet(size: 24, mood: .working).frame(width: 24, height: 24)
                Text(task.title)
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .lineLimit(1)
                Spacer(minLength: 0)
                if !steps.isEmpty {
                    Text(L("\(steps.count)개 중 \(steps.filter { $0.status == .done }.count)개", "\(steps.filter { $0.status == .done }.count) of \(steps.count)"))
                        .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.mute)
                }
            }
            .foregroundStyle(ArcaTheme.ink)

            if !steps.isEmpty {
                HStack(spacing: 4) {
                    ForEach(steps) { step in
                        Capsule()
                            .fill(step.status == .done ? ArcaTheme.ink
                                  : step.status == .running ? ArcaTheme.ember : ArcaTheme.progressTrack)
                            .frame(height: 5)
                    }
                }
                .accessibilityLabel(L("완료한 단계 \(steps.filter { $0.status == .done }.count)개, 전체 \(steps.count)개",
                                      "\(steps.filter { $0.status == .done }.count) of \(steps.count) steps completed"))
            }

            if let currentStep = steps.first(where: { $0.status == .running }) {
                Text(currentStep.label(korean: ArcaLanguage.isKorean))
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.dim)
                    .lineLimit(1)
            }
        }
        .padding(16)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
    }
}

private struct CompanionReplyCard: View {
    let proposal: ReplyProposal
    @State private var expanded = false
    @State private var reviewingFailure = false

    private var caption: String {
        let who = proposal.author.isEmpty ? proposal.channel : proposal.author
        return "\(proposal.sourceRaw == "gmail" ? L("메일", "Email") : "Slack") · \(who)"
    }

    var body: some View {
        ArcaActionCard(caption: caption,
                       symbol: proposal.stateRaw == "failed" ? "exclamationmark.circle" : proposal.sourceRaw == "gmail" ? "envelope" : "bubble.left",
                       symbolAsset: proposal.stateRaw == "failed" ? "MacActionsAlert" : proposal.sourceRaw == "gmail" ? "MacChatMail" : nil) {
            Button(action: openReview) {
                HStack(spacing: 0) {
                    if proposal.stateRaw == "failed" {
                        Text(L("다시 보내기", "Send again"))
                    } else {
                        Text(ChatDraftLabels.status + " · ")
                            .foregroundStyle(ArcaTheme.mute).fontWeight(.regular)
                        Text(proposal.sourceRaw == "gmail" ? ChatDraftLabels.reviewEmail : ChatDraftLabels.review)
                    }
                }
                .frame(maxWidth: .infinity, minHeight: 50)
                .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .arcaInteractiveCursor()
        }
        .contextMenu {
            Button(L("답장 확인", "Review reply"), action: openReview)
            ItemLinkCopyButton(kind: .approval, id: proposal.uid.uuidString)
        }
        .popover(isPresented: $expanded) {
            if reviewingFailure {
                ActionsReviewScreen(subject: .proposal(proposal), onSent: { _ in expanded = false })
                    .frame(width: 460, height: 640)
            } else {
                ReplyApprovalRow(proposal: proposal, adaptiveStyle: true)
                    .padding(16)
                    .frame(width: 420)
                    .foregroundStyle(ArcaTheme.ink)
                    .background(ArcaTheme.bg)
            }
        }
    }

    private func openReview() {
        reviewingFailure = proposal.stateRaw == "failed"
        expanded = true
    }

}

private struct CompanionActionProposalCard: View {
    let proposal: ActionProposal
    @State private var reviewing = false

    var body: some View {
        ArcaActionCard(caption: proposal.summary.isEmpty ? proposal.subject : proposal.summary,
                       symbol: proposal.kindRaw == "calendar" ? "calendar" : "checklist",
                       captionIsMarkdown: !proposal.summary.isEmpty) {
            Button { reviewing = true } label: {
                Text(proposal.stateRaw == "failed" ? L("실패한 작업 확인", "Review failed action") : L("제안 확인", "Review action"))
                    .frame(maxWidth: .infinity, minHeight: 50)
                    .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .arcaInteractiveCursor()
        }
        .contextMenu {
            Button(L("제안 확인", "Review action")) { reviewing = true }
            ItemLinkCopyButton(kind: .approval, id: proposal.uid.uuidString)
        }
        .popover(isPresented: $reviewing) {
            ProposalCard(proposal: proposal)
                .padding(16)
                .frame(width: 420)
                .foregroundStyle(ArcaTheme.ink)
                .background(ArcaTheme.bg)
        }
    }
}

private struct CompanionHandledTaskRow: View {
    let task: TodoTask
    @State private var showResult = false

    var body: some View {
        Button { showResult = true } label: {
            HStack(spacing: 10) {
                Image(systemName: "checkmark.circle.fill")
                    .foregroundStyle(ArcaTheme.ink)
                    .font(.system(size: 18))
                Text(task.title)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .lineLimit(1)
                Spacer(minLength: 0)
                Text(task.updatedAt, style: .time)
                    .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                    .foregroundStyle(ArcaTheme.mute)
            }
            .frame(height: 40)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
        .contextMenu {
            Button(L("결과 보기", "View result")) { showResult = true }
        }
        .popover(isPresented: $showResult) {
            VStack(alignment: .leading, spacing: 12) {
                Text(task.title).arcaText(.headline)
                Text(task.updatedAt, style: .relative)
                    .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                ScrollView {
                    Group {
                        if let result = task.resultMarkdown, ActionsTaskInfo.resultIsMarkdown(task) {
                            MarkdownText(result, font: ArcaFont.font(15), tint: ArcaTheme.link)
                        } else if let result = task.resultMarkdown {
                            Text(result).arcaTypography(size: 15, lineHeight: 20)
                        } else {
                            Text(L("결과가 비어 있어요.", "The result came back empty."))
                                .arcaTypography(size: 15, lineHeight: 20)
                        }
                    }
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 320)
            }
            .padding(20)
            .frame(width: 420)
            .foregroundStyle(ArcaTheme.ink)
            .background(ArcaTheme.bg)
        }
    }
}
#endif
