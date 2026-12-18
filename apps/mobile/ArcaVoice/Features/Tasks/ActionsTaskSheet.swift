import SwiftUI
import SwiftData
import ArcaVoiceKit
import UIKit

/// Every action a to-do supports, on one sheet: complete, delete, reopen,
/// toss (with the ask), the plan's steps, and the result ARCA produced.
struct ActionsTaskSheet: View {
    @Bindable var task: TodoTask
    let onReview: (TodoTask) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var context
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "korean"
    @State private var showingResult = false
    @State private var resultSheet = false

    private var isAsking: Bool { task.state == .open && !task.actionKind.isManual }

    var body: some View {
        ScrollView {
            VStack(spacing: 12) {
                infoCard
                if task.planJSON != nil {
                    PlanStepList(steps: ActionPlan.decode(task.planJSON)) {
                        await ActionPlanRunner.run(task, context: context)
                    }
                    .padding(.horizontal, 8)
                }
                buttons
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 16)
        }
        .safeAreaInset(edge: .top, spacing: 0) { header }
        .background(ArcaBackground())
        .analyticsPrivate()
        .sheet(isPresented: $resultSheet) {
            TaskResultSheet(task: task)
        }
    }

    private var header: some View {
        ArcaFloatingHeader {
            ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close")) { dismiss() }
        } center: {
            ArcaHeaderTitlePill(title: L("할 일", "Task"))
        } trailing: {
            EmptyView()
        }
        .padding(.horizontal, 16)
        .padding(.top, 6).padding(.bottom, 10)
    }

    private var infoCard: some View {
        ArcaInfoCard {
            VStack(alignment: .leading, spacing: 5) {
                Text(task.title)
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .foregroundStyle(ArcaTheme.ink)
                    .fixedSize(horizontal: false, vertical: true)
                Text(detailLine)
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.dim)
            }
            if let plan = ActionsTaskInfo.planLine(task) {
                Text(plan)
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.mute)
                    .fixedSize(horizontal: false, vertical: true)
            }
            statusLine
            if let result = task.resultMarkdown, !result.isEmpty,
               task.state != .failed || ActionsTaskInfo.hasDraftInLatestRun(task)
                   || ActionsTaskInfo.hasUnconfirmedDelivery(task) {
                resultBlock(result)
            }
            if isAsking { ActionsAskRow(task: task) }
        }
    }

    private var detailLine: String {
        var parts: [String] = []
        if task.sourceRaw.hasPrefix("meeting:") { parts.append(L("회의에서", "From a meeting")) }
        else if task.sourceRaw == "user" { parts.append(L("직접 적음", "You wrote it")) }
        parts.append(ActionsTaskInfo.urgencyAndDue(task))
        return parts.joined(separator: " · ")
    }

    @ViewBuilder
    private var statusLine: some View {
        switch task.state {
        case .running:
            HStack(spacing: 8) {
                DotLoader(size: 14)
                Text(L("Arca가 처리하는 중이에요", "Arca is working on it"))
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
            }
        case .tossed:
            Text(L("맥으로 보냈어요. 맥의 Arca가 처리해요.", "Sent to your Mac. Arca will run it there."))
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.mute)
        case .needsUser where task.isMacMiniHandoff, .failed where task.isMacMiniHandoff:
            Text(L("Mac mini에서 실행 내역을 확인한 뒤 직접 처리해 주세요.",
                   "Check the run on the Mac mini, then finish the task yourself."))
                .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                .foregroundStyle(ArcaTheme.o1)
        case .needsUser:
            Text(L("초안을 써뒀어요. 확인해 주세요.", "Your draft is ready. Please review."))
                .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                .foregroundStyle(ArcaTheme.o1)
        case .failed:
            if let failure = ActionsTaskInfo.failureReason(task) {
                Text(failure)
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.o1)
                    .lineLimit(3)
            }
        case .done:
            if task.resultMarkdown?.isEmpty != false {
                Text(L("직접 끝낸 일이에요.", "You completed this yourself."))
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
            }
        case .open, .trashed:
            EmptyView()
        }
    }

    @ViewBuilder
    private func resultBlock(_ result: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Group {
                if !ActionsTaskInfo.resultIsMarkdown(task) {
                    Text(result)
                        .lineLimit(showingResult ? nil : 4)
                } else if showingResult {
                    MarkdownText(result, font: ArcaFont.font(13), tint: ArcaTheme.link)
                } else {
                    MarkdownInlineText(result, allowsLinks: false)
                        .lineLimit(4)
                }
            }
            .arcaTypography(size: 13, lineHeight: 18)
            .foregroundStyle(ArcaTheme.mute)
            .fixedSize(horizontal: false, vertical: true)
            Button {
                withAnimation(.spring(duration: 0.22)) { showingResult.toggle() }
            } label: {
                Text(showingResult ? L("결과 접기", "Hide result")
                                    : L("눌러서 전체 보기", "Tap to read it all"))
                    .foregroundStyle(ArcaTheme.link)
            }
            .buttonStyle(.plain)
        }
    }

    private var buttons: some View {
        VStack(spacing: 8) {
            if task.resultMarkdown?.isEmpty == false {
                capsule(L("결과 보기", "View result"), prominent: false) { resultSheet = true }
            }
            if task.state == .open && task.actionKind.isManual {
                capsule(L("맡기기", "Hand off"), prominent: false) { TaskEngine.shared.start(task) }
            }
            if task.state == .failed, !task.isMacMiniHandoff, !ActionsTaskInfo.hasUnconfirmedDelivery(task) {
                capsule(L("다시 시도", "Try again"), prominent: false) {
                    if ActionsTaskInfo.hasDraftInLatestRun(task) { onReview(task) }
                    else { TaskEngine.shared.start(task) }
                }
            }
            switch task.state {
            case .done, .trashed:
                capsule(L("다시 열기", "Reopen"), prominent: true) {
                    task.state = .open
                    task.touch()
                    try? context.save()
                    RelaySync.shared.scheduleSync()
                    dismiss()
                }
            default:
                capsule(L("완료", "Complete"), prominent: true) { complete() }
            }
            capsule(L("삭제", "Delete"), prominent: false, role: .destructive) {
                delete()
                dismiss()
            }
        }
        .padding(.horizontal, 8)
    }

    private func capsule(_ title: String, prominent: Bool, role: ButtonRole? = nil,
                         action: @escaping () -> Void) -> some View {
        Button(role: role, action: action) {
            Text(title)
                .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                .foregroundStyle(prominent ? ArcaTheme.primaryGlyph
                                           : role == .destructive ? ArcaTheme.o1 : ArcaTheme.mute)
                .frame(maxWidth: .infinity, minHeight: 50)
                .background(prominent ? AnyShapeStyle(ArcaTheme.primaryButton)
                                      : AnyShapeStyle(ArcaTheme.surface), in: Capsule())
        }
        .buttonStyle(.plain)
    }

    private func complete() {
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        ActionsTaskInfo.cancelLocalWork(task)
        task.state = .done
        task.touch()
        try? context.save()
        RelaySync.shared.scheduleSync()
        dismiss()
    }

    /// Tombstone, not a hard delete — a hard delete resurrects on the next
    /// relay pull because the other side still has the task.
    private func delete() {
        UIImpactFeedbackGenerator(style: .rigid).impactOccurred()
        ActionsTaskInfo.cancelLocalWork(task)
        task.state = .trashed
        task.touch()
        try? context.save()
        RelaySync.shared.scheduleSync()
    }
}


/// The full result of something ARCA did — read it, copy it, send it on.
struct TaskResultSheet: View {
    let task: TodoTask
    @Environment(\.dismiss) private var dismiss
    @State private var copied = false

    private var result: String { task.resultMarkdown ?? "" }

    var body: some View {
        ScrollView {
            Group {
                if ActionsTaskInfo.resultIsMarkdown(task) {
                    MarkdownText(result)
                } else {
                    Text(result).font(ArcaFont.font(16))
                }
            }
                .analyticsPrivate()
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(20)
        }
        .safeAreaInset(edge: .top, spacing: 0) { header }
        .background(ArcaBackground())
        .safeAreaInset(edge: .bottom) {
            HStack {
                Button {
                    copy()
                    copied = true
                } label: {
                    Label(copied ? L("복사했어요", "Copied") : L("복사하기", "Copy"),
                          systemImage: copied ? "checkmark" : "doc.on.doc")
                }
                Spacer()
                ShareLink(item: result) {
                    Label(L("공유하기", "Share"), systemImage: "square.and.arrow.up")
                }
            }
            .padding(20)
            .background(ArcaTheme.bg)
        }
        .presentationDetents([.medium, .large])
        .arcaLegacyDark()
    }

    private var header: some View {
        ArcaFloatingHeader {
            ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close")) { dismiss() }
        } center: {
            ArcaHeaderTitlePill(title: task.title)
        } trailing: {
            EmptyView()
        }
        .padding(.horizontal, 16)
        .padding(.top, 6).padding(.bottom, 10)
    }

    private func copy() {
        UIPasteboard.general.string = result
    }
}

/// The header plus button's one job: type a to-do, ARCA classifies it.
struct ActionsQuickAddSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var context
    @FocusState private var focused: Bool
    @State private var draftTitle = ""

    private var desktopGlass: Bool {
        false
    }

    var body: some View {
        VStack(spacing: 14) {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close")) { dismiss() }
            } center: {
                ArcaHeaderTitlePill(title: L("할 일 추가", "Add a task"))
            } trailing: {
                EmptyView()
            }
            .padding(.horizontal, 16)
            .padding(.top, 6)
            ArcaComposerShell(desktop: desktopGlass) {
                TextField(L("할 일 적기", "Add a to-do"), text: $draftTitle)
                    .focused($focused)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
                    .foregroundStyle(ArcaTheme.ink)
                    .onSubmit(add)
                ArcaPrimaryRoundButton(symbol: "plus", label: L("추가", "Add"), action: add)
                    .opacity(draftTitleIsEmpty ? 0.4 : 1)
                    .disabled(draftTitleIsEmpty)
            }
            Text(L("적으면 Arca가 판단해요. 맡길 수 있는 일엔 바로 물어봐요.",
                   "Arca judges it. Anything it can take, it offers to take."))
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.mute)
                .padding(.horizontal, 16)
            Spacer()
        }
        .background(ArcaBackground())
        .presentationDetents([.height(220)])
        .onAppear { focused = true }
    }

    private var draftTitleIsEmpty: Bool {
        draftTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func add() {
        let title = draftTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        let task = TodoTask(title: title)
        context.insert(task)
        try? context.save()
        Task { await TaskEngine.shared.classify(task) }
        dismiss()
    }
}
