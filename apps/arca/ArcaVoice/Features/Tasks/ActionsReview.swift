import SwiftUI
import SwiftData
import ArcaVoiceKit
import QuickLook
#if os(iOS)
import UIKit
#elseif os(macOS)
import AppKit
#endif

/// The last look before something leaves the device — one info card with the
/// draft (editable), what it will do, and the send. "아니요" stays one tap
/// away; a direction rewrites the draft in place.
struct ActionsReviewScreen: View {
    enum Subject {
        case proposal(ReplyProposal)
        case task(TodoTask)
    }

    let subject: Subject
    /// Called after a successful send; the host swaps in the receipt.
    let onSent: (Subject) -> Void
    var onOpenRecording: ((String) -> Void)? = nil

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            ActionsReviewBody(subject: subject, onSent: onSent, onClose: { dismiss() },
                              onOpenRecording: onOpenRecording)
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
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        #elseif os(macOS)
        .navigationBarBackButtonHidden(true)
        #endif
        .analyticsPrivate()
    }

    private var header: some View {
        ArcaFloatingHeader {
            #if os(macOS)
            ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back"), desktop: true) { dismiss() }
                .keyboardShortcut("[", modifiers: .command)
            #else
            ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) { dismiss() }
            #endif
        } center: {
            #if os(macOS)
            ArcaHeaderTitlePill(title: L("검토", "Review"), desktop: true)
            #else
            ArcaHeaderTitlePill(title: L("검토", "Review"))
            #endif
        } trailing: {
            EmptyView()
        }
        .padding(.horizontal, 16)
        .padding(.top, 6).padding(.bottom, 10)
    }
}

/// The review content, separated from its scroll so the render harness draws
/// the same tree without a ScrollView.
struct ActionsReviewBody: View {
    let subject: ActionsReviewScreen.Subject
    let onSent: (ActionsReviewScreen.Subject) -> Void
    var onClose: () -> Void = {}
    var onOpenRecording: ((String) -> Void)? = nil

    @Environment(\.modelContext) private var context
    @Environment(\.openURL) private var openURL
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "korean"
    @State private var sending = false
    @State private var editing = false
    @State private var showingOriginal = false
    @State private var showDirection = false
    @State private var direction = ""
    @State private var revising = false
    @State private var failure: String?
    @State private var copied = false
    #if os(macOS)
    var desktop = false
    var project: ActionsBoard.Project? = nil
    var sourceSession: RecordingSession? = nil
    var onEvent: (ActionsEvent) -> Void = { _ in }
    var focusRequest: Binding<UUID?> = .constant(nil)
    @State private var showLegacyControls = false
    @FocusState private var reviewFocused: Bool
    @AppStorage("autonomyLevel") private var autonomyRaw = AutonomyLevel.readOnly.rawValue
    #endif

    var body: some View {
        #if os(macOS)
        if desktop { desktopReview } else { standardReview }
        #else
        standardReview
        #endif
    }

    private var standardReview: some View {
        VStack(alignment: .leading, spacing: 12) {
            sourceLine
            infoCard
            planSteps
            actionCard
            secondaryControls
        }
        .frame(maxWidth: 408, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.bottom, 16)
        .frame(maxWidth: .infinity)

    }

    // MARK: Source line ("메일 · mira@example.com · 2시간 전")

    @ViewBuilder
    private var sourceLine: some View {
        switch subject {
        case .proposal(let p):
            let text = sourceText(p)
            if let url = ActionsLinks.gmailThread(p) {
                Button { openURL(url) } label: {
                    text
                        #if os(macOS)
                        .contentShape(Rectangle())
                        #endif
                }
                    .buttonStyle(.plain)
                    #if os(macOS)
                    .arcaInteractiveCursor()
                    #endif
            } else {
                text
            }
        case .task(let t):
            if t.sourceRaw.hasPrefix("meeting:") {
                ActionsMeetingSourceLine(source: t.sourceRaw, onOpen: onOpenRecording)
            }
        }
    }

    private func sourceText(_ p: ReplyProposal) -> some View {
        let who = p.author.isEmpty ? p.channel : p.author
        let source = p.sourceRaw == "gmail" ? L("메일", "Email") : "Slack"
        return (Text("\(source) · ").foregroundStyle(ArcaTheme.mute)
                + Text(who).underline(ActionsLinks.gmailThread(p) != nil)
                    .foregroundStyle(ActionsLinks.gmailThread(p) != nil ? ArcaTheme.link : ArcaTheme.mute)
                + Text(" · ").foregroundStyle(ArcaTheme.mute)
                + Text(replyAge(p.createdAt)).foregroundStyle(ArcaTheme.mute))
            .arcaTypography(size: 12, lineHeight: 18)
            .frame(maxWidth: .infinity)
    }

    private func replyAge(_ date: Date) -> String {
        let formatter = RelativeDateTimeFormatter()
        formatter.locale = Locale(identifier: ArcaLanguageResolver.isKorean ? "ko_KR" : "en_US")
        formatter.unitsStyle = .full
        return formatter.localizedString(for: date, relativeTo: .now)
    }

    // MARK: The draft card

    private var infoCard: some View {
        ArcaInfoCard {
            cardHeader
            ArcaInfoFields {
                if let target = sendTarget {
                    ArcaInfoField(label: targetLabel, value: target)
                }
                if let subjectLine {
                    ArcaInfoField(label: L("제목", "Subject"), value: subjectLine)
                }
            }
            Rectangle().fill(ArcaTheme.line).frame(height: 1)
            bodyText
            if let attachment = attachmentName {
                ActionsAttachmentRow(name: attachment, path: attachmentPath)
            }
            editLinks
        }
    }

    private var cardHeader: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                Image(systemName: headerSymbol)
                    .font(.system(size: 20, weight: .medium))
                    .foregroundStyle(ArcaTheme.ink)
                headerTitle
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(2)
            }
            Text(draftStatus)
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.dim)
        }
    }

    private var draftStatus: String {
        switch subject {
        case .proposal(let p) where p.stateRaw == "sent": return L("보냈어요", "Sent")
        case .proposal(let p) where p.stateRaw == "sending": return L("보내는 중이에요", "Sending")
        case .proposal(let p) where p.stateRaw == "skipped": return L("건너뛰었어요", "Skipped")
        case .task(let t) where t.state == .done: return L("완료했어요", "Completed")
        case .task(let t) where t.state == .running: return L("작업 진행 중", "In progress")
        case .task(let t) where t.state == .tossed: return L("맥에서 처리 중", "With your Mac")
        case .task(let t) where t.state == .trashed: return L("삭제된 작업", "Removed")
        default: break
        }
        if case .task(let t) = subject, t.state == .failed, !hasTaskDraft {
            return L("초안을 만들지 못했어요", "Draft unavailable")
        }
        return L("초안 · 아직 안 보냈어요", "Draft · Not sent")
    }

    private var headerSymbol: String {
        switch subject {
        case .proposal(let p): return p.sourceRaw == "gmail" ? "envelope" : "bubble.left"
        case .task: return "envelope.open"
        }
    }

    private var headerTitle: Text {
        if case .proposal(let proposal) = subject,
           let question = proposal.question, !question.isEmpty {
            return Text(MarkdownInlineText.attributed(question, tint: ArcaTheme.link))
        }
        return Text(title)
    }

    private var title: String {
        switch subject {
        case .proposal(let p):
            if let question = p.question, !question.isEmpty { return question }
            let who = p.author.isEmpty ? p.channel : p.author
            return L("\(who)에게 답장", "Reply to \(who)")
        case .task(let t): return t.title
        }
    }

    private var targetLabel: String {
        if case .proposal(let p) = subject { return p.sourceRaw == "gmail" ? L("받는 사람", "To") : L("채널", "Channel") }
        return L("받는 사람", "To")
    }

    private var sendTarget: String? {
        switch subject {
        case .proposal(let p):
            return p.channel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : p.channel
        case .task(let t):
            return TaskEngine.firstEmail(in: t.title + "\n" + t.detail + "\n" + (t.resultMarkdown ?? ""))
        }
    }

    private var subjectLine: String? {
        switch subject {
        case .proposal(let p): return p.subject
        case .task(let t): return t.title
        }
    }

    @ViewBuilder
    private var bodyText: some View {
        switch subject {
        case .proposal(let p):
            ActionsDraftText(proposal: p, editing: editing)
                .disabled(sending || !canEdit)
        case .task(let t):
            if t.state == .failed, !hasTaskDraft {
                Text(L("검토한 초안이 없어요. 뒤로 가서 작업을 다시 시도해 주세요.",
                       "No reviewed draft is available. Go back and retry the task."))
                    .arcaTypography(size: 15, lineHeight: 20)
                    .foregroundStyle(ArcaTheme.mute)
            } else if editing, hasTaskDraft {
                TextField(L("초안", "Draft"), text: Binding(
                    get: { t.resultMarkdown ?? "" },
                    set: { text in
                        guard !sending, t.state == .needsUser || t.state == .failed else { return }
                        t.resultMarkdown = text
                        t.touch()
                        try? context.save()
                        copied = false
                    }
                ), axis: .vertical)
                .textFieldStyle(.plain)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.ink)
                .lineLimit(4...14)
                .disabled(sending || !canEdit)
            } else {
                taskResultText(t)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .foregroundStyle(ArcaTheme.ink)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
        }
    }

    @ViewBuilder
    private func taskResultText(_ task: TodoTask) -> some View {
        if ActionsTaskInfo.resultIsMarkdown(task) {
            MarkdownText(task.resultMarkdown ?? "", font: ArcaFont.font(15), tint: ArcaTheme.link)
        } else {
            Text(task.resultMarkdown ?? "")
        }
    }

    private var attachmentName: String? {
        if case .proposal(let p) = subject { return p.attachmentName }
        return nil
    }

    private var attachmentPath: String? {
        if case .proposal(let p) = subject { return p.attachmentPath }
        return nil
    }

    @ViewBuilder
    private var editLinks: some View {
        VStack(alignment: .leading, spacing: 6) {
            if canEdit {
                Button {
                    withAnimation(.spring(duration: 0.22)) { editing.toggle() }
                } label: {
                    Text(editing ? L("고치기 끝내기", "Done editing") : L("초안 고치기", "Edit draft"))
                        .underline()
                        .foregroundStyle(ArcaTheme.link)
                }
                .buttonStyle(.plain)
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
            }
            if originalText != nil {
                Button {
                    withAnimation(.spring(duration: 0.22)) { showingOriginal.toggle() }
                } label: {
                    Text(showingOriginal ? L("받은 내용 접기", "Hide original")
                                         : L("받은 내용 보기", "Show original"))
                        .underline()
                        .foregroundStyle(ArcaTheme.link)
                }
                .buttonStyle(.plain)
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
            }
            if showingOriginal, let original = originalText {
                Text(original)
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.mute)
                    .lineLimit(8)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
    }

    private var originalText: String? {
        if case .proposal(let p) = subject, !p.original.isEmpty { return p.original }
        return nil
    }

    // MARK: Plan steps (proposals from triage)

    @ViewBuilder
    private var planSteps: some View {
        if case .proposal(let p) = subject {
            let steps = ActionPlan.decode(p.planJSON)
            if !steps.isEmpty {
                #if os(macOS)
                PlanStepList(steps: steps, adaptiveStyle: true) {
                    await ActionPlanRunner.run(p, context: context)
                }
                .padding(.horizontal, 8)
                #else
                PlanStepList(steps: steps) {
                    await ActionPlanRunner.run(p, context: context)
                }
                .padding(.horizontal, 8)
                #endif
            }
        }
    }

    // MARK: Send

    @ViewBuilder
    private var actionCard: some View {
        if sendTarget != nil, !draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
           canSend || sending {
            ArcaActionCard(caption: sendCaption, symbol: "paperplane") {
                Button(action: send) {
                    HStack(spacing: 6) {
                        if sending {
                            ProgressView().controlSize(.small)
                        }
                        Text(sendLabel)
                    }
                    .frame(maxWidth: .infinity, minHeight: 50)
                    .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
                .disabled(sending || revising || !canSend)
            }
        }
    }

    private var sendCaption: String {
        if case .proposal(let p) = subject {
            if p.attachmentName != nil {
                return p.sourceRaw == "gmail"
                    ? L("첨부 1개와 함께 메일을 보내요", "Sends 1 email with 1 attachment")
                    : L("첨부 1개와 함께 메시지를 보내요", "Sends 1 message with 1 attachment")
            }
            return p.sourceRaw == "gmail" ? L("메일을 보내요", "Sends the email")
                                          : L("메시지를 보내요", "Sends the message")
        }
        return L("초안 보내기 시도", "Try sending the draft")
    }

    private var sendLabel: String {
        switch subject {
        case .proposal(let p) where p.stateRaw == "failed": return L("다시 시도", "Retry")
        case .task(let t) where t.state == .failed || failure != nil: return L("다시 시도", "Retry")
        case .proposal(let p) where p.sourceRaw == "gmail": return L("메일 보내기", "Send email")
        default: return L("보내기", "Send")
        }
    }

    private var draftText: String {
        switch subject {
        case .proposal(let p): return p.draft
        case .task(let t):
            return t.state == .failed && !hasTaskDraft ? "" : t.resultMarkdown ?? ""
        }
    }

    private var hasTaskDraft: Bool {
        guard case .task(let t) = subject else { return false }
        if t.state == .needsUser { return true }
        return ActionsTaskInfo.hasDraftInLatestRun(t)
    }

    private var canEdit: Bool {
        guard !sending, !revising else { return false }
        switch subject {
        case .proposal(let p): return p.stateRaw == "proposed" || p.stateRaw == "failed"
        case .task(let t):
            return !t.isMacMiniHandoff && !ActionsTaskInfo.hasUnconfirmedDelivery(t)
                && hasTaskDraft && (t.state == .needsUser || t.state == .failed)
        }
    }

    private var canSend: Bool {
        guard sendTarget != nil,
              !draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        switch subject {
        case .proposal(let p): return p.stateRaw == "proposed" || p.stateRaw == "failed"
        case .task(let t):
            return !t.isMacMiniHandoff && !ActionsTaskInfo.hasUnconfirmedDelivery(t)
                && (t.state == .needsUser || (t.state == .failed && hasTaskDraft))
        }
    }

    // MARK: Secondary controls (proposals)

    @ViewBuilder
    private var secondaryControls: some View {
        if case .proposal(let p) = subject, p.stateRaw == "proposed" || p.stateRaw == "failed" {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Button {
                        withAnimation(.spring(duration: 0.22)) { showDirection.toggle() }
                    } label: {
                        Text(L("바꾸기", "Change"))
                            .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                            .foregroundStyle(showDirection ? ArcaTheme.ink : ArcaTheme.mute)
                            .padding(.horizontal, 14).padding(.vertical, 8)
                            .background(ArcaTheme.surface, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    #if os(macOS)
                    .arcaInteractiveCursor()
                    #endif
                    .disabled(sending)
                    Spacer()
                    Button {
                        AmbientOps.shared.skip(p, context: context)
                        onClose()
                    } label: {
                        Text(L("아니요", "No"))
                            .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                            .foregroundStyle(ArcaTheme.mute)
                            .padding(.horizontal, 14).padding(.vertical, 8)
                            .background(ArcaTheme.surface, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    #if os(macOS)
                    .arcaInteractiveCursor()
                    #endif
                    .disabled(sending)
                }
                if showDirection {
                    HStack(spacing: 6) {
                        TextField(L("바꿀 내용을 알려주세요", "Tell Arca what to change"),
                                  text: $direction, axis: .vertical)
                            .textFieldStyle(.plain)
                            .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                            .lineLimit(1...3)
                            .padding(10)
                            .background(ArcaTheme.surface2,
                                        in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .onSubmit(applyDirection)
                        Button(action: applyDirection) {
                            if revising {
                                ProgressView().controlSize(.small).frame(width: 18, height: 18)
                            } else {
                                Image(systemName: "arrow.up.circle.fill")
                                    .font(.system(size: 22))
                                    .foregroundStyle(direction.isEmpty ? AnyShapeStyle(ArcaTheme.mute)
                                                                       : AnyShapeStyle(ArcaTheme.ink))
                            }
                        }
                        .buttonStyle(.plain)
                        #if os(macOS)
                        .arcaInteractiveCursor()
                        #endif
                        .disabled(revising || sending || direction.isEmpty)
                    }
                }
            }
            .padding(.horizontal, 8)
        }
        if case .task = subject, hasTaskDraft {
            HStack {
                Button {
                    copyDraft()
                    copied = true
                } label: {
                    Label(copied ? L("복사했어요", "Copied") : L("복사하기", "Copy"),
                          systemImage: copied ? "checkmark" : "doc.on.doc")
                        #if os(macOS)
                        .contentShape(Rectangle())
                        #endif
                }
                #if os(macOS)
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                #endif
                Spacer()
                ShareLink(item: draftText) {
                    Label(L("공유하기", "Share"), systemImage: "square.and.arrow.up")
                        #if os(macOS)
                        .contentShape(Rectangle())
                        #endif
                }
                #if os(macOS)
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                #endif
            }
            .arcaTypography(size: 15, lineHeight: 20)
            .foregroundStyle(ArcaTheme.link)
            .padding(.horizontal, 8)
            if sendTarget == nil {
                Text(L("받는 사람을 찾지 못했어요. 초안을 복사하거나 공유해서 직접 보내 주세요.",
                       "No recipient found. Copy or share the draft to send it yourself."))
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                    .padding(.horizontal, 8)
            }
        }
        if let message = failure ?? previousFailure {
            Text(message)
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.o1)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 8)
        }
    }

    private var previousFailure: String? {
        switch subject {
        case .proposal(let p) where p.stateRaw == "failed":
            return AmbientOps.shared.failureReasons[p.uid]
                ?? L("보내지 못했어요. 다시 시도해 주세요.", "Couldn't send. Try again.")
        case .task(let t) where t.state == .failed:
            return taskFailure(t)
        default: return nil
        }
    }

    private func taskFailure(_ task: TodoTask) -> String {
        let error = ActionsTaskInfo.failureReason(task)
        if let error, !error.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return error }
        return hasTaskDraft
            ? L("보내지 못했어요. 초안을 복사해서 직접 보내 주세요.",
                "Couldn't send. Copy the draft and send it yourself.")
            : L("초안을 만들지 못했어요. 뒤로 가서 작업을 다시 시도해 주세요.",
                "Couldn't prepare the draft. Go back and retry the task.")
    }

    private func copyDraft() {
        #if os(iOS)
        UIPasteboard.general.string = draftText
        #else
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(draftText, forType: .string)
        #endif
    }

    private func applyDirection() {
        let text = direction.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !revising, !sending else { return }
        revising = true
        Task { @MainActor in
            guard case .proposal(let p) = subject else { return }
            let applied = await AmbientOps.shared.revise(p, direction: text, context: context)
            revising = false
            guard applied else {
                failure = AmbientOps.shared.lastError
                    ?? L("고치지 못했어요. 다시 시도해 주세요.", "Couldn't revise. Try again.")
                return
            }
            direction = ""
            withAnimation(.spring(duration: 0.22)) {
                showDirection = false
                editing = true
            }
        }
    }

    private func send() {
        guard !sending, !revising, canSend else { return }
        sending = true
        failure = nil
        Task { @MainActor in
            defer { sending = false }
            guard canSend else { return }
            switch subject {
            case .proposal(let p):
                await AmbientOps.shared.approve(p, context: context)
                if p.stateRaw == "sent" {
                    onSent(.proposal(p))
                } else {
                    failure = AmbientOps.shared.failureReasons[p.uid]
                        ?? AmbientOps.shared.lastError
                        ?? L("보내지 못했어요.", "Couldn't send.")
                }
            case .task(let t):
                guard let desk = TaskEngine.shared.desk else {
                    failure = L("보내지 못했어요. 초안을 복사해서 직접 보내 주세요.",
                                "Couldn't send. Copy the draft and send it yourself.")
                    return
                }
                // Only an explicit Retry restores approval of the existing draft.
                if t.state == .failed { t.state = .needsUser }
                await desk.approve(t)
                if t.state == .done {
                    onSent(.task(t))
                } else {
                    failure = taskFailure(t)
                }
            }
        }
    }
}


#if os(macOS)
private extension ActionsReviewBody {
    var desktopReview: some View {
        GeometryReader { geometry in
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    Color.clear.frame(width: geometry.size.width >= 700 ? 150 : 43, height: 43)
                    Spacer(minLength: 0)
                    ArcaHeaderTitlePill(title: L("보내기 전 검토", "Review before sending"), desktop: true)
                    Spacer(minLength: 0)
                    HStack {
                        Spacer(minLength: 0)
                        ArcaHeaderRoundMenu(label: L("더 보기", "More")) {
                            if case .proposal = subject {
                                Button(L("바꾸기", "Change")) { showDirection.toggle() }
                                    .disabled(!canEdit)
                                Button(L("답장 컨트롤", "Reply controls")) { showLegacyControls = true }
                                    .disabled(sending || revising || !canEdit)
                            }
                            Button(copied ? L("복사했어요", "Copied") : L("복사하기", "Copy")) { copyDraft(); copied = true }
                                .disabled(draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            ShareLink(item: draftText) { Text(L("공유하기", "Share")) }
                                .disabled(draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            if case .task(let task) = subject {
                                ActionsTaskMenu(task: task, onEvent: onEvent)
                                Button(L("작업 컨트롤", "Task controls")) { showLegacyControls = true }
                                    .disabled(sending || revising)
                            }
                        }
                        .popover(isPresented: $showLegacyControls) {
                            Group {
                                switch subject {
                                case .proposal(let proposal): ReplyApprovalRow(proposal: proposal, adaptiveStyle: true)
                                case .task(let task):
                                    TodoTaskRow(task: task, level: AutonomyLevel(rawValue: autonomyRaw) ?? .readOnly, adaptiveStyle: true)
                                }
                            }
                            .padding(20).frame(width: 420).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
                        }
                    }.frame(width: geometry.size.width >= 700 ? 150 : 43)
                }
                .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8)
                ScrollView {
                    if geometry.size.width >= 820 {
                        HStack(alignment: .top, spacing: 12) {
                            desktopDraft.frame(width: 394)
                            desktopContext.frame(width: 394)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.top, 4).padding(.bottom, 12)
                    } else {
                        VStack(spacing: 12) {
                            desktopDraft
                            desktopContext
                        }
                        .frame(maxWidth: 394).padding(.horizontal, 16)
                        .frame(maxWidth: .infinity)
                        .padding(.top, 4).padding(.bottom, 12)
                    }
                }
                .disabled(showLegacyControls)
                desktopFooter.disabled(showLegacyControls)
            }
        }
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
        .focusable().focused($reviewFocused).focusEffectDisabled()
        .onAppear { takeRequestedFocus() }
        .onChange(of: focusRequest.wrappedValue) { _, request in
            if request != nil { takeRequestedFocus() }
        }
        .onKeyPress(.return, phases: .down) { press in
            guard press.modifiers == .command, !showLegacyControls else { return .ignored }
            if showDirection {
                if canEdit, !direction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    applyDirection()
                }
                return .handled
            }
            guard canSend, !sending, !revising else { return .ignored }
            send()
            return .handled
        }
        .analyticsPrivate()
    }

    private func takeRequestedFocus() {
        guard focusRequest.wrappedValue != nil else { return }
        reviewFocused = true
        focusRequest.wrappedValue = nil
    }

    var desktopDraft: some View {
        VStack(spacing: 12) {
            ArcaInfoCard {
                VStack(alignment: .leading, spacing: 4.67) {
                    HStack(spacing: 8) {
                        if headerSymbol == "bubble.left" {
                            Image(systemName: headerSymbol).font(.system(size: 20, weight: .medium))
                        } else {
                            Image("MacChatMail").resizable().renderingMode(.template).frame(width: 20, height: 20)
                                .accessibilityHidden(true)
                        }
                        headerTitle.arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                            .lineLimit(1).help(title)
                    }.frame(height: 20)
                    Text(draftStatus).arcaTypography(size: 13, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.dim).frame(height: 16)
                }
                VStack(alignment: .leading, spacing: 8.67) {
                    if let target = sendTarget { desktopField(label: targetLabel, value: target) }
                    if let subjectLine { desktopField(label: L("제목", "Subject"), value: subjectLine) }
                }
                Rectangle().fill(ArcaTheme.line).frame(height: 1)
                desktopBodyText
                if let attachment = attachmentName { ActionsAttachmentRow(name: attachment, path: attachmentPath) }
                if canEdit {
                    Button { editing.toggle() } label: {
                        Text(editing ? L("고치기 끝내기", "Done editing") : L("초안 고치기", "Edit draft"))
                            .underline().foregroundStyle(ArcaTheme.link)
                            .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15).frame(height: 20)
                    }.buttonStyle(.plain).arcaInteractiveCursor()
                }
            }
            if showDirection {
                ArcaInfoCard {
                    TextField(L("바꿀 내용을 알려주세요", "Tell Arca what to change"), text: $direction, axis: .vertical)
                        .textFieldStyle(.plain).arcaTypography(size: 15, lineHeight: 20).onSubmit(applyDirection)
                    Button(action: applyDirection) {
                        Text(L("적용", "Apply"))
                            .arcaTypography(size: 16, lineHeight: 20, weight: .medium, tracking: -0.16)
                            .frame(width: 110, height: 52).arcaGlass(radius: 26, desktop: true)
                    }
                    .buttonStyle(.plain)
                    .arcaInteractiveCursor()
                    .disabled(revising || sending || direction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            if let message = failure ?? previousFailure {
                Text(message).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
            }
            if sendTarget == nil {
                Text(L("받는 사람을 찾지 못했어요. 더 보기에서 초안을 복사하거나 공유해 주세요.",
                       "No recipient found. Use More to copy or share the draft."))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            }
        }
    }

    @ViewBuilder var desktopBodyText: some View {
        if editing || (draftText.isEmpty && !hasTaskDraft) {
            bodyText
        } else {
            draftReader
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
        }
    }

    @ViewBuilder private var draftReader: some View {
        if case .task(let task) = subject, !ActionsTaskInfo.resultIsMarkdown(task) {
            Text(draftText)
        } else {
            MarkdownText(draftText, font: ArcaFont.font(15), tint: ArcaTheme.link)
        }
    }

    private func desktopField(label: String, value: String) -> some View {
        VStack(alignment: .leading, spacing: 1.33) {
            Text(label).arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.dim).frame(height: 16)
            Text(value).arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .fixedSize(horizontal: false, vertical: true).frame(minHeight: 20, alignment: .leading)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    var desktopContext: some View {
        VStack(spacing: 12) {
            desktopSourceCard
            if let project { ActionsProjectCard(project: project, onEvent: onEvent) }
            planSteps
        }
    }

    @ViewBuilder var desktopSourceCard: some View {
        switch subject {
        case .proposal(let proposal):
            if !proposal.original.isEmpty || !proposal.author.isEmpty || !proposal.channel.isEmpty {
                ArcaInfoCard {
                    let who = proposal.author.isEmpty ? proposal.channel : proposal.author
                    let source = proposal.sourceRaw == "gmail" ? L("메일", "Email") : "Slack"
                    desktopSourceHeader("\(source) · \(who) · \(replyAge(proposal.createdAt))")
                    if !proposal.original.isEmpty {
                        Text(proposal.original).arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                            .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                    }
                    if let url = ActionsLinks.gmailThread(proposal) {
                        Button { openURL(url) } label: {
                            Text(L("메일 보기", "View the email")).underline().foregroundStyle(ArcaTheme.link)
                                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15).frame(height: 20)
                        }.buttonStyle(.plain).arcaInteractiveCursor()
                    }
                }
            }
        case .task(let task):
            if let session = sourceSession ?? project?.session {
                ArcaInfoCard {
                    let when = session.createdAt.formatted(.dateTime.month().day().hour().minute()
                        .locale(Locale(identifier: ArcaLanguageResolver.isKorean ? "ko_KR" : "en_US")))
                    desktopSourceHeader("\(session.title) · \(when)")
                    if let onOpenRecording {
                        Button { onOpenRecording(session.directoryName) } label: {
                            Text(L("\(session.title)에서 나온 일", "From \(session.title)"))
                                .underline().foregroundStyle(ArcaTheme.link)
                                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15).frame(height: 20)
                        }.buttonStyle(.plain).arcaInteractiveCursor()
                    }
                }
            } else if task.sourceRaw.hasPrefix("meeting:") {
                sourceLine
            }
        }
    }

    private func desktopSourceHeader(_ subtitle: String) -> some View {
        VStack(alignment: .leading, spacing: 4.67) {
            HStack(spacing: 8) {
                Image("MacActionsQuote").resizable().renderingMode(.template).frame(width: 20, height: 20)
                    .accessibilityHidden(true)
                Text(L("Arca가 초안을 쓴 이유", "Why Arca drafted this"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .lineLimit(1)
            }.frame(height: 20)
            Text(subtitle).arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.dim).lineLimit(1).frame(height: 16)
        }
    }

    var desktopFooter: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                Text(sendCaption).arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.mute).fixedSize(horizontal: true, vertical: false).frame(height: 16)
                Spacer(minLength: 10)
                desktopSendButtons
            }
            VStack(alignment: .trailing, spacing: 10) {
                Text(sendCaption).arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.mute).fixedSize(horizontal: true, vertical: false).frame(height: 16)
                desktopSendButtons
            }
        }
        .padding(.horizontal, 24).padding(.top, 10).padding(.bottom, 20)
    }

    var desktopSendButtons: some View {
        HStack(spacing: 10) {
            if case .proposal(let proposal) = subject, ["proposed", "failed"].contains(proposal.stateRaw) {
                Button {
                    guard !sending, !revising, ["proposed", "failed"].contains(proposal.stateRaw) else { return }
                    AmbientOps.shared.skip(proposal, context: context)
                    onClose()
                } label: {
                    Text(L("건너뛰기", "Skip"))
                        .arcaTypography(size: 16, lineHeight: 20, weight: .medium, tracking: -0.16)
                        .frame(width: 110, height: 52).arcaGlass(radius: 26, desktop: true)
                }.buttonStyle(.plain).arcaInteractiveCursor(enabled: ["proposed", "failed"].contains(proposal.stateRaw)).disabled(sending || revising)
            }
            if canSend || sending {
                Button(action: send) {
                    HStack(spacing: 9) {
                        if sending { ProgressView().controlSize(.small).tint(ArcaTheme.primaryGlyph) }
                        else { Image(systemName: "paperplane").font(.system(size: 18)) }
                        Text(sendLabel).arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                        if reviewFocused, !showDirection, canSend, !sending, !revising {
                            Text("⌘↩").arcaTypography(size: 11, lineHeight: 14, weight: .semibold)
                                .padding(.horizontal, 6).padding(.vertical, 2)
                                .background(.white.opacity(0.24), in: RoundedRectangle(cornerRadius: 6))
                        }
                    }
                    .foregroundStyle(ArcaTheme.primaryGlyph).frame(width: 230, height: 52)
                    .background(ArcaTheme.primaryButton, in: Capsule())
                }.buttonStyle(.plain).arcaInteractiveCursor().disabled(sending || revising || !canSend || showDirection)
            }
        }
    }
}
#endif


#if DEBUG && os(macOS)
extension ActionsReviewBody {
    static func preview(subject: ActionsReviewScreen.Subject, direction: String? = nil,
                        editing: Bool = false, sending: Bool = false) -> ActionsReviewBody {
        var view = ActionsReviewBody(subject: subject, onSent: { _ in }, desktop: true, focusRequest: .constant(UUID()))
        view._showDirection = State(initialValue: direction != nil)
        view._direction = State(initialValue: direction ?? "")
        view._editing = State(initialValue: editing)
        view._sending = State(initialValue: sending)
        return view
    }

    static func previewDraft(subject: ActionsReviewScreen.Subject, editing: Bool = false) -> some View {
        preview(subject: subject, editing: editing).desktopDraft
    }

    static func previewSource(subject: ActionsReviewScreen.Subject) -> some View {
        preview(subject: subject).desktopSourceCard
    }

    static func previewBody(subject: ActionsReviewScreen.Subject) -> some View {
        preview(subject: subject).desktopBodyText
    }
}
#endif

/// The draft body, editable in place — `@Bindable` needs its own view.
struct ActionsDraftText: View {
    @Bindable var proposal: ReplyProposal
    var editing: Bool

    var body: some View {
        if editing {
            TextField(L("초안", "Draft"), text: $proposal.draft, axis: .vertical)
                .textFieldStyle(.plain)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.ink)
                .lineLimit(4...14)
        } else {
            MarkdownText(proposal.draft, font: ArcaFont.font(15), tint: ArcaTheme.link)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.ink)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// Resolves the stored meeting source without changing the selected tab.
struct ActionsMeetingSourceLine: View {
    @Query private var sessions: [RecordingSession]
    let onOpen: ((String) -> Void)?

    init(source: String, onOpen: ((String) -> Void)? = nil) {
        let directory = String(source.dropFirst("meeting:".count))
        _sessions = Query(filter: #Predicate<RecordingSession> { $0.directoryName == directory })
        self.onOpen = onOpen
    }

    var body: some View {
        Group {
            if let session = sessions.first {
                if let onOpen {
                    Button { onOpen(session.directoryName) } label: {
                        linkedTitle(session.title)
                            .multilineTextAlignment(.center)
                    }
                    .buttonStyle(.plain)
                    #if os(macOS)
                    .arcaInteractiveCursor()
                    #endif
                } else {
                    Text(L("\(session.title)에서 나온 일", "From \(session.title)"))
                        .foregroundStyle(ArcaTheme.mute)
                }
            } else {
                Text(L("회의에서 나온 일", "From a meeting"))
                    .foregroundStyle(ArcaTheme.mute)
            }
        }
        .arcaTypography(size: 12, lineHeight: 18)
        .frame(maxWidth: .infinity)
    }

    private func linkedTitle(_ title: String) -> Text {
        let link = Text(title).underline().foregroundStyle(ArcaTheme.link)
        return ArcaLanguageResolver.isKorean
            ? Text("\(link)에서 나온 일").foregroundStyle(ArcaTheme.mute)
            : Text("From \(link)").foregroundStyle(ArcaTheme.mute)
    }
}

/// Where a gmail reply thread opens, when one is known.
enum ActionsLinks {
    static func gmailThread(_ proposal: ReplyProposal) -> URL? {
        guard proposal.sourceRaw == "gmail", !proposal.threadTs.isEmpty else { return nil }
        return URL(string: "https://mail.google.com/mail/u/0/#all/\(proposal.threadTs)")
    }
}

/// Local attachment metadata and a preview only while the file exists.
struct ActionsAttachmentRow: View {
    let name: String
    let path: String?
    @Environment(\.colorScheme) private var colorScheme
    @State private var previewURL: URL?

    private var fileURL: URL? {
        guard let path else { return nil }
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory),
              !isDirectory.boolValue else { return nil }
        return URL(fileURLWithPath: path)
    }

    private var metadata: String {
        if path != nil, fileURL == nil { return L("파일을 찾을 수 없어요", "File not found") }
        let ext = URL(fileURLWithPath: name).pathExtension.uppercased()
        return [ext.isEmpty ? nil : ext, fileSize].compactMap { $0 }.joined(separator: " · ")
    }

    private var fileSize: String? {
        guard let path,
              let attributes = try? FileManager.default.attributesOfItem(atPath: path),
              let bytes = attributes[.size] as? Int, bytes > 0 else { return nil }
        return ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file)
    }

    var body: some View {
        Group {
            if let url = fileURL {
                Button { previewURL = url } label: { row }
                    .buttonStyle(.plain)
                    #if os(macOS)
                    .arcaInteractiveCursor()
                    #endif
                    .accessibilityHint(L("첨부 파일 미리보기", "Previews the attachment"))
            } else {
                row
            }
        }
        .quickLookPreview($previewURL)
        #if DEBUG
        .task {
            if ProcessInfo.processInfo.arguments.contains("-arcaOpenActionsAttachment") {
                previewURL = fileURL
            }
        }
        #endif
    }

    private var row: some View {
        HStack(spacing: 10) {
            Image(systemName: "doc.text")
                .font(.system(size: 18, weight: .medium))
                .foregroundStyle(ArcaTheme.dim)
                .frame(width: 34, height: 34)
                .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            VStack(alignment: .leading, spacing: 1) {
                Text(name)
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(1)
                if !metadata.isEmpty {
                    Text(metadata)
                        .arcaTypography(size: 12, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute)
                }
            }
            Spacer(minLength: 0)
            if fileURL != nil {
                #if os(macOS)
                ArcaRowChevron()
                #else
                Image(systemName: "chevron.right")
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(ArcaTheme.mute)
                    .accessibilityHidden(true)
                #endif
            }
        }
        .contentShape(Rectangle())
        .padding(.leading, 9).padding(.trailing, 12).padding(.vertical, 9)
        .background(ArcaTheme.surface2,
                    in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(ArcaTheme.ink.opacity(colorScheme == .light ? 0.05 : 0), lineWidth: 1)
        }
        .shadow(color: ArcaTheme.ink.opacity(colorScheme == .light ? 0.04 : 0), radius: 2, x: 0, y: 1)
        .accessibilityElement(children: .combine)
    }
}
