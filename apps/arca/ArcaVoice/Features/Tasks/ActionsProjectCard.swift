import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// Timeline stroke/cell colors that the frozen palette doesn't carry.
enum ActionsTimelineColors {
    /// Empty progress cells and rail connectors (#DADCE2 in the light pass).
    #if os(macOS)
    static let empty = ArcaTheme.progressTrack
    #else
    static let empty = Color.adaptive(light: 0xDADCE2, dark: 0x3A3B40)
    #endif
    /// The hollow "next" circle on the rail (#B4B8C1).
    #if os(macOS)
    static let rail = Color(hex: 0xB4B8C1)
    #else
    static let rail = Color.adaptive(light: 0xB4B8C1, dark: 0x5E5E60)
    #endif
}

/// A meeting and its follow-up timeline: title, progress, the five steps
/// (source recording, decisions, draft, send, external feedback), and the
/// meeting's open to-dos underneath.
struct ActionsProjectCard: View {
    let project: ActionsBoard.Project
    let onEvent: (ActionsEvent) -> Void

    private let timeline: ProjectTimeline

    init(project: ActionsBoard.Project, onEvent: @escaping (ActionsEvent) -> Void) {
        self.project = project
        self.onEvent = onEvent
        self.timeline = ProjectTimeline(project: project)
    }

    var body: some View {
        ArcaInfoCard {
            header
            progress
            if timeline.hasNow {
                steps
            } else if (timeline.nextStep != nil || !project.openTasks.isEmpty)
                        && !project.openTasks.contains(where: { $0.uid == project.primary?.uid }) {
                nextRow
            }
            if !project.openTasks.isEmpty {
                taskRows
            }
        }
        .contextMenu {
            if let task = project.primary {
                Section(task.title) { ActionsTaskMenu(task: task, onEvent: onEvent) }
            }
        }
    }

    // MARK: Header

    private var header: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                Image(systemName: "folder")
                    #if os(macOS)
                    .font(.system(size: 17, weight: .medium))
                    .frame(width: 20, height: 20)
                    #else
                    .font(.system(size: 20, weight: .medium))
                    #endif
                    .foregroundStyle(ArcaTheme.ink)
                Text(project.session.title)
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(1)
                Spacer(minLength: 4)
                Text(L("\(timeline.steps.count)개 중 \(timeline.doneCount)개", "\(timeline.doneCount) of \(timeline.steps.count)"))
                    .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                    .foregroundStyle(ArcaTheme.dim)
            }
            Text([subtitle, project.primary.flatMap { $0.state == .done ? nil : ActionsTaskInfo.urgencyAndDue($0) }]
                .compactMap { $0 }.joined(separator: " · "))
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.dim)
                .lineLimit(1)
        }
    }

    private var subtitle: String {
        var openIDs = Set(project.openTasks.map(\.uid))
        if let primary = project.primary, primary.state != .done { openIDs.insert(primary.uid) }
        let open = openIDs.count
        if open > 0 {
            return L("남은 일 \(open)개", open == 1 ? "1 item open" : "\(open) items open")
        }
        if !project.others.isEmpty {
            return L("상대방 확인 기다리는 중", "Waiting on someone else")
        }
        return L("마무리했어요", "All done")
    }

    // MARK: Progress

    private var progress: some View {
        HStack(spacing: 4) {
            ForEach(timeline.steps) { step in
                Capsule()
                    .fill(step.state == .done ? ArcaTheme.ink
                          : step.state == .now ? ArcaTheme.ember
                          : ActionsTimelineColors.empty)
                    .frame(maxWidth: .infinity)
                    .frame(height: 5)
            }
        }
        .padding(.bottom, 3)
        .accessibilityHidden(true)
    }

    // MARK: Timeline steps

    private var steps: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(timeline.steps.enumerated()), id: \.element.id) { index, step in
                stepRow(step, showsConnector: index < timeline.steps.count - 1)
            }
        }
    }

    @ViewBuilder
    private func stepRow(_ step: ProjectTimeline.Step, showsConnector: Bool) -> some View {
        let row = HStack(alignment: .top, spacing: 12) {
            rail(step, showsConnector: showsConnector)
            VStack(alignment: .leading, spacing: 1.5) {
                (step.id == "feedback"
                 ? Text(MarkdownInlineText.attributed(step.title, tint: ArcaTheme.link, allowsLinks: false))
                 : Text(step.title))
                    .arcaTypography(size: 15, lineHeight: 20,
                                    weight: step.state == .now ? .medium : .regular, tracking: -0.15)
                    .foregroundStyle(step.state == .next ? ArcaTheme.dim : ArcaTheme.ink)
                    .lineLimit(1)
                    #if os(macOS)
                    .frame(minHeight: 20)
                    #endif
                (step.id == "decisions"
                 ? Text(MarkdownInlineText.attributed(step.detail, tint: ArcaTheme.link, allowsLinks: false))
                 : Text(step.detail))
                    .arcaTypography(size: 13, lineHeight: 16,
                                    weight: step.accentDetail ? .medium : .regular)
                    .foregroundStyle(step.accentDetail ? ArcaTheme.o1 : ArcaTheme.dim)
                    .lineLimit(1)
                    #if os(macOS)
                    .frame(minHeight: 16)
                    #endif
            }
            .padding(.bottom, showsConnector ? 12 : 0)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .fixedSize(horizontal: false, vertical: true)
        let stateLabel = step.state == .done ? L("완료", "Done")
            : step.state == .now ? L("진행 중", "Current") : L("다음", "Next")
        let spokenTitle = step.id == "feedback"
            ? String(MarkdownInlineParser.compact(step.title).characters) : step.title
        let spokenDetail = step.id == "decisions"
            ? String(MarkdownInlineParser.compact(step.detail).characters) : step.detail
        let spokenLabel = "\(stateLabel), \(spokenTitle), \(spokenDetail)"
        if let directory = step.recordingDirectory {
            Button {
                onEvent(.recording(directory))
            } label: {
                row.contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            #if os(macOS)
            .arcaInteractiveCursor()
            #endif
            .accessibilityLabel(spokenLabel)
            .accessibilityHint(L("녹음을 열어요", "Opens the recording"))
        } else if let task = step.reviewTask {
            Button { onEvent(.reviewTask(task)) } label: { row.contentShape(Rectangle()) }
                .buttonStyle(.plain)
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
                .accessibilityLabel(spokenLabel)
                .accessibilityHint(L("초안을 검토해요", "Opens the draft review"))
        } else if let task = step.receiptTask {
            Button { onEvent(.receiptTask(task)) } label: { row.contentShape(Rectangle()) }
                .buttonStyle(.plain)
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
                .accessibilityLabel(spokenLabel)
                .accessibilityHint(L("결과를 확인해요", "Opens the result"))
        } else {
            row.accessibilityElement(children: .ignore)
                .accessibilityLabel(spokenLabel)
        }
    }

    @ViewBuilder
    private func rail(_ step: ProjectTimeline.Step, showsConnector: Bool) -> some View {
        VStack(spacing: 3) {
            switch step.state {
            case .done:
                Circle().fill(ArcaTheme.ink).frame(width: 18, height: 18)
                    .overlay {
                        Image(systemName: "checkmark")
                            .font(.system(size: 9, weight: .bold))
                            .foregroundStyle(ArcaTheme.primaryGlyph)
                    }
            case .now:
                Circle().fill(ArcaTheme.userBubble.opacity(0.65))
                    .frame(width: 18, height: 18)
                    .overlay { Circle().fill(ArcaTheme.ember).frame(width: 6, height: 6) }
            case .next:
                Circle().strokeBorder(ActionsTimelineColors.rail, lineWidth: 1.5)
                    .frame(width: 18, height: 18)
            }
            if showsConnector {
                RoundedRectangle(cornerRadius: 1)
                    .fill(ActionsTimelineColors.empty)
                    .frame(width: 1.5)
                    .frame(maxHeight: .infinity)
            }
        }
        .frame(width: 18)
        .accessibilityHidden(true)
    }

    // MARK: "Next" one-liner (no step is in flight)

    private var nextRow: some View {
        let step = timeline.nextStep
        let text = step.flatMap { $0.id == "draft" && !$0.detail.isEmpty ? $0.detail : nil }
            ?? step?.title
            ?? project.openTasks.first?.title
            ?? ""
        let generated = step?.id == "feedback"
        return HStack(spacing: 8) {
            Text(L("다음", "Next"))
                .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                .foregroundStyle(ArcaTheme.dim)
            (generated ? Text(MarkdownInlineText.attributed(text, tint: ArcaTheme.link, allowsLinks: false))
                       : Text(text))
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.ink)
                .lineLimit(1)
        }
        .padding(.bottom, 1)
    }

    // MARK: Open to-dos from this meeting

    private var taskRows: some View {
        VStack(spacing: 0) {
            Rectangle().fill(ArcaTheme.line).frame(height: 1)
                .padding(.bottom, 10)
            ForEach(project.openTasks) { task in
                ActionsProjectTaskRow(task: task, onEvent: onEvent)
            }
        }
    }
}

/// One open meeting to-do under the timeline: complete circle, title, due
/// chip, and the toss question when ARCA judged it can take the task.
struct ActionsProjectTaskRow: View {
    @Bindable var task: TodoTask
    let onEvent: (ActionsEvent) -> Void

    private var isAsking: Bool { task.state == .open && !task.actionKind.isManual }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .top, spacing: 10) {
                Button(action: complete) {
                    Circle()
                        .strokeBorder(ArcaTheme.mute, lineWidth: 1.5)
                        .frame(width: 22, height: 22)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
                .accessibilityLabel(L("완료", "Complete"))
                VStack(alignment: .leading, spacing: 3) {
                    Text(task.title)
                        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                        .foregroundStyle(ArcaTheme.ink)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 6) {
                        Text(ActionsTaskInfo.urgencyAndDue(task))
                            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                            .foregroundStyle(task.urgency == .now || task.urgency == .today
                                             ? ArcaTheme.o1 : ArcaTheme.mute)
                        if let plan = ActionsTaskInfo.planLine(task) {
                            Text(plan)
                                .arcaTypography(size: 12, lineHeight: 16)
                                .foregroundStyle(ArcaTheme.mute)
                                .lineLimit(1)
                        }
                    }
                }
                Spacer(minLength: 0)
            }
            if isAsking { ActionsAskRow(task: task) }
        }
        .padding(.vertical, 6)
        .contentShape(Rectangle())
        .onTapGesture { onEvent(.openTask(task)) }
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
        .contextMenu { ActionsTaskMenu(task: task, onEvent: onEvent) }
        .onAppear { if isAsking { ActionsAskRow.markAsked(task) } }
        .onChange(of: isAsking) { _, asking in if asking { ActionsAskRow.markAsked(task) } }
    }

    private func complete() {
        #if os(iOS)
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        #endif
        #if os(iOS)
        ActionsTaskInfo.cancelLocalWork(task)
        #endif
        task.state = .done
        task.touch()
        try? task.modelContext?.save()
        RelaySync.shared.scheduleSync()
    }
}
