#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct TodoColumn: View {
    @Environment(\.modelContext) private var context
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw != "done" && $0.stateRaw != "trashed" },
           sort: \TodoTask.createdAt, order: .reverse) private var tasks: [TodoTask]
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "done" },
           sort: \TodoTask.updatedAt, order: .reverse) private var completed: [TodoTask]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "proposed" },
           sort: \ReplyProposal.createdAt, order: .reverse) private var proposals: [ReplyProposal]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "failed" },
           sort: \ReplyProposal.createdAt, order: .reverse) private var failedProposals: [ReplyProposal]
    @Query private var sentProposals: [ReplyProposal]
    @AppStorage("autonomyLevel") private var autonomyRaw = AutonomyLevel.readOnly.rawValue
    // Unused in the body; forces a re-render when the app language changes.
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "korean"
    @State private var draft = ""
    @State private var management: Management?
    @State private var showMenu = false

    private enum Management: String, Identifiable {
        case add, suggestions, completed, handled, autonomy
        var id: String { rawValue }
    }

    init() {
        // Bound the sent-report query in the predicate — an unbounded query
        // would materialize every proposal ever sent on each store change.
        let cutoff = Date.now.addingTimeInterval(-24 * 3600)
        let floor = Date.distantPast
        _sentProposals = Query(
            filter: #Predicate<ReplyProposal> {
                $0.stateRaw == "sent" && ($0.sentAt ?? floor) >= cutoff
            },
            sort: \ReplyProposal.sentAt, order: .reverse)
    }

    private var level: AutonomyLevel { AutonomyLevel(rawValue: autonomyRaw) ?? .readOnly }
    private var humanTasks: [TodoTask] {
        tasks.filter(TodoTriage.needsHuman).sorted(by: TodoTriage.humanOrder)
    }
    private var suggestions: [TodoTask] {
        tasks.filter { !TodoTriage.needsHuman($0) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Button { showMenu = true } label: {
                    Text(L("확인이 필요해요", "Needs you"))
                }
                .buttonStyle(.plain)
                .help(L("할 일 추가, 제안, 완료 및 자율성 보기", "Add tasks, view suggestions, completed work and autonomy"))
                .notchDashboardPresentation(isPresented: showMenu)
                .popover(isPresented: $showMenu) {
                    VStack(alignment: .leading, spacing: 12) {
                        Button(L("할 일 추가하기", "Add a task")) { openManagement(.add) }
                        Button(L("ARCA 제안 \(suggestions.count)개", "ARCA suggestions (\(suggestions.count))")) {
                            openManagement(.suggestions)
                        }
                        Button(L("완료", "Completed")) { openManagement(.completed) }
                        Button(L("처리했어요", "Handled for you")) { openManagement(.handled) }
                        Divider()
                        Button(level.label) { openManagement(.autonomy) }
                    }
                    .buttonStyle(.plain).padding(16).frame(width: 280, alignment: .leading)
                    .foregroundStyle(ArcaTheme.ink).environment(\.colorScheme, .dark)
                }
                Spacer()
                Text("\(proposals.count + failedProposals.count + humanTasks.count)")
            }
            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
            .foregroundStyle(ArcaTheme.mute)
            .frame(height: 16)
            .padding(.horizontal, 8).padding(.top, 4)
            .notchDashboardPresentation(isPresented: management != nil)
            .popover(item: $management) { selection in
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        switch selection {
                        case .add:
                            Text(L("할 일 추가하기", "Add a task")).font(.headline)
                            addBar
                        case .suggestions:
                            Text(L("ARCA 제안", "ARCA suggestions")).font(.headline)
                            ForEach(suggestions) { task in
                                TodoTaskRow(task: task, level: level)
                            }
                            if suggestions.isEmpty { Text(L("제안이 없어요", "No suggestions")) }
                        case .completed:
                            completedSection
                            if completed.isEmpty { Text(L("완료한 일이 없어요", "No completed tasks")) }
                        case .handled:
                            reportsSection
                            if recentReports.isEmpty { Text(L("최근 처리한 일이 없어요", "Nothing handled in the last 24 hours")) }
                        case .autonomy:
                            Text(level.label).font(.headline)
                            Text(level.detail)
                        }
                    }.padding(18)
                }
                .frame(width: 420, height: selection == .add || selection == .autonomy ? 150 : 360)
                .foregroundStyle(ArcaTheme.ink).environment(\.colorScheme, .dark)
                }

            ScrollView {
                LazyVStack(spacing: 10) {
                    ForEach(proposals) { proposal in
                        proposalCard(proposal)
                    }
                    ForEach(failedProposals) { proposal in
                        proposalCard(proposal)
                    }
                    ForEach(humanTasks) { task in
                        NotchActionDetailCard(caption: task.title, symbol: "doc.text",
                                              symbolAsset: "MacNotchDocument", status: taskStatus(task), actionTitle: L("할 일 보기", "Review task")) {
                            TodoTaskRow(task: task, level: level)
                        }
                    }
                }
            }
            .overlay {
                if humanTasks.isEmpty && proposals.isEmpty && failedProposals.isEmpty {
                    Text(L("확인이 필요한 일이 없어요.", "Nothing needs your attention."))
                        .arcaTypography(size: 13, lineHeight: 18)
                        .multilineTextAlignment(.center).foregroundStyle(ArcaTheme.mute)
                }
            }
        }
    }

    private func openManagement(_ selection: Management) {
        showMenu = false
        management = selection
    }

    private func taskStatus(_ task: TodoTask) -> String? {
        if let due = task.dueAt { return TodoTriage.dueLabel(for: due).text }
        switch task.state {
        case .failed: return L("하지 못했어요", "Couldn't finish")
        case .running: return L("진행 중", "Running")
        case .tossed: return L("맡긴 일", "Delegated")
        default:
            return task.urgency == .now || task.urgency == .today ? task.urgency.label : nil
        }
    }

    private func proposalCard(_ proposal: ReplyProposal) -> some View {
        NotchActionDetailCard(
            caption: proposal.question ?? L("\(proposal.author)님에게 답장", "Reply to \(proposal.author)"),
            symbol: proposal.sourceRaw == "gmail" ? "envelope" : "bubble.left",
            status: proposal.stateRaw == "failed" ? L("보내지 못했어요", "Couldn't send") : L("초안", "Draft"),
            actionTitle: L("답장 검토", "Review reply")) {
                if proposal.stateRaw == "failed" {
                    failedRow(proposal)
                } else {
                    ReplyApprovalRow(proposal: proposal)
                }
            }
    }

    /// What ARCA already handled (last 24h) — the "나 이거 처리했어!" report.
    private var recentReports: [ReplyProposal] {
        Array(sentProposals.prefix(3))
    }

    /// A send that failed must stay visible with a way to retry — a card that
    /// silently vanishes reads as "handled" when it wasn't.
    private func failedRow(_ proposal: ReplyProposal) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .top, spacing: 6) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.caption2)
                    .foregroundStyle(.orange)
                Text(proposal.question
                     ?? L("Reply to \(proposal.author)", ko: "\(proposal.author)님에게 답장"))
                    .font(.caption)
                    .foregroundStyle(.white.opacity(0.85))
                    .lineLimit(2)
                Spacer()
            }
            HStack(spacing: 8) {
                Text(L("Couldn't send", ko: "보내지 못했어요"))
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.orange)
                Spacer()
                Button(L("Skip", ko: "건너뛰기")) {
                    AmbientOps.shared.skip(proposal, context: context)
                }
                .buttonStyle(.arcaPress)
                .font(.caption)
                .foregroundStyle(.secondary)
                Button {
                    Task { @MainActor in
                        await AmbientOps.shared.approve(proposal, context: context)
                    }
                } label: {
                    Text(L("Send again", ko: "다시 보내기"))
                        .font(.caption.weight(.bold))
                        .padding(.horizontal, 9).padding(.vertical, 4)
                        .background(.orange.opacity(0.85), in: Capsule())
                        .foregroundStyle(.white)
                }
                .buttonStyle(.arcaPress)
            }
        }
        .padding(10)
        .background(.orange.opacity(0.07), in: RoundedRectangle(cornerRadius: 11))
        .overlay {
            RoundedRectangle(cornerRadius: 11)
                .strokeBorder(.orange.opacity(0.3), lineWidth: 1)
        }
    }

    private var reportsSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(L("Handled for you", ko: "처리했어요"), systemImage: "checkmark.seal.fill")
                .font(.caption.weight(.bold))
                .foregroundStyle(.green)
            ForEach(recentReports) { proposal in
                HStack(alignment: .top, spacing: 6) {
                    Image(systemName: proposal.autoSent ? "sparkles" : "paperplane.fill")
                        .font(.system(size: 9))
                        .foregroundStyle(.green.opacity(0.8))
                        .padding(.top, 2)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(proposal.question
                             ?? L("Replied to \(proposal.author)", ko: "\(proposal.author)님에게 답장했어요"))
                            .font(.caption)
                            .foregroundStyle(.white.opacity(0.78))
                            .lineLimit(2)
                        HStack(spacing: 5) {
                            if proposal.autoSent {
                                Text(L("auto-handled", ko: "자동 처리"))
                                    .font(.system(size: 12, weight: .bold))
                                    .padding(.horizontal, 5).padding(.vertical, 1.5)
                                    .background(.green.opacity(0.18), in: Capsule())
                                    .foregroundStyle(.green)
                            }
                            if let attachment = proposal.attachmentName {
                                Label(attachment, systemImage: "paperclip")
                                    .font(.system(size: 12, weight: .semibold))
                                    .foregroundStyle(.white.opacity(0.5))
                                    .lineLimit(1)
                            }
                            if let sentAt = proposal.sentAt {
                                Text(sentAt, style: .relative)
                                    .font(.system(size: 12))
                                    .foregroundStyle(.white.opacity(0.4))
                            }
                        }
                    }
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.green.opacity(0.06), in: RoundedRectangle(cornerRadius: 9))
            }
        }
        .padding(.top, 2)
    }

    private var addBar: some View {
        HStack(spacing: 6) {
            TextField(L("할 일 추가하기", "Add a task"), text: $draft)
                .textFieldStyle(.plain)
                .font(.caption)
                .padding(.horizontal, 10).padding(.vertical, 7)
                .background(.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 9))
                .onSubmit(add)
            Button(action: add) {
                Image(systemName: "plus.circle.fill")
                    .foregroundStyle(draft.isEmpty ? .white.opacity(0.3) : ArcaTheme.idle)
            }
            .buttonStyle(.arcaPress)
            .disabled(draft.isEmpty)
        }
    }

    private func add() {
        let title = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        draft = ""
        let task = TodoTask(title: title)
        context.insert(task)
        try? context.save()
        // ARCA judges autonomy in the background.
        Task { await TaskEngine.shared.classify(task) }
    }

    private var completedSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(L("완료", "Completed"), systemImage: "checkmark.seal.fill")
                .font(.caption.weight(.bold))
                .foregroundStyle(.green)
            ForEach(completed.prefix(3)) { task in
                VStack(alignment: .leading, spacing: 2) {
                    Text(task.title)
                        .font(.caption)
                        .foregroundStyle(.white.opacity(0.78))
                        .lineLimit(1)
                    if let result = task.resultMarkdown, !result.isEmpty {
                        Text(result)
                            .font(.caption)
                            .foregroundStyle(.white.opacity(0.45))
                            .lineLimit(2)
                    }
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.white.opacity(0.035), in: RoundedRectangle(cornerRadius: 9))
            }
        }
        .padding(.top, 4)
    }
}

struct NotchActionDetailCard<Detail: View>: View {
    var caption: String
    var symbol: String
    var symbolAsset: String? = nil
    var status: String?
    var actionTitle: String
    @ViewBuilder var detail: () -> Detail
    @State private var showingDetail = false

    var body: some View {
        Button { showingDetail = true } label: {
            ArcaActionCard(caption: caption, symbol: symbol, symbolAsset: symbolAsset, trailingLabel: "") {
                HStack(spacing: 0) {
                    if let status { Text("\(status) · ").foregroundStyle(ArcaTheme.mute) }
                    Text(actionTitle)
                }
            }
        }
        .buttonStyle(.plain)
        .help(caption)
        .notchDashboardPresentation(isPresented: showingDetail)
        .popover(isPresented: $showingDetail) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12, content: detail).padding(16)
            }
            .frame(width: 440, height: 400)
            .foregroundStyle(ArcaTheme.ink).environment(\.colorScheme, .dark)
        }
    }
}

struct TodoTaskRow: View {
    @Bindable var task: TodoTask
    let level: AutonomyLevel
    var adaptiveStyle = false
    @Environment(\.modelContext) private var context
    @State private var hovering = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .top, spacing: 8) {
                Button {
                    task.state = .done
                    task.touch()
                    try? context.save()
                    RelaySync.shared.scheduleSync()
                } label: {
                    Image(systemName: task.state == .done ? "checkmark.circle.fill" : "circle")
                        .foregroundStyle(adaptiveStyle ? ArcaTheme.mute : .white.opacity(0.5))
                }
                .buttonStyle(.arcaPress)

                VStack(alignment: .leading, spacing: 2) {
                    Text(task.title)
                        .font(.callout)
                        .strikethrough(task.state == .done)
                    if task.dueAt != nil || task.urgency == .now || task.urgency == .today {
                        HStack(spacing: 5) {
                            if task.urgency == .now || task.urgency == .today {
                                Text(task.urgency.label)
                                    .font(.system(size: 12, weight: .bold))
                                    .padding(.horizontal, 5).padding(.vertical, 1.5)
                                    .background(ArcaTheme.ember.opacity(0.22), in: Capsule())
                                    .foregroundStyle(adaptiveStyle ? ArcaTheme.ink : ArcaTheme.ember)
                            }
                            if let due = task.dueAt {
                                let label = TodoTriage.dueLabel(for: due)
                                Label(label.text, systemImage: "calendar")
                                    .font(.system(size: 12, weight: .semibold))
                                    .padding(.horizontal, 5).padding(.vertical, 1.5)
                                    .background(label.tint.opacity(0.18), in: Capsule())
                                    .foregroundStyle(adaptiveStyle ? ArcaTheme.ink : label.tint)
                            }
                        }
                        .padding(.top, 1)
                    }
                    if !task.autonomyRationale.isEmpty {
                        Text(task.autonomyRationale)
                            .font(.caption)
                            .foregroundStyle(adaptiveStyle ? ArcaTheme.dim : .white.opacity(0.45))
                            .lineLimit(2)
                    }
                    statusLine
                    if task.planJSON != nil {
                        PlanStepList(steps: ActionPlan.decode(task.planJSON), adaptiveStyle: adaptiveStyle) {
                            await ActionPlanRunner.run(task, context: context)
                        }
                        .padding(.top, 2)
                    }
                }
                Spacer(minLength: 4)
                if hovering {
                    Button {
                        withAnimation(.spring(duration: 0.3)) {
                            task.state = .trashed
                            task.touch()
                            try? context.save()
                        }
                        RelaySync.shared.scheduleSync()
                    } label: {
                        Image(systemName: "trash")
                            .font(.caption2)
                            .foregroundStyle(adaptiveStyle ? ArcaTheme.mute : .white.opacity(0.55))
                            .frame(width: 20, height: 20)
                            .background(adaptiveStyle ? ArcaTheme.surface3 : .white.opacity(0.1), in: Circle())
                    }
                    .buttonStyle(.arcaPress)
                    .transition(.opacity.combined(with: .scale(scale: 0.92)))
                    .help(L("삭제하면 맡기지 않고 다시 보이지 않아요",
                            "Delete it. It won't be tossed or come back."))
                }
                tossButton
            }
        }
        .padding(10)
        .background(adaptiveStyle ? ArcaTheme.surface : .white.opacity(0.05), in: RoundedRectangle(cornerRadius: 11))
        .onHover { inside in
            withAnimation(.easeOut(duration: 0.15)) { hovering = inside }
        }
    }

    @ViewBuilder private var statusLine: some View {
        switch task.state {
        case .running:
            HStack(spacing: 6) {
                ArcaPet(size: 22, mood: .working)
                    .frame(width: 20, height: 20)
                Text(L("ARCA가 하는 중이에요", "ARCA is on it")).font(.caption)
                    .foregroundStyle(adaptiveStyle ? ArcaTheme.o1 : ArcaTheme.ember)
            }
        case .done where task.resultMarkdown != nil:
            Text(task.resultMarkdown ?? "").font(.caption)
                .foregroundStyle(adaptiveStyle ? ArcaTheme.dim : .white.opacity(0.6)).lineLimit(3)
        case .failed:
            Text(task.resultMarkdown ?? L("하지 못했어요", "Couldn't finish")).font(.caption)
                .foregroundStyle(adaptiveStyle ? ArcaTheme.o1 : .orange)
        default:
            EmptyView()
        }
    }

    @ViewBuilder private var tossButton: some View {
        if task.isTossable(at: level) && task.state == .open {
            Button {
                TaskEngine.shared.toss(task)
            } label: {
                Text(L("맡기기", "Toss"))
                    .font(.caption.weight(.bold))
                    .padding(.horizontal, 9).padding(.vertical, 4)
                    .background(ArcaTheme.idle, in: Capsule())
                    .foregroundStyle(.white)
            }
            .buttonStyle(.arcaPress)
            .help(L("ARCA가 대신 할 수 있어요: \(task.autonomyRationale)",
                    "ARCA can run this: \(task.autonomyRationale)"))
        } else if task.actionKind == .manual && task.state == .open && !task.autonomyRationale.isEmpty {
            Image(systemName: "person.fill")
                .font(.caption2)
                .foregroundStyle(adaptiveStyle ? ArcaTheme.mute : .white.opacity(0.35))
                .help(L("직접 해야 하는 일이에요", "This one needs you"))
        }
    }
}
#endif
