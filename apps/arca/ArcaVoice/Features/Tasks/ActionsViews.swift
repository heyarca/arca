import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import UIKit

@MainActor
private func arcaImpact(_ style: UIImpactFeedbackGenerator.FeedbackStyle) {
    UIImpactFeedbackGenerator(style: style).impactOccurred()
}
#endif

/// Everything the Actions tab can ask its host to do. The tab owns
/// navigation and sheets; the cards stay stateless.
enum ActionsEvent {
    case reviewProposal(ReplyProposal)
    case reviewTask(TodoTask)
    case receipt(ReplyProposal)
    case receiptTask(TodoTask)
    case openTask(TodoTask)
    case result(TodoTask)
    case addTask
    case completedHistory
    case recording(String)
}

// MARK: - Section header ("Needs you · 1")

struct ActionsSectionHeader: View {
    let title: String
    let count: Int
    var accent = false

    var body: some View {
        HStack {
            Text(title).foregroundStyle(accent ? ArcaTheme.o1 : ArcaTheme.mute)
            Spacer(minLength: 8)
            Text("\(count)").foregroundStyle(accent ? ArcaTheme.o1 : ArcaTheme.mute)
        }
        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
        .padding(.horizontal, 8)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

// MARK: - Needs-you card

/// One thing that stops until the owner answers — the design's action card:
/// a muted caption row naming the work, and an inset pill with the action.
struct ActionsNeedsYouCard: View {
    let item: ActionsBoard.NeedsYou
    /// Meeting title when the task grew out of one ("Email to Kim · Seed round").
    var context: String? = nil
    let onEvent: (ActionsEvent) -> Void

    var body: some View {
        ArcaActionCard(caption: caption, symbol: symbol, trailingLabel: context,
                       captionNote: cardTask.map { ActionsTaskInfo.urgencyAndDue($0) },
                       captionNoteAccent: cardTask.map { $0.urgency == .now || $0.urgency == .today } ?? false) {
            actionButton
        }
        .contextMenu { contextActions }
        .onTapGesture {
            switch item {
            case .proposal(let proposal): onEvent(.reviewProposal(proposal))
            case .failedTask(let task): retry(task)
            case .draftTask(let task), .manualTask(let task): onEvent(.openTask(task))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(caption)
    }

    private var cardTask: TodoTask? {
        switch item {
        case .proposal: return nil
        case .draftTask(let task), .failedTask(let task), .manualTask(let task):
            return task
        }
    }

    private var caption: String {
        switch item {
        case .proposal(let p):
            let who = p.author.isEmpty ? p.channel : p.author
            return "\(p.sourceRaw == "gmail" ? L("메일", "Email") : "Slack") · \(who)"
        case .draftTask(let t), .failedTask(let t), .manualTask(let t):
            return t.title
        }
    }

    private var symbol: String {
        switch item {
        case .proposal(let p): return p.sourceRaw == "gmail" ? "envelope" : "bubble.left"
        case .draftTask: return "envelope.open"
        case .failedTask: return "exclamationmark.circle"
        case .manualTask: return "circle"
        }
    }

    @ViewBuilder
    private var actionButton: some View {
        switch item {
        case .proposal(let p):
            if p.stateRaw == "failed" {
                pill(muted: nil, emphasis: L("다시 보내기", "Send again")) { onEvent(.reviewProposal(p)) }
            } else {
                pill(muted: ChatDraftLabels.status + " · ",
                     emphasis: p.sourceRaw == "gmail" ? ChatDraftLabels.reviewEmail
                        : ChatDraftLabels.review) { onEvent(.reviewProposal(p)) }
            }
        case .draftTask(let t) where t.isMacMiniHandoff:
            pill(emphasis: L("결과 보기", "View report")) { onEvent(.openTask(t)) }
        case .draftTask(let t):
            pill(muted: ChatDraftLabels.status + " · ",
                 emphasis: ChatDraftLabels.review) { onEvent(.reviewTask(t)) }
        case .failedTask(let t) where ActionsTaskInfo.hasUnconfirmedDelivery(t) || t.isMacMiniHandoff:
            pill(emphasis: L("자세히 보기", "View details")) { onEvent(.openTask(t)) }
        case .failedTask(let t):
            pill(muted: nil, emphasis: L("다시 시도", "Try again")) { retry(t) }
        case .manualTask(let t):
            pill(emphasis: L("완료", "Done")) { complete(t) }
        }
    }

    private func pill(muted: String? = nil, emphasis: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 0) {
                if let muted {
                    Text(muted).foregroundStyle(ArcaTheme.mute).fontWeight(.regular)
                }
                Text(emphasis)
            }
            .frame(maxWidth: .infinity, minHeight: 50)
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private var contextActions: some View {
        switch item {
        case .proposal(let p):
            Button { onEvent(.reviewProposal(p)) } label: {
                Label(L("검토하기", "Review"), systemImage: "envelope.open")
            }
        case .draftTask(let t), .failedTask(let t), .manualTask(let t):
            ActionsTaskMenu(task: t, onEvent: onEvent)
        }
    }

    private func retry(_ task: TodoTask) {
        onEvent(ActionsTaskInfo.hasDraftInLatestRun(task) ? .reviewTask(task) : .openTask(task))
    }

    private func complete(_ task: TodoTask) {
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

/// The same terminal actions on every Actions task surface.
struct ActionsTaskMenu: View {
    let task: TodoTask
    let onEvent: (ActionsEvent) -> Void

    var body: some View {
        Button { onEvent(.openTask(task)) } label: {
            Label(L("자세히 보기", "Details"), systemImage: "info.circle")
        }
        if !task.isMacMiniHandoff, !ActionsTaskInfo.hasUnconfirmedDelivery(task),
           task.state == .needsUser || (task.state == .failed && ActionsTaskInfo.hasDraftInLatestRun(task)) {
            Button { onEvent(.reviewTask(task)) } label: {
                Label(L("초안 검토", "Review draft"), systemImage: "envelope.open")
            }
        }
        if task.state != .done {
            Button { finish(as: .done) } label: {
                Label(L("완료", "Complete"), systemImage: "checkmark")
            }
        }
        Button(role: .destructive) { finish(as: .trashed) } label: {
            Label(L("삭제", "Delete"), systemImage: "trash")
        }
    }

    private func finish(as state: TaskState) {
        guard task.state != state else { return }
        #if os(iOS)
        if state == .done { UINotificationFeedbackGenerator().notificationOccurred(.success) }
        else { UIImpactFeedbackGenerator(style: .rigid).impactOccurred() }
        ActionsTaskInfo.cancelLocalWork(task)
        #endif
        task.state = state
        task.touch()
        try? task.modelContext?.save()
        RelaySync.shared.scheduleSync()
    }
}

// MARK: - Done card ("Sent 2:24 PM · View details")

struct ActionsDoneCard: View {
    enum Subject {
        case proposal(ReplyProposal)
        case task(TodoTask)
    }
    let subject: Subject
    var context: String? = nil
    let onEvent: (ActionsEvent) -> Void

    var body: some View {
        ArcaActionCard(caption: caption, symbol: symbol, trailingLabel: context) {
            Button(action: primary) {
                actionText.frame(maxWidth: .infinity, minHeight: 50).contentShape(Capsule())
            }
                .buttonStyle(.plain)
        }
        .onTapGesture { onTap() }
        .contextMenu {
            if case .task(let t) = subject {
                ActionsTaskMenu(task: t, onEvent: onEvent)
                if t.resultMarkdown?.isEmpty == false {
                    Button { onEvent(.result(t)) } label: {
                        Label(L("결과 보기", "View result"), systemImage: "doc.text")
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
    }

    private var caption: String {
        switch subject {
        case .proposal(let p):
            let who = p.author.isEmpty ? p.channel : p.author
            return "\(p.sourceRaw == "gmail" ? L("메일", "Email") : "Slack") · \(who)"
        case .task(let t):
            return context == nil ? sourcePrefix(t).map { "\($0) · \(t.title)" } ?? t.title : t.title
        }
    }

    private var symbol: String {
        switch subject {
        case .proposal: return "checkmark.circle"
        case .task(let t): return t.resultMarkdown?.isEmpty == false ? "checkmark.circle" : "checkmark"
        }
    }

    private var actionText: some View {
        switch subject {
        case .proposal(let p):
            let when = (p.sentAt ?? p.createdAt).formatted(
                .dateTime.hour().minute()
                    .locale(Locale(identifier: ArcaLanguageResolver.isKorean ? "ko_KR" : "en_US")))
            return Text("\(L("보냈어요", "Sent")) \(when) · ")
                .foregroundStyle(ArcaTheme.mute).fontWeight(.regular)
                + Text(L("자세히 보기", "View details"))
        case .task(let t):
            if t.resultMarkdown?.isEmpty == false {
                return Text(L("결과 보기", "View result"))
            }
            return Text(L("자세히 보기", "Details"))
        }
    }

    private func primary() {
        switch subject {
        case .proposal(let p): onEvent(.receipt(p))
        case .task(let t):
            if t.sourceRaw.hasPrefix("meeting:") { onEvent(.receiptTask(t)) }
            else if t.resultMarkdown?.isEmpty == false { onEvent(.result(t)) }
            else { onEvent(.openTask(t)) }
        }
    }

    private func onTap() {
        switch subject {
        case .proposal(let p): onEvent(.receipt(p))
        case .task(let t): onEvent(.openTask(t))
        }
    }

    private func sourcePrefix(_ task: TodoTask) -> String? {
        if task.sourceRaw.hasPrefix("meeting:") { return L("회의", "Meeting") }
        return nil
    }
}

// MARK: - ARCA-at-work row

/// Delegated work in flight, or a suggestion still asking to be tossed.
/// Compact grouped rows — the design gives this no card of its own.
struct ActionsWorkingRow: View {
    @Bindable var task: TodoTask
    let onEvent: (ActionsEvent) -> Void

    /// ARCA judged it can do this itself and the user hasn't answered yet.
    private var isAsking: Bool { task.state == .open && !task.actionKind.isManual }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .top, spacing: 8) {
                statusIcon.frame(width: 18)
                VStack(alignment: .leading, spacing: 2) {
                    Text(task.title).lineLimit(2)
                        .foregroundStyle(ArcaTheme.ink)
                    Text(ActionsTaskInfo.urgencyAndDue(task))
                        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                        .foregroundStyle(task.urgency == .now || task.urgency == .today ? ArcaTheme.o1 : ArcaTheme.mute)
                    statusLine
                }
                Spacer(minLength: 0)
            }
            if isAsking { ActionsAskRow(task: task) }
        }
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .onTapGesture { onEvent(.openTask(task)) }
        .contextMenu { ActionsTaskMenu(task: task, onEvent: onEvent) }
        .analyticsPrivate()
        .onAppear { if isAsking { ActionsAskRow.markAsked(task) } }
        .onChange(of: isAsking) { _, asking in if asking { ActionsAskRow.markAsked(task) } }
    }

    @ViewBuilder
    private var statusIcon: some View {
        switch task.state {
        case .running, .tossed:
            DotLoader(size: 14)
        default:
            Image(systemName: "sparkles")
                .font(.system(size: 14, weight: .medium))
                .foregroundStyle(ArcaTheme.mute)
        }
    }

    @ViewBuilder
    private var statusLine: some View {
        switch task.state {
        case .running:
            Text(L("Arca가 처리하는 중이에요", "Arca is working on it"))
                .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
        case .tossed:
            Text(L("맥으로 보냈어요. 맥의 Arca가 처리해요.", "Sent to your Mac. Arca will run it there."))
                .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
        default:
            if let plan = ActionsTaskInfo.planLine(task) {
                Text(plan).arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute).lineLimit(2)
            }
        }
    }


}

/// "대신 처리할까요?" — the user's yes is the permission to act.
struct ActionsAskRow: View {
    @Bindable var task: TodoTask

    var body: some View {
        HStack(spacing: 8) {
            Text(L("대신 처리할까요?", "Want me to handle it?"))
                .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                .foregroundStyle(ArcaTheme.ink)
            Spacer(minLength: 4)
            Button {
                #if os(iOS)
                arcaImpact(.rigid)
                #endif
                BrainClient.track("proposal_rejected")
                Self.report("rejected", task)
                task.actionKind = .manual
                task.autonomyRationale = L("직접 하기로 했어요.", "You're handling this one.")
                task.touch()
                try? task.modelContext?.save()
                RelaySync.shared.scheduleSync()
            } label: {
                Text(L("직접 할게요", "I'll do it"))
                    .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                    .foregroundStyle(ArcaTheme.mute)
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .background(ArcaTheme.surface2, in: Capsule())
            }
            .buttonStyle(.plain)
            #if os(macOS)
            .arcaInteractiveCursor()
            #endif
            Button {
                #if os(iOS)
                arcaImpact(.medium)
                #endif
                BrainClient.track("proposal_approved")
                Self.report("approved", task)
                TaskEngine.shared.toss(task, approved: true)
            } label: {
                Text(L("맡길게요", "Go ahead"))
                    .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                    .foregroundStyle(ArcaTheme.primaryGlyph)
                    .padding(.horizontal, 14).padding(.vertical, 6)
                    .background(ArcaTheme.primaryButton, in: Capsule())
            }
            .buttonStyle(.plain)
            #if os(macOS)
            .arcaInteractiveCursor()
            #endif
        }
        .padding(.top, 2)
    }

    /// Counts each question once for the funnel, however often the row redraws.
    static func markAsked(_ task: TodoTask) {
        let key = "askedTaskUIDs"
        var asked = Set(UserDefaults.standard.stringArray(forKey: key) ?? [])
        guard asked.insert(task.uid.uuidString).inserted else { return }
        UserDefaults.standard.set(Array(asked.suffix(500)), forKey: key)
        BrainClient.track("proposal_shown")
        report("shown", task)
    }

    static func report(_ phase: String, _ task: TodoTask) {
        Analytics.proposal(phase, id: task.uid, kind: task.actionKindRaw, title: task.title,
                           source: task.sourceRaw, since: task.createdAt)
    }
}

// MARK: - Task facts shared by the sheet and rows

enum ActionsTaskInfo {
    static func urgencyAndDue(_ task: TodoTask) -> String {
        let urgency = task.urgency.label
        guard let dueAt = task.dueAt else { return urgency }
        let due = TodoTriage.dueLabel(for: dueAt).text
        let deadline = L("마감: \(due)", "Due: \(due)")
        return urgency == due ? deadline : "\(urgency) · \(deadline)"
    }

    #if os(iOS)
    @MainActor
    static func cancelLocalWork(_ task: TodoTask) {
        if let desk = TaskEngine.shared.desk,
           desk.runningIDs.contains(task.uid) || desk.waiting.contains(task.uid) {
            TaskEngine.shared.cancel(task)
        }
    }
    #endif

    @MainActor
    static func loggedSteps(_ task: TodoTask) -> [TaskStep] {
        let uid = task.uid
        let descriptor = FetchDescriptor<TaskStep>(predicate: #Predicate { $0.taskUID == uid },
                                                   sortBy: [SortDescriptor(\.at)])
        return (try? task.modelContext?.fetch(descriptor)) ?? []
    }

    @MainActor
    private static func currentSteps(_ task: TodoTask) -> ArraySlice<TaskStep> {
        let steps = loggedSteps(task)
        let boundary = steps.lastIndex { $0.kind == .plan } ?? steps.startIndex
        return steps[boundary...]
    }

    @MainActor
    static func failureReason(_ task: TodoTask) -> String? {
        let steps = currentSteps(task)
        guard let terminal = steps.last,
              terminal.kind == .failed || terminal.kind == .interrupted || terminal.kind == .cancelled else {
            return task.resultMarkdown
        }
        return terminal.text
    }

    @MainActor
    static func hasUnconfirmedDelivery(_ task: TodoTask) -> Bool {
        let last = currentSteps(task).last?.kind
        return last == .sending || last == .sendUnconfirmed
    }

    @MainActor
    static func hasDraftInLatestRun(_ task: TodoTask) -> Bool {
        guard task.resultMarkdown?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false else { return false }
        let allSteps = loggedSteps(task)
        let boundary = allSteps.lastIndex { $0.kind == .plan } ?? allSteps.startIndex
        let steps = allSteps[boundary...]
        let hasDraftStep = steps.contains { $0.kind == .draft }
        if task.state == .failed {
            let hasAnyPlan = allSteps.contains { $0.kind == .plan }
            return steps.last?.kind == .failed && (hasDraftStep || !hasAnyPlan)
        }
        return hasDraftStep
    }

    /// The one display rule for `resultMarkdown`: true only when existing
    /// state shows the text is model-written. Diagnostics, progress lines,
    /// Codex logs and app notices stay literal.
    @MainActor
    static func resultIsMarkdown(_ task: TodoTask) -> Bool {
        guard let result = task.resultMarkdown, !result.isEmpty else { return false }
        let steps = currentSteps(task)
        let external = task.actionKind == .send || task.actionKind == .broad
        switch task.state {
        case .needsUser:
            return steps.last?.kind == .draft || (steps.isEmpty && external)
        case .failed:
            return lastWriterIsGenerated(loggedSteps(task))
        case .done:
            if steps.isEmpty { return !external }
            return steps.last?.kind == .done && !steps.contains { $0.kind == .draft }
        case .open, .running, .tossed, .trashed:
            return false
        }
    }

    /// A failed task keeps whatever the last writing step left, possibly from
    /// an earlier run. In TaskDesk a `.draft` writes a draft and a run's `.done`
    /// a report; a run's `.failed` writes a diagnostic. An approval (a run that
    /// already holds a `.draft`) writes nothing when it fails and appends send
    /// evidence when it succeeds. Sending and unconfirmed-delivery steps only
    /// change status; the stored draft retains its original provenance.
    ///
    /// A quick run (`TaskEngine.toss`) writes the result but logs nothing, so a
    /// stop or relaunch can land on a run the log never opened. A desk run is
    /// stopped or interrupted only while open: after its `.plan` or a `.step`,
    /// or, for a cancel, while its `.draft` waits for approval. Anything else
    /// means the stopped run was a quick run, and its text is not the old writer's.
    /// Steps with equal timestamps keep fetch order; TaskStep has no other key.
    @MainActor
    private static func lastWriterIsGenerated(_ steps: [TaskStep]) -> Bool {
        for index in steps.indices.reversed() {
            let runStart = steps[...index].lastIndex { $0.kind == .plan } ?? steps.startIndex
            let approval = steps[runStart..<index].contains { $0.kind == .draft }
            let previous = index > steps.startIndex ? steps[index - 1].kind : nil
            switch steps[index].kind {
            case .draft: return true
            case .done: return !approval
            case .failed where approval: continue
            case .failed: return false
            case .interrupted where previous == .plan || previous == .step: continue
            case .cancelled where previous == .plan || previous == .step || previous == .draft: continue
            case .interrupted, .cancelled: return false
            case .plan, .step, .sending, .sendUnconfirmed: continue
            }
        }
        return false
    }

    /// One plain line on what "네" will do — not the classifier's reasoning.
    static func planLine(_ task: TodoTask) -> String? {
        guard task.state == .open else { return nil }
        switch task.actionKind {
        case .research: return L("찾아보고 출처와 함께 정리할게요.", "I'll look it up and summarize it with sources.")
        case .draft, .send: return L("바로 보낼 수 있게 초안을 써둘게요.", "I'll write a draft you can send as is.")
        case .broad: return L("할 수 있는 만큼 준비해둘게요.", "I'll get it as far as I can.")
        case .manual:
            return task.autonomyRationale.isEmpty || task.autonomyRationale.hasPrefix(L("직접", "You"))
                ? nil : L("직접 해야 하는 일이에요.", "This one needs you.")
        }
    }

}
