#if os(iOS)
import SwiftUI
import ArcaVoiceKit

/// "승인하고 보내기": the summary that will go out (editable), who gets it,
/// optionally a Slack channel, and one button. Nothing leaves before the tap;
/// once sent the card collapses to what went where, on every device.
struct ApproveSendCard: View {
    let session: RecordingSession
    let notes: MeetingNotes
    /// Everyone known from the meeting (speakers, planned, calendar). Arrives
    /// late when the calendar answers, so the selection is derived, not copied.
    let attendeeEmails: [String]

    @Environment(\.modelContext) private var modelContext
    @State private var summary: String?
    @State private var removed: Set<String> = []
    @State private var added: [String] = []
    @State private var newEmail = ""
    @State private var slackChannel = ""
    @State private var slackConnected: Bool?
    @State private var sending = false
    @State private var failure: String?
    @State private var editing = false

    static var ownerEmail: String? {
        [AccountDefaults.string("summaryEmailRecipient"), AccountDefaults.string("cloudAccountEmail")]
            .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first { $0.contains("@") }
    }

    private var candidates: [String] {
        MeetingShare.prefillRecipients(owner: Self.ownerEmail, attendees: attendeeEmails + added)
    }
    private var recipients: [String] { candidates.filter { !removed.contains($0.lowercased()) } }
    private var note: SessionNote? { session.note }

    var body: some View {
        ArcaInfoCard(maxWidth: .infinity) {
            if let note, let sharedAt = note.sharedAt, !sending {
                sentState(note: note, at: sharedAt)
            } else {
                approveState
            }
        }
        .task {
            #if DEBUG && targetEnvironment(simulator)
            if UserDefaults.standard.bool(forKey: "arcaShareFixtureSlack") { slackConnected = true; return }
            #endif
            guard !SidebarFixtureMode.isActive else { slackConnected = false; return }
            slackConnected = await AmbientOps.shared.hasAccount("slack")
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("approve-send-card")
    }

    // MARK: - Before

    @ViewBuilder private var approveState: some View {
        Label(L("회의록 보내기", "Send the notes"), systemImage: "paperplane")
            .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
        Text(L("확인하고 승인하면 바로 보내요.", "Check it, approve, and it goes out."))
            .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute)

        Group {
            if editing {
                TextEditor(text: Binding(get: { summary ?? notes.summaryMarkdown }, set: { summary = $0 }))
                    .scrollContentBackground(.hidden)
                    .frame(minHeight: 140)
                    .accessibilityIdentifier("approve-send-summary")
            } else {
                Text(summary ?? notes.summaryMarkdown)
                    .lineLimit(6)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .arcaTypography(size: 14, lineHeight: 20)
        .padding(12)
        .background(ArcaTheme.bg, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(alignment: .topTrailing) {
            Button(editing ? L("완료", "Done") : L("고치기", "Edit")) { editing.toggle() }
                .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                .foregroundStyle(ArcaTheme.link)
                .padding(8)
        }

        Text(L("받는 사람", "To")).arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
            .foregroundStyle(ArcaTheme.dim)
        FlowChips(items: candidates, isOn: { !removed.contains($0.lowercased()) },
                  isOwner: { $0.caseInsensitiveCompare(Self.ownerEmail ?? "") == .orderedSame }) { email in
            let key = email.lowercased()
            if removed.contains(key) { removed.remove(key) } else { removed.insert(key) }
        }
        HStack(spacing: 8) {
            TextField(L("메일 주소 더하기", "Add an email"), text: $newEmail)
                .textInputAutocapitalization(.never).keyboardType(.emailAddress).autocorrectionDisabled()
                .onSubmit(addEmail)
            Button(L("더하기", "Add"), action: addEmail).disabled(!newEmail.contains("@"))
        }
        .arcaTypography(size: 14, lineHeight: 20)

        slackRow

        if let failure {
            Text(failure).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
        }

        Button(action: approve) {
            if sending { ProgressView().tint(.white) }
            else { Text(L("승인하고 보내기", "Approve and send")) }
        }
        .buttonStyle(.arcaPrimary)
        .disabled(sending || (recipients.isEmpty && trimmedChannel.isEmpty))
        .accessibilityIdentifier("approve-send-button")
    }

    @ViewBuilder private var slackRow: some View {
        switch slackConnected {
        case true?:
            HStack(spacing: 8) {
                Image("Brand-slack").resizable().scaledToFit().frame(width: 16, height: 16).accessibilityHidden(true)
                TextField(L("Slack 채널 (선택)", "Slack channel (optional)"), text: $slackChannel)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
            }
            .arcaTypography(size: 14, lineHeight: 20)
        case false?:
            Text(L("프로필 › 연결된 앱에서 Slack을 연결하면 채널에도 보낼 수 있어요.",
                   "Connect Slack in Profile › Connected apps to post to a channel too."))
                .arcaTypography(size: 12, lineHeight: 17).foregroundStyle(ArcaTheme.mute)
        case nil:
            EmptyView()
        }
    }

    private var trimmedChannel: String { slackChannel.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func addEmail() {
        let email = newEmail.trimmingCharacters(in: .whitespacesAndNewlines)
        guard email.contains("@") else { return }
        removed.remove(email.lowercased())
        added.append(email)
        newEmail = ""
    }

    // MARK: - After

    @ViewBuilder private func sentState(note: SessionNote, at date: Date) -> some View {
        Label(L("보냈어요", "Sent"), systemImage: "checkmark.circle.fill")
            .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
            .foregroundStyle(ArcaTheme.ink)
            .accessibilityIdentifier("approve-send-sent")
        let targets = [note.sharedTo, note.sharedSlackChannel.map { "Slack \($0)" }]
            .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ", ")
        Text(targets.isEmpty
             ? L("보내다 멈췄어요. 받은편지함을 확인해 주세요.", "Sending stopped midway. Check the inbox.")
             : targets)
            .arcaTypography(size: 14, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
        Text(date.formatted(.dateTime.month().day().hour().minute().locale(Locale(identifier: L("ko_KR", "en_US")))))
            .arcaTypography(size: 12, lineHeight: 17).foregroundStyle(ArcaTheme.mute)
    }

    // MARK: - Send

    private func approve() {
        guard let note else { return }
        failure = nil
        var outgoing = notes
        if let summary { outgoing.summaryMarkdown = summary }
        let email = ComposioEmailSender.fromArcaConfig()
        let channel = slackConnected == true ? trimmedChannel : ""
        guard email != nil || recipients.isEmpty else {
            failure = L("Gmail을 먼저 연결해 주세요.", "Connect Gmail first.")
            return
        }
        sending = true
        let title = session.title
        let date = session.createdAt
        Task { @MainActor in
            let outcome = await MeetingShare.approveAndSend(
                note: note, recipients: recipients, slackChannel: channel,
                email: { to in try await email!.sendSummaryWithReceipt(to: to, sessionTitle: title, notes: outgoing, date: date) },
                slack: { channel in
                    let data = try await AmbientOps.shared.execute(
                        "SLACK_SEND_MESSAGE", toolkit: "slack",
                        arguments: ["channel": channel, "text": MeetingShare.slackText(title: title, notes: outgoing)])
                    return (data["ts"] as? String) ?? ((data["response_data"] as? [String: Any])?["ts"] as? String)
                },
                persist: {
                    session.touch()
                    try? modelContext.save()
                })
            DebugTrace.log("meeting-share \(session.directoryName): \(note.sharedReceipts ?? "none")")
            sending = false
            if !outcome.failed.isEmpty {
                failure = outcome.sent.isEmpty
                    ? L("보내지 못했어요. ", "Couldn't send. ") + (outcome.failed.first?.error ?? "")
                    : L("\(outcome.failed.map(\.target).joined(separator: ", "))에는 못 보냈어요.",
                        "Couldn't reach \(outcome.failed.map(\.target).joined(separator: ", ")).")
            }
            if !outcome.sent.isEmpty {
                UINotificationFeedbackGenerator().notificationOccurred(.success)
                Task { await RelaySync.shared.syncNow() }
            }
        }
    }
}

/// Wrapping email chips; tap to leave someone out.
private struct FlowChips: View {
    let items: [String]
    let isOn: (String) -> Bool
    let isOwner: (String) -> Bool
    let toggle: (String) -> Void

    var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(items, id: \.self) { email in
                let on = isOn(email)
                Button { toggle(email) } label: {
                    HStack(spacing: 4) {
                        Image(systemName: on ? "checkmark" : "plus").font(.system(size: 11, weight: .semibold))
                        Text(isOwner(email) ? L("나 · \(email)", "Me · \(email)") : email).lineLimit(1)
                    }
                    .arcaTypography(size: 13, lineHeight: 18)
                    .padding(.horizontal, 10).frame(minHeight: 32)
                    .foregroundStyle(on ? ArcaTheme.ink : ArcaTheme.mute)
                    .background(on ? ArcaTheme.surface3 : ArcaTheme.bg, in: Capsule())
                    .overlay(Capsule().stroke(ArcaTheme.line))
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}

private struct FlowLayout: Layout {
    var spacing: CGFloat
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        var x: CGFloat = 0, y: CGFloat = 0, row: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width { x = 0; y += row + spacing; row = 0 }
            x += size.width + spacing; row = max(row, size.height)
        }
        return CGSize(width: proposal.width ?? x, height: y + row)
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX, y = bounds.minY, row: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(ProposedViewSize(width: bounds.width, height: nil))
            if x > bounds.minX, x + size.width > bounds.maxX { x = bounds.minX; y += row + spacing; row = 0 }
            view.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: min(size.width, bounds.width), height: nil))
            x += size.width + spacing; row = max(row, size.height)
        }
    }
}
#endif
