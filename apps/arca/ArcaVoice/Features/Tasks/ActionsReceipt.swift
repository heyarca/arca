
import SwiftUI
import SwiftData
import ArcaVoiceKit

/// What actually left the device: the send, what it carried, where to read
/// it, and the project the work belongs to — with the timeline moved on.
struct ActionsReceiptScreen: View {
    enum Subject {
        case proposal(ReplyProposal)
        case task(TodoTask)
    }

    let subject: Subject

    @Environment(\.dismiss) private var dismiss
    // The project card under a task receipt, when the task grew from a meeting.
    @State private var project: ActionsBoard.Project?

    var body: some View {
        ScrollView {
            ActionsReceiptBody(subject: subject, project: project)
        }
        .safeAreaInset(edge: .top, spacing: 0) { header }
        .background(ArcaBackground())
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        #endif
        .analyticsPrivate()
        .task { reloadProject() }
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

    /// The receipt of a meeting follow-up sits on the meeting it came from,
    /// with the timeline already moved past the send.
    private func reloadProject() {
        guard case .task(let task) = subject,
              task.sourceRaw.hasPrefix("meeting:") else { return }
        guard let context = task.modelContext else { return }
        let sessions = (try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []
        let allTasks = (try? context.fetch(FetchDescriptor<TodoTask>())) ?? []
        project = ActionsBoard.projects(sessions: sessions, tasks: allTasks)
            .first { $0.meetingSource == task.sourceRaw }
    }
}

/// The receipt content, separated from its scroll for the render harness.
struct ActionsReceiptBody: View {
    let subject: ActionsReceiptScreen.Subject
    var project: ActionsBoard.Project?

    @Environment(\.openURL) private var openURL
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "korean"
    @State private var showingResult = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            contextLine
            receiptCard
            if let project {
                ActionsProjectCard(project: project, onEvent: { _ in })
            }
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 16)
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
                Text(L("회의에서 나온 일", "From a meeting"))
                    .arcaTypography(size: 12, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.mute)
                    .frame(maxWidth: .infinity)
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
        case .proposal(let p): date = p.sentAt ?? p.updatedAtLabel
        case .task(let t): date = t.updatedAt
        }
        return date.formatted(
            .dateTime.month().day().hour().minute()
                .locale(Locale(identifier: ArcaLanguageResolver.isKorean ? "ko_KR" : "en_US")))
    }

    private var sendTarget: String? {
        switch subject {
        case .proposal(let p): return p.channel.isEmpty ? nil : p.channel
        case .task(let t):
            return TaskEngine.firstEmail(in: t.title + "\n" + t.detail + "\n" + (t.resultMarkdown ?? ""))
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
                        .foregroundStyle(ArcaTheme.link)
                }
                .buttonStyle(.plain)
            }
            if case .task(let t) = subject, let result = t.resultMarkdown, !result.isEmpty {
                Button {
                    withAnimation(.spring(duration: 0.22)) { showingResult.toggle() }
                } label: {
                    Text(showingResult ? L("결과 접기", "Hide result") : L("전체 결과 보기", "View the full result"))
                        .foregroundStyle(ArcaTheme.link)
                }
                .buttonStyle(.plain)
                if showingResult {
                    Text(ActionsTaskInfo.plainPreview(result))
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.mute)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
    }

}

private extension ReplyProposal {
    /// Receipts render a send time; a folded card without `sentAt` falls back.
    var updatedAtLabel: Date { sentAt ?? createdAt }
}
