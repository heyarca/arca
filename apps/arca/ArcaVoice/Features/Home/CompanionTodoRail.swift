#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct CompanionTodoRail: View {
    var onHide: (() -> Void)? = nil

    @Environment(\.modelContext) private var context
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw != "done" && $0.stateRaw != "failed" && $0.stateRaw != "trashed" },
           sort: \TodoTask.createdAt, order: .reverse) private var openTasks: [TodoTask]
    @Query(sort: \TodoTask.updatedAt, order: .reverse) private var allTasks: [TodoTask]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "proposed" || $0.stateRaw == "sent" },
           sort: \ReplyProposal.createdAt, order: .reverse) private var allProposals: [ReplyProposal]
    private var proposals: [ReplyProposal] {
        allProposals.filter { p in
            p.stateRaw != "sent" || (p.planJSON != nil && (p.sentAt ?? .distantPast) > .now.addingTimeInterval(-12 * 3600))
        }
    }
    @AppStorage("autonomyLevel") private var autonomyRaw = AutonomyLevel.readOnly.rawValue
    @State private var draft = ""
    @State private var showProcessed = true
    @State private var showSuggestions = false

    private var level: AutonomyLevel { AutonomyLevel(rawValue: autonomyRaw) ?? .readOnly }
    private var processed: [TodoTask] {
        allTasks.filter { $0.state == .done || $0.state == .failed }.prefix(8).map { $0 }
    }
    private var humanTasks: [TodoTask] {
        openTasks.filter { $0.state != .running && TodoTriage.needsHuman($0) }
            .sorted(by: TodoTriage.humanOrder)
    }
    private var runningTasks: [TodoTask] {
        openTasks.filter { $0.state == .running }
    }
    private var suggestions: [TodoTask] {
        openTasks.filter { $0.state != .running && !TodoTriage.needsHuman($0) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Text(L("확인이 필요해요", "Needs you"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                Spacer()
                if let onHide {
                    Button(action: onHide) {
                        Image(systemName: "sidebar.right")
                            .font(.system(size: 20, weight: .medium))
                            .frame(width: 36, height: 36)
                            .arcaGlass(radius: 18)
                    }
                    .buttonStyle(.plain)
                    .help(L("확인 패널 숨기기", "Hide inspector"))
                    .accessibilityLabel(L("확인 패널 숨기기", "Hide inspector"))
                }
            }
            .padding(.leading, 4)
            .frame(height: 43)

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(proposals) { proposal in
                        CompanionReplyCard(proposal: proposal)
                    }
                    if humanTasks.isEmpty && proposals.isEmpty {
                        emptyLine(L("지금 확인할 일이 없어요", "Nothing needs you right now"))
                    }
                    ForEach(humanTasks) { task in
                        CompanionInspectorTaskCard(task: task, level: level)
                    }
                    if !runningTasks.isEmpty {
                        sectionLabel(L("진행 중", "Running"), count: runningTasks.count)
                        ForEach(runningTasks) { task in
                            CompanionInspectorTaskCard(task: task, level: level)
                        }
                    }
                    processedSection
                    suggestionsSection
                    quickAdd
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
    }

    private func sectionLabel(_ title: String, count: Int, expanded: Bool? = nil) -> some View {
        HStack(spacing: 8) {
            Text(title)
            Spacer()
            Text(count.formatted()).monospacedDigit()
            if let expanded {
                Image(systemName: expanded ? "chevron.down" : "chevron.right")
                    .font(.system(size: 10, weight: .semibold))
            }
        }
        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
        .foregroundStyle(ArcaTheme.mute)
        .padding(.horizontal, 8)
        .padding(.top, 4)
    }

    @ViewBuilder private var suggestionsSection: some View {
        if !suggestions.isEmpty {
            Button {
                withAnimation(.spring(duration: 0.25)) { showSuggestions.toggle() }
            } label: {
                sectionLabel(L("ARCA의 제안", "ARCA suggestions"), count: suggestions.count,
                             expanded: showSuggestions)
            }
            .buttonStyle(.plain)
            if showSuggestions {
                ForEach(suggestions) { task in
                    CompanionInspectorTaskCard(task: task, level: level)
                }
            }
        }
    }

    private var quickAdd: some View {
        HStack(spacing: 8) {
            TextField(L("맡길 일을 적어주세요", "Add something to hand off"), text: $draft)
                .textFieldStyle(.plain)
                .arcaTypography(size: 13, lineHeight: 16)
                .onSubmit(add)
            Button(action: add) {
                Image(systemName: "plus.circle.fill")
                    .font(.system(size: 20))
                    .foregroundStyle(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                     ? ArcaTheme.mute : ArcaTheme.ember)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L("할 일 추가", "Add task"))
            .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .padding(16)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
    }

    private var processedSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            Button {
                withAnimation(.spring(duration: 0.25)) { showProcessed.toggle() }
            } label: {
                sectionLabel(L("대신 처리했어요", "Handled for you"), count: processed.count,
                             expanded: showProcessed)
            }
            .buttonStyle(.plain)
            if showProcessed {
                if processed.isEmpty {
                    emptyLine(L("대신 처리한 일이 생기면 여기에 보여요.", "Tasks I handle for you show up here."))
                } else {
                    VStack(spacing: 0) {
                        ForEach(processed) { task in
                            DisclosureGroup {
                                Text(task.resultMarkdown ?? L("결과가 비어 있어요.", "The result came back empty."))
                                    .arcaTypography(size: 13, lineHeight: 18)
                                    .foregroundStyle(ArcaTheme.dim)
                                    .textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .padding(.bottom, 12)
                            } label: {
                                HStack(spacing: 10) {
                                    Image(systemName: task.state == .failed
                                          ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                                        .foregroundStyle(task.state == .failed ? ArcaTheme.ember : ArcaTheme.ink)
                                        .font(.system(size: 18))
                                    Text(task.title)
                                        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                                        .lineLimit(1)
                                    Spacer(minLength: 0)
                                    Text(task.updatedAt, style: .relative)
                                        .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                                        .foregroundStyle(ArcaTheme.mute)
                                }
                                .frame(minHeight: 40)
                            }
                            if task.id != processed.last?.id {
                                Rectangle().fill(ArcaTheme.line).frame(height: 1)
                            }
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

private struct CompanionInspectorTaskCard: View {
    let task: TodoTask
    let level: AutonomyLevel
    @State private var expanded = false

    private var steps: [PlanStep] { ActionPlan.ordered(ActionPlan.decode(task.planJSON)) }

    var body: some View {
        VStack(alignment: .leading, spacing: task.state == .running ? 10 : 20) {
            HStack(spacing: 8) {
                if task.state == .running {
                    ArcaPet(size: 24, mood: .working).frame(width: 24, height: 24)
                } else {
                    Image(systemName: "checklist").font(.system(size: 18))
                }
                Text(task.title)
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .lineLimit(1)
                Spacer(minLength: 0)
                if task.state == .running && !steps.isEmpty {
                    Text("\(steps.filter { $0.status == .done }.count)/\(steps.count)")
                        .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                }
            }
            .foregroundStyle(task.state == .running ? ArcaTheme.ink : ArcaTheme.mute)

            if task.state == .running && !steps.isEmpty {
                HStack(spacing: 4) {
                    ForEach(steps) { step in
                        Capsule()
                            .fill(step.status == .done ? ArcaTheme.ink
                                  : step.status == .running ? ArcaTheme.ember : ArcaTheme.surface3)
                            .frame(height: 5)
                    }
                }
                .accessibilityLabel(L("완료한 단계 \(steps.filter { $0.status == .done }.count)개, 전체 \(steps.count)개",
                                      "\(steps.filter { $0.status == .done }.count) of \(steps.count) steps completed"))
            }

            if task.state == .running, let currentStep = steps.first(where: { $0.status == .running }) {
                Text(currentStep.label(korean: ArcaLanguage.isKorean))
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.dim)
                    .lineLimit(1)
            }

            Button {
                withAnimation(.spring(duration: 0.25)) { expanded.toggle() }
            } label: {
                HStack(spacing: 5) {
                    if let due = task.dueAt {
                        Text(TodoTriage.dueLabel(for: due).text + " ·")
                            .foregroundStyle(ArcaTheme.mute)
                    }
                    Text(expanded ? L("접기", "Hide details") : L("할 일 확인", "Review task"))
                }
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                .frame(maxWidth: .infinity, minHeight: 50)
                .background(ArcaTheme.control, in: Capsule())
                .overlay(Capsule().strokeBorder(ArcaTheme.line, lineWidth: 1))
            }
            .buttonStyle(.plain)
            if expanded {
                TodoTaskRow(task: task, level: level, adaptiveStyle: true)
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, task.state == .running ? 16 : 20)
        .padding(.bottom, 16)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
    }
}

private struct CompanionReplyCard: View {
    let proposal: ReplyProposal
    @State private var expanded = false

    private var caption: String {
        if let subject = proposal.subject, !subject.isEmpty { return subject }
        if !proposal.author.isEmpty { return proposal.author }
        if !proposal.channel.isEmpty { return proposal.channel }
        return L("답장 확인", "Reply to review")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            Label(caption, systemImage: proposal.sourceRaw == "gmail" ? "envelope" : "bubble.left")
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                .foregroundStyle(ArcaTheme.mute)
                .lineLimit(1)
            if proposal.stateRaw == "sent" {
                ReplyApprovalRow(proposal: proposal)
            } else {
                Button {
                    withAnimation(.spring(duration: 0.25)) { expanded.toggle() }
                } label: {
                    HStack(spacing: 4) {
                        Text(L("초안 ·", "Draft ·")).foregroundStyle(ArcaTheme.mute)
                        Text(expanded ? L("접기", "Hide draft") : L("답장 확인", "Review reply"))
                    }
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .frame(maxWidth: .infinity, minHeight: 50)
                    .background(ArcaTheme.control, in: Capsule())
                    .overlay(Capsule().strokeBorder(ArcaTheme.line, lineWidth: 1))
                }
                .buttonStyle(.plain)
                if expanded { ReplyApprovalRow(proposal: proposal) }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 20)
        .padding(.bottom, 16)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
    }
}
#endif
