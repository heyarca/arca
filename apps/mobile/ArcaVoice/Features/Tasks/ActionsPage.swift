import SwiftUI
import SwiftData
import ArcaVoiceKit

/// The Actions tab's page: a floating title header and the sections —
/// needs you, ARCA at work, projects, done. Multiplatform so the macOS
/// render harness draws the same tree the phone shows.
struct ActionsPageContent: View {
    let board: ActionsBoard
    let onEvent: (ActionsEvent) -> Void

    var body: some View {
        ScrollViewReader { proxy in
            page
                #if os(iOS)
                .task { await PhoneMemory.shared.refresh() }
                .task(id: PhoneMemory.shared.focus) {
                    guard let target = PhoneMemory.shared.focus else { return }
                    await Task.yield()
                    proxy.scrollTo("promises", anchor: .top)
                    if PhoneMemory.shared.focus == target { PhoneMemory.shared.focus = nil }
                }
                .safeAreaInset(edge: .bottom) { PromiseUndo() }
                #endif
        }
    }

    private var page: some View {
        ScrollView {
            #if os(iOS)
            PhoneMacApprovalsSection().padding(.top, 8)
            #endif
            ActionsSections(board: board, onEvent: onEvent)
        }
        .scrollDismissesKeyboard(.interactively)
        #if DEBUG
        .defaultScrollAnchor(ProcessInfo.processInfo.arguments.contains("-arcaActionsScrollBottom") ? .bottom : nil)
        #endif
        .safeAreaInset(edge: .top, spacing: 0) {
            header.frame(maxWidth: .infinity)
                .background(ArcaTheme.bg.ignoresSafeArea(edges: .top))
        }
        .background(ArcaBackground())
    }

    var header: some View {
        ActionsTabHeader(onAdd: { onEvent(.addTask) })
    }

}

/// The Actions tab's floating title header with its one control: add a task.
struct ActionsTabHeader: View {
    var onAdd: () -> Void

    var body: some View {
        ArcaFloatingHeader {
            EmptyView()
        } center: {
            ArcaHeaderTitlePill(title: L("액션", "Actions"))
        } trailing: {
            ArcaHeaderRoundButton(symbol: "plus", label: L("할 일 추가", "Add a task"), action: onAdd)
        }
        .padding(.horizontal, 16)
        .padding(.top, 6).padding(.bottom, 10)
    }
}

/// The sections under the header, in order — separated from the scroll so the
/// render harness draws the same tree without a ScrollView.
struct ActionsSections: View {
    let board: ActionsBoard
    let onEvent: (ActionsEvent) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            needsYouSection
            #if os(iOS)
            let rows = PhoneMemory.shared.copy.promises(openItems: board.openTitles)
            if !rows.isEmpty {
                PromiseSection(rows: rows).id("promises")
            } else if board.isEmpty { emptyState }
            #else
            if board.isEmpty { emptyState }
            #endif
            workingSection
            doneSection
            projectsSection
            completedRow
        }
        .frame(maxWidth: 408, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.top, 3)
        .padding(.bottom, 16)
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder
    private var needsYouSection: some View {
        if !board.needsYou.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                ActionsSectionHeader(title: L("확인이 필요해요", "Needs you"),
                                     count: board.needsYou.count, accent: true)
                ForEach(board.needsYou) { item in
                    ActionsNeedsYouCard(item: item, context: meetingContext(item), onEvent: onEvent)
                }
            }
        }
    }

    @ViewBuilder
    private var workingSection: some View {
        let rows = board.workingTasks
        if !rows.isEmpty || !board.sendingProposals.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                ActionsSectionHeader(title: rows.contains { $0.state == .open }
                    ? L("Arca가 맡을 수 있어요", "Arca can help") : L("Arca가 하는 중", "Arca is on it"),
                                     count: rows.count + board.sendingProposals.count)
                ArcaListCard {
                    ForEach(Array(board.sendingProposals.enumerated()), id: \.element.uid) { index, p in
                        ArcaListRow(height: 44, showsSeparator: index < board.sendingProposals.count - 1 || !rows.isEmpty) {
                            ActionsSendingRow(proposal: p)
                        }
                    }
                    ForEach(Array(rows.enumerated()), id: \.element.uid) { index, task in
                        ArcaListRow(height: 44, showsSeparator: index < rows.count - 1) {
                            ActionsWorkingRow(task: task, onEvent: onEvent)
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var projectsSection: some View {
        if !board.projects.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                ActionsSectionHeader(title: L("프로젝트", "Projects"), count: board.projects.count)
                ForEach(board.projects) { project in
                    ActionsProjectCard(project: project, onEvent: onEvent)
                }
            }
        }
    }

    @ViewBuilder
    private var doneSection: some View {
        if !board.doneProposals.isEmpty || !board.doneTasks.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                ActionsSectionHeader(title: L("오늘 끝낸 일", "Done today"),
                                     count: board.doneProposals.count + board.doneTasks.count)
                ForEach(board.doneProposals) { proposal in
                    ActionsDoneCard(subject: .proposal(proposal), onEvent: onEvent)
                }
                ForEach(board.doneTasks) { task in
                    ActionsDoneCard(subject: .task(task), context: meetingContext(.manualTask(task)),
                                    onEvent: onEvent)
                }
            }
        }
    }

    private var completedRow: some View {
        Button { onEvent(.completedHistory) } label: {
            HStack {
                Text(L("끝낸 일 모두 보기", "All completed work"))
                Spacer()
                Text("\(board.completedCount)")
                Image(systemName: "chevron.right").accessibilityHidden(true)
            }
            .arcaTypography(size: 15, lineHeight: 20)
            .foregroundStyle(ArcaTheme.ink)
            .padding(18)
            .frame(maxWidth: .infinity, minHeight: 50)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private var emptyState: some View {
        ArcaEmptyState(
            title: L("회의를 녹음하면 할 일이 여기에 모여요",
                     "Record a meeting and your to-dos show up here"),
            message: L("확인할 답장과 초안도 이곳에 쌓여요.",
                       "Replies and drafts waiting for you land here too."))
            .padding(.top, 48)
    }

    /// The meeting title behind a meeting-grown task ("Email to Kim · Seed round").
    private func meetingContext(_ item: ActionsBoard.NeedsYou) -> String? {
        let task: TodoTask
        switch item {
        case .proposal: return nil
        case .draftTask(let t), .failedTask(let t), .manualTask(let t): task = t
        }
        guard task.sourceRaw.hasPrefix("meeting:") else { return nil }
        return board.projects.first { $0.meetingSource == task.sourceRaw }?.session.title
    }
}

/// A send in flight — transient, but it must not read as done while it runs.
struct ActionsSendingRow: View {
    let proposal: ReplyProposal

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            DotLoader(size: 14).frame(width: 18)
            VStack(alignment: .leading, spacing: 2) {
                (proposal.question.map { Text(MarkdownInlineText.attributed($0, tint: ArcaTheme.link)) }
                 ?? Text(proposal.subject ?? proposal.original))
                    .lineLimit(1)
                    .foregroundStyle(ArcaTheme.ink)
                Text(L("보내는 중이에요", "Sending"))
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
            }
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
