import SwiftUI
import SwiftData
import ArcaVoiceKit

/// A sent reply or completed task, its result, and the project it belongs to.
struct ActionsReceiptScreen: View {
    enum Subject {
        case proposal(ReplyProposal)
        case task(TodoTask)
    }

    let subject: Subject
    let onEvent: (ActionsEvent) -> Void

    @Environment(\.dismiss) private var dismiss
    @Query private var tasks: [TodoTask]
    @Query private var sessions: [RecordingSession]

    var body: some View {
        ScrollView {
            ActionsReceiptBody(subject: subject, project: project, onEvent: onEvent)
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            header.frame(maxWidth: .infinity)
                .background(ArcaTheme.bg.ignoresSafeArea(edges: .top))
        }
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
            ArcaHeaderTitlePill(title: headerTitle)
        } trailing: {
            EmptyView()
        }
        .padding(.horizontal, 16)
        .padding(.top, 6).padding(.bottom, 10)
    }

    private var headerTitle: String {
        switch subject {
        case .proposal: return L("보냈어요", "Sent")
        case .task: return L("완료", "Completed")
        }
    }

    // MARK: Project card

    /// Keep the source project visible even after it leaves the active board.
    private var project: ActionsBoard.Project? {
        guard case .task(let task) = subject,
              task.sourceRaw.hasPrefix("meeting:") else { return nil }
        return ActionsBoard.projects(sessions: sessions, tasks: tasks)
            .first { $0.meetingSource == task.sourceRaw }
    }
}

/// The receipt content, separated from its scroll for the render harness.
struct ActionsReceiptBody: View {
    let subject: ActionsReceiptScreen.Subject
    var project: ActionsBoard.Project?
    var onEvent: (ActionsEvent) -> Void = { _ in }

    @Environment(\.openURL) private var openURL
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "korean"

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            contextLine
            receiptCard
            if let project {
                ActionsProjectCard(project: project, onEvent: onEvent)
            }
        }
        .frame(maxWidth: 408, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.bottom, 16)
        .frame(maxWidth: .infinity)
    }

    // MARK: Context line

    @ViewBuilder
    private var contextLine: some View {
        switch subject {
        case .proposal(let p):
            let who = p.author.isEmpty ? p.channel : p.author
            Text("\(p.sourceRaw == "gmail" ? L("메일", "Email") : "Slack") · \(who)")
                .arcaTypography(size: 12, lineHeight: 18)
                .foregroundStyle(ArcaTheme.mute)
                .frame(maxWidth: .infinity)
        case .task(let t):
            if t.sourceRaw.hasPrefix("meeting:") {
                ActionsMeetingSourceLine(source: t.sourceRaw, onOpen: { onEvent(.recording($0)) })
            }
        }
    }

    // MARK: The receipt card

    private var receiptCard: some View {
        ArcaInfoCard {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.circle")
                        .font(.system(size: 20, weight: .medium))
                        .foregroundStyle(ArcaTheme.ink)
                    Text(title)
                        .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                        .foregroundStyle(ArcaTheme.ink)
                }
                Text(sentWhen)
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.dim)
            }
            if case .proposal(let proposal) = subject, proposal.stateRaw == "sent" {
                Text(ActionPlan.sentSummary(ActionPlan.decode(proposal.planJSON),
                                            korean: ArcaLanguageResolver.isKorean))
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
            }
            ArcaInfoFields {
                if let target = sendTarget {
                    ArcaInfoField(label: L("받는 사람", "To"), value: target)
                }
                if let attachment = attachmentName {
                    ArcaInfoField(label: L("첨부", "Attachment"), value: attachment)
                }
            }
            links
        }
    }

    private var title: String {
        switch subject {
        case .proposal(let p): return p.sourceRaw == "gmail" ? L("메일을 보냈어요", "Email sent")
                                                             : L("메시지를 보냈어요", "Message sent")
        case .task: return L("완료했어요", "Completed")
        }
    }

    private var sentWhen: String {
        let date: Date
        switch subject {
        case .proposal(let p): date = p.sentAt ?? p.createdAt
        case .task(let t): date = t.updatedAt
        }
        let locale = Locale(identifier: ArcaLanguageResolver.isKorean ? "ko_KR" : "en_US")
        if Calendar.current.isDateInToday(date) {
            let time = date.formatted(.dateTime.hour().minute().locale(locale))
            return L("오늘 \(time)", "Today, \(time)")
        }
        return date.formatted(.dateTime.month().day().hour().minute().locale(locale))
    }

    private var sendTarget: String? {
        switch subject {
        case .proposal(let p): return p.channel.isEmpty ? nil : p.channel
        case .task: return nil
        }
    }

    private var attachmentName: String? {
        if case .proposal(let p) = subject { return p.attachmentName }
        return nil
    }

    @ViewBuilder
    private var links: some View {
        VStack(alignment: .leading, spacing: 6) {
            if case .proposal(let p) = subject, let url = ActionsLinks.gmailThread(p) {
                Button { openURL(url) } label: {
                    Text(L("메일 보기", "View the email"))
                        .underline()
                        .foregroundStyle(ArcaTheme.link)
                }
                .buttonStyle(.plain)
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
            }
            if case .task(let t) = subject, let result = t.resultMarkdown, !result.isEmpty {
                Button { onEvent(.result(t)) } label: {
                    Text(L("전체 결과 보기", "View the full result"))
                        .underline()
                        .foregroundStyle(ArcaTheme.link)
                }
                .buttonStyle(.plain)
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
            }
        }
        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
    }

}
