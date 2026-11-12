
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
        ScrollView {
            ActionsSections(board: board, onEvent: onEvent)
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .top, spacing: 0) { header }
    }

    var header: some View {
        ActionsTabHeader(onAdd: { onEvent(.addTask) })
    }

    // MARK: Sections

    @ViewBuilder
    private var needsYouSection: some View {
        if !board.needsYou.isEmpty {
            VStack(spacing: 8) {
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
            VStack(spacing: 8) {
                ActionsSectionHeader(title: L("ARCA가 하는 중", "ARCA is on it"),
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
            VStack(spacing: 8) {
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
            VStack(spacing: 8) {
                ActionsSectionHeader(title: L("끝낸 일", "Done"),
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

    private var emptyState: some View {
        VStack(spacing: 0) {
            ArcaEmptyState(
                title: L("회의를 녹음하면 할 일이 여기에 모여요",
                         "Record a meeting and your to-dos show up here"),
                message: L("확인할 답장과 초안도 이곳에 쌓여요.",
                           "Replies and drafts waiting for you land here too."))
                .padding(.top, 48)
        }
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
        .padding(.top, 6).padding(.bottom, 10)
    }
}

/// The sections under the header, in order — separated from the scroll so the
/// render harness draws the same tree without a ScrollView.
struct ActionsSections: View {
    let board: ActionsBoard
    let onEvent: (ActionsEvent) -> Void

    var body: some View {
        VStack(spacing: 16) {
            if board.isEmpty {
                emptyState
            } else {
                needsYouSection
                workingSection
                projectsSection
                doneSection
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .padding(.bottom, 16)
    }

    @ViewBuilder
    private var needsYouSection: some View {
        if !board.needsYou.isEmpty {
            VStack(spacing: 8) {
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
            VStack(spacing: 8) {
                ActionsSectionHeader(title: L("ARCA가 하는 중", "ARCA is on it"),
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
            VStack(spacing: 8) {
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
            VStack(spacing: 8) {
                ActionsSectionHeader(title: L("끝낸 일", "Done"),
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

    private var emptyState: some View {
        VStack(spacing: 0) {
            ArcaEmptyState(
                title: L("회의를 녹음하면 할 일이 여기에 모여요",
                         "Record a meeting and your to-dos show up here"),
                message: L("확인할 답장과 초안도 이곳에 쌓여요.",
                           "Replies and drafts waiting for you land here too."))
                .padding(.top, 48)
        }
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
                Text(proposal.question ?? proposal.subject ?? proposal.original)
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
