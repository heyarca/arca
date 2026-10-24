#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct CompanionTodoRail: View {
    @Environment(\.modelContext) private var context
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw != "done" && $0.stateRaw != "failed" && $0.stateRaw != "trashed" },
           sort: \TodoTask.createdAt, order: .reverse) private var openTasks: [TodoTask]
    @Query(sort: \TodoTask.updatedAt, order: .reverse) private var allTasks: [TodoTask]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "proposed" || $0.stateRaw == "sent" },
           sort: \ReplyProposal.createdAt, order: .reverse) private var allProposals: [ReplyProposal]
    /// Open cards plus planned ones sent in the last 12 hours (folded summary).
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
    /// What the human actually has to look at — their own tasks and anything
    /// waiting on their decision. Urgency → due date → newest.
    private var humanTasks: [TodoTask] {
        openTasks.filter(TodoTriage.needsHuman).sorted(by: TodoTriage.humanOrder)
    }
    /// ARCA's harvested suggestions — tucked behind a fold so they never bury
    /// the real work.
    private var suggestions: [TodoTask] {
        openTasks.filter { !TodoTriage.needsHuman($0) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Label(L("할 일", "To-dos"), systemImage: "checklist")
                    .font(.system(.title3, design: .rounded, weight: .bold))
                Spacer()
            }

            quickAdd

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    if humanTasks.isEmpty {
                        emptyLine(L("지금 확인할 일이 없어요", "Nothing needs you right now"))
                    } else {
                        ForEach(humanTasks) { task in
                            TodoTaskRow(task: task, level: level)
                        }
                    }

                    suggestionsSection
                    processedSection
                    proposalsSection
                }
                .padding(.bottom, 18)
            }
        }
        .padding(16)
        .foregroundStyle(.white)
        .background(Color.white.opacity(0.035))
    }

    @ViewBuilder private var suggestionsSection: some View {
        if !suggestions.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Button {
                    withAnimation(.spring(duration: 0.25)) { showSuggestions.toggle() }
                } label: {
                    HStack {
                        Label(L("제안 \(suggestions.count)개",
                                suggestions.count == 1
                                    ? "1 ARCA suggestion"
                                    : "\(suggestions.count) ARCA suggestions"),
                              systemImage: "sparkles")
                        Spacer()
                        Image(systemName: showSuggestions ? "chevron.down" : "chevron.right")
                    }
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.white.opacity(0.55))
                }
                .buttonStyle(.arcaPress)

                if showSuggestions {
                    ForEach(suggestions) { task in
                        TodoTaskRow(task: task, level: level)
                    }
                }
            }
        }
    }

    private var quickAdd: some View {
        HStack(spacing: 8) {
            TextField(L("맡길 일을 적어주세요", "Add something to hand off"), text: $draft)
                .textFieldStyle(.plain)
                .font(.system(.callout, design: .rounded))
                .padding(.horizontal, 12)
                .padding(.vertical, 9)
                .background(.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 12))
                .onSubmit(add)
            Button(action: add) {
                Image(systemName: "plus.circle.fill")
                    .font(.title3)
                    .foregroundStyle(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .white.opacity(0.25) : ArcaSkins.current.hi)
            }
            .buttonStyle(.arcaPress)
            .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
    }

    private var processedSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button {
                withAnimation(.spring(duration: 0.25)) { showProcessed.toggle() }
            } label: {
                HStack {
                    Label(L("대신 처리했어요", "Handled for you"), systemImage: "checkmark.seal.fill")
                    Spacer()
                    Image(systemName: showProcessed ? "chevron.down" : "chevron.right")
                }
                .font(.caption.weight(.bold))
                .foregroundStyle(.green)
            }
            .buttonStyle(.arcaPress)

            if showProcessed {
                if processed.isEmpty {
                    emptyLine(L("대신 처리한 일이 생기면 여기에 보여요.", "Tasks I handle for you show up here."))
                } else {
                    ForEach(processed) { task in
                        DisclosureGroup {
                            Text(task.resultMarkdown ?? L("결과가 비어 있어요.",
                                                          "The result came back empty."))
                                .font(.caption)
                                .foregroundStyle(.white.opacity(0.68))
                                .textSelection(.enabled)
                                .padding(.top, 4)
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: task.state == .failed ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                                    .foregroundStyle(task.state == .failed ? .orange : .green)
                                Text(task.title)
                                    .font(.caption)
                                    .lineLimit(1)
                                Spacer()
                                Text(task.updatedAt, style: .relative)
                                    .font(.caption)
                                    .foregroundStyle(.white.opacity(0.42))
                            }
                        }
                        .padding(9)
                        .background(.white.opacity(0.045), in: RoundedRectangle(cornerRadius: 10))
                    }
                }
            }
        }
    }

    private var proposalsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label(L("답장 확인", "Replies to review"), systemImage: "bubble.left.and.text.bubble.right")
                .font(.caption.weight(.bold))
                .foregroundStyle(ArcaSkins.current.hi)
            if proposals.isEmpty {
                emptyLine(L("확인할 답장이 생기면 여기에 보여요.", "Replies that need your OK show up here."))
            } else {
                ForEach(proposals) { proposal in
                    ReplyApprovalRow(proposal: proposal)
                }
            }
        }
    }

    private func emptyLine(_ text: String) -> some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(.white.opacity(0.42))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(10)
            .background(.white.opacity(0.035), in: RoundedRectangle(cornerRadius: 10))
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
#endif
