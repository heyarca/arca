
import SwiftUI
import SwiftData
import ArcaVoiceKit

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

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            ActionsReviewBody(subject: subject, onSent: onSent, onClose: { dismiss() })
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .top, spacing: 0) { header }
        .background(ArcaBackground())
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        #endif
        .analyticsPrivate()
    }

    private var header: some View {
        ArcaFloatingHeader {
            ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) { dismiss() }
        } center: {
            ArcaHeaderTitlePill(title: L("검토", "Review"))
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

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            sourceLine
            infoCard
            planSteps
            actionCard
            secondaryControls
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 16)
    }

    // MARK: Source line ("메일 · susan.song@hanmi.com · 2시간 전")

    @ViewBuilder
    private var sourceLine: some View {
        switch subject {
        case .proposal(let p):
            let text = sourceText(p)
            if let url = ActionsLinks.gmailThread(p) {
                Button { openURL(url) } label: { text }
                    .buttonStyle(.plain)
            } else {
                text
            }
        case .task(let t):
            if t.sourceRaw.hasPrefix("meeting:") {
                Text(L("회의에서 나온 일", "From a meeting"))
                    .arcaTypography(size: 12, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.mute)
                    .frame(maxWidth: .infinity)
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
                + Text(p.createdAt, style: .relative).foregroundStyle(ArcaTheme.mute))
            .arcaTypography(size: 12, lineHeight: 18)
            .frame(maxWidth: .infinity)
    }

    // MARK: The draft card

    private var infoCard: some View {
        ArcaInfoCard {
            cardHeader
            ArcaInfoFields {
                if let target = sendTarget {
                    ArcaInfoField(label: targetLabel, value: target)
                }
                ArcaInfoField(label: L("제목", "Subject"), value: subjectLine)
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
                Text(title)
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(2)
            }
            Text(L("초안 · 아직 안 보냈어요", "Draft · not sent"))
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.dim)
        }
    }

    private var headerSymbol: String {
        switch subject {
        case .proposal(let p): return p.sourceRaw == "gmail" ? "envelope" : "bubble.left"
        case .task: return "envelope.open"
        }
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
        case .proposal(let p): return p.channel.isEmpty ? nil : p.channel
        case .task(let t):
            return TaskEngine.firstEmail(in: t.title + "\n" + t.detail + "\n" + (t.resultMarkdown ?? ""))
        }
    }

    private var subjectLine: String {
        switch subject {
        case .proposal(let p): return p.subject ?? L("(제목 없음)", "(no subject)")
        case .task(let t): return t.title
        }
    }

    @ViewBuilder
    private var bodyText: some View {
        switch subject {
        case .proposal(let p):
            ActionsDraftText(proposal: p, editing: editing)
        case .task(let t):
            Text(ActionsTaskInfo.plainPreview(t.resultMarkdown ?? ""))
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.ink)
                .fixedSize(horizontal: false, vertical: true)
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
            if case .proposal = subject {
                Button {
                    withAnimation(.spring(duration: 0.22)) { editing.toggle() }
                } label: {
                    Text(editing ? L("고치기 끝내기", "Done editing") : L("초안 고치기", "Edit draft"))
                        .underline()
                        .foregroundStyle(ArcaTheme.link)
                }
                .buttonStyle(.plain)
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
                PlanStepList(steps: steps) {
                    await ActionPlanRunner.run(p, context: context)
                }
                .padding(.horizontal, 8)
            }
        }
    }

    // MARK: Send

    private var actionCard: some View {
        ArcaActionCard(caption: sendCaption, symbol: "paperplane") {
            Button(action: send) {
                HStack(spacing: 6) {
                    if sending {
                        ProgressView().controlSize(.small)
                    }
                    Text(sendLabel)
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.plain)
            .disabled(sending || revising || !canSend)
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
        return sendTarget != nil ? L("메일을 보내요", "Sends the email")
                                 : L("준비된 결과를 보내요", "Sends the prepared draft")
    }

    private var sendLabel: String { L("보내기", "Send") }

    private var canSend: Bool {
        switch subject {
        case .proposal(let p): return !p.draft.isEmpty
        case .task(let t): return t.state == .needsUser
        }
    }

    // MARK: Secondary controls (proposals)

    @ViewBuilder
    private var secondaryControls: some View {
        if case .proposal(let p) = subject {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Button {
                        withAnimation(.spring(duration: 0.22)) { showDirection.toggle() }
                    } label: {
                        Text(L("바꾸기", "Change"))
                            .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                            .foregroundStyle(showDirection ? ArcaTheme.ink : ArcaTheme.mute)
                            .padding(.horizontal, 14).padding(.vertical, 8)
                            .background(ArcaTheme.surface2, in: Capsule())
                    }
                    .buttonStyle(.plain)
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
                            .background(ArcaTheme.surface2, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .disabled(sending)
                }
                if showDirection {
                    HStack(spacing: 6) {
                        TextField(L("바꿀 내용을 알려주세요", "Tell ARCA what to change"),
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
                        .disabled(revising || sending || direction.isEmpty)
                    }
                }
            }
            .padding(.horizontal, 8)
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
        guard case .proposal(let proposal) = subject, proposal.stateRaw == "failed" else { return nil }
        return AmbientOps.shared.failureReasons[proposal.uid]
            ?? L("보내지 못했어요. 다시 시도해 주세요.", "Couldn't send. Try again.")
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
            switch subject {
            case .proposal(let p):
                await AmbientOps.shared.approve(p, context: context)
                sending = false
                if p.stateRaw == "sent" {
                    onSent(.proposal(p))
                } else {
                    failure = AmbientOps.shared.failureReasons[p.uid]
                        ?? AmbientOps.shared.lastError
                        ?? L("보내지 못했어요.", "Couldn't send.")
                }
            case .task(let t):
                await TaskEngine.shared.desk?.approve(t)
                sending = false
                if t.state == .done {
                    onSent(.task(t))
                } else {
                    failure = t.resultMarkdown.map { ActionsTaskInfo.plainPreview($0) }
                        ?? L("보내지 못했어요.", "Couldn't send.")
                }
            }
        }
    }
}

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
            Text(proposal.draft)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.ink)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// Where a gmail reply thread opens, when one is known.
enum ActionsLinks {
    static func gmailThread(_ proposal: ReplyProposal) -> URL? {
        guard proposal.sourceRaw == "gmail", !proposal.threadTs.isEmpty else { return nil }
        return URL(string: "https://mail.google.com/mail/u/0/#all/\(proposal.threadTs)")
    }
}

/// The design's attachment row: file glyph on a soft tile, name, size, chevron.
struct ActionsAttachmentRow: View {
    let name: String
    let path: String?

    private var fileSize: String? {
        guard let path,
              let attributes = try? FileManager.default.attributesOfItem(atPath: path),
              let bytes = attributes[.size] as? Int, bytes > 0 else { return nil }
        return ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file)
    }

    var body: some View {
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
                if let fileSize {
                    Text(fileSize)
                        .arcaTypography(size: 12, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute)
                }
            }
            Spacer(minLength: 0)
            Image(systemName: "chevron.right")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(Color.adaptive(light: 0xA3A7B0, dark: 0x6E7178))
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .background(ArcaTheme.surface2,
                    in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}
