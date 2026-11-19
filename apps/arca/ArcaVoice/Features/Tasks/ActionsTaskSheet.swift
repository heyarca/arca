import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import UIKit
#elseif os(macOS)
import AppKit
#endif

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
                    #if os(macOS)
                    PlanStepList(steps: ActionPlan.decode(task.planJSON), adaptiveStyle: true) {
                        await ActionPlanRunner.run(task, context: context)
                    }
                    .padding(.horizontal, 8)
                    #else
                    PlanStepList(steps: ActionPlan.decode(task.planJSON)) {
                        await ActionPlanRunner.run(task, context: context)
                    }
                    .padding(.horizontal, 8)
                    #endif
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
            #if os(macOS)
            TaskResultSheet(task: task).frame(width: 540, height: 640)
            #else
            TaskResultSheet(task: task)
            #endif
        }
    }

    private var header: some View {
        ArcaFloatingHeader {
            #if os(macOS)
            ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close"), desktop: true) { dismiss() }
                .keyboardShortcut(.cancelAction)
            #else
            ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close")) { dismiss() }
            #endif
        } center: {
            #if os(macOS)
            ArcaHeaderTitlePill(title: L("할 일", "Task"), desktop: true)
            #else
            ArcaHeaderTitlePill(title: L("할 일", "Task"))
            #endif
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
                #if os(macOS)
                Text(showingResult ? L("결과 접기", "Hide result")
                                    : L("클릭해서 전체 보기", "Click to read it all"))
                    .foregroundStyle(ArcaTheme.link)
                #else
                Text(showingResult ? L("결과 접기", "Hide result")
                                    : L("눌러서 전체 보기", "Tap to read it all"))
                    .foregroundStyle(ArcaTheme.link)
                #endif
            }
            .buttonStyle(.plain)
            #if os(macOS)
            .arcaInteractiveCursor()
            #endif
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
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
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
        try? context.save()
        RelaySync.shared.scheduleSync()
        dismiss()
    }

    /// Tombstone, not a hard delete — a hard delete resurrects on the next
    /// relay pull because the other side still has the task.
    private func delete() {
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .rigid).impactOccurred()
        #endif
        #if os(iOS)
        ActionsTaskInfo.cancelLocalWork(task)
        #endif
        task.state = .trashed
        task.touch()
        try? context.save()
        RelaySync.shared.scheduleSync()
    }
}

#if DEBUG && os(macOS)
extension ActionsTaskSheet {
    static func preview(task: TodoTask, expanded: Bool) -> some View {
        var view = ActionsTaskSheet(task: task, onReview: { _ in })
        view._showingResult = State(initialValue: expanded)
        return view.infoCard
    }
}
#endif

/// The full result of something ARCA did — read it, copy it, send it on.
struct TaskResultSheet: View {
    let task: TodoTask
    @Environment(\.dismiss) private var dismiss
    @State private var copied = false

    private var result: String { task.resultMarkdown ?? "" }

    var body: some View {
        ScrollView {
            #if os(macOS)
            Group {
                if ActionsTaskInfo.resultIsMarkdown(task) {
                    MarkdownText(result, font: ArcaFont.font(15), tint: ArcaTheme.link)
                } else {
                    Text(result).font(ArcaFont.font(15))
                }
            }
                .foregroundStyle(ArcaTheme.ink)
                .analyticsPrivate()
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(20)
            #else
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
            #endif
        }
        .safeAreaInset(edge: .top, spacing: 0) { header }
        .background(ArcaBackground())
        #if os(iOS)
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
        #endif
    }

    private var header: some View {
        ArcaFloatingHeader {
            #if os(macOS)
            ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close"), desktop: true) { dismiss() }
                .keyboardShortcut(.cancelAction)
            #else
            ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close")) { dismiss() }
            #endif
        } center: {
            #if os(macOS)
            ArcaHeaderTitlePill(title: task.title, desktop: true)
            #else
            ArcaHeaderTitlePill(title: task.title)
            #endif
        } trailing: {
            EmptyView()
        }
        .padding(.horizontal, 16)
        .padding(.top, 6).padding(.bottom, 10)
    }

    private func copy() {
        #if os(iOS)
        UIPasteboard.general.string = result
        #else
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(result, forType: .string)
        #endif
    }
}

/// The header plus button's one job: type a to-do, ARCA classifies it.
struct ActionsQuickAddSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var context
    @FocusState private var focused: Bool
    @State private var draftTitle = ""

    private var desktopGlass: Bool {
        #if os(macOS)
        true
        #else
        false
        #endif
    }

    var body: some View {
        VStack(spacing: 14) {
            ArcaFloatingHeader {
                #if os(macOS)
                ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close"), desktop: true) { dismiss() }
                .keyboardShortcut(.cancelAction)
                #else
                ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close")) { dismiss() }
                #endif
            } center: {
                #if os(macOS)
                ArcaHeaderTitlePill(title: L("할 일 추가", "Add a task"), desktop: true)
                #else
                ArcaHeaderTitlePill(title: L("할 일 추가", "Add a task"))
                #endif
            } trailing: {
                EmptyView()
            }
            .padding(.horizontal, 16)
            .padding(.top, 6)
            ArcaComposerShell(desktop: desktopGlass) {
                #if os(macOS)
                TextField("", text: $draftTitle)
                    .focused($focused)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
                    .foregroundStyle(ArcaTheme.ink)
                    .arcaPlaceholder(L("할 일 적기", "Add a to-do"), isEmpty: draftTitle.isEmpty)
                    .onSubmit(add)
                #else
                TextField(L("할 일 적기", "Add a to-do"), text: $draftTitle)
                    .focused($focused)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
                    .foregroundStyle(ArcaTheme.ink)
                    .onSubmit(add)
                #endif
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
        #if os(iOS)
        .presentationDetents([.height(220)])
        #endif
        .onAppear { focused = true }
    }

    private var draftTitleIsEmpty: Bool {
        draftTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func add() {
        let title = draftTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        #endif
        let task = TodoTask(title: title)
        context.insert(task)
        try? context.save()
        IntentTagger.tag(title, surface: "todo")
        Analytics.content("todo_added", ["title": title])
        Task { await TaskEngine.shared.classify(task) }
        dismiss()
    }
}
