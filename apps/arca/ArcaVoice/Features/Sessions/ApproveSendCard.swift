import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// The one way meeting notes leave the app, on iPhone and Mac: the approve
/// card, the recipients sheet and the Mac's "send to me" all call this, so
/// they share one claim, one ledger and one relay check (`MeetingShare`).
@MainActor
enum MeetingShareSend {
    private static var activeShares: Set<String> = []

    /// Recover old local recordings only when local assets exist and neither relay has
    /// evidence of a remote copy. New and downloaded rows have explicit provenance.
    static func canShareHere(_ session: RecordingSession) -> Bool {
        #if os(iOS)
        if MeetingLibrarySync.hasUnsupportedSharePeer(for: session.directoryName) { return false }
        #endif
        if let local = session.locallyAuthoredForSharing { return local }
        guard [.voiceMemo, .watchMemo, .imported, .macMeeting].contains(session.source),
              SyncRecordingID.isValid(session.directoryName),
              !session.audioAssets.isEmpty else { return false }
        let uid = session.directoryName
        #if os(iOS)
        // An Electron meeting is projected as macMeeting but was not recorded by this phone.
        guard session.source != .macMeeting else { return false }
        #endif
        let library = AccountDefaults.key("meetingLibrary.v1.")
        let github = AccountDefaults.key("relaySessionShas.v2.")
        let checkpointUID = UUID(uuidString: uid)?.uuidString ?? uid
        let filename = uid + ".json"
        for (key, raw) in UserDefaults.standard.dictionaryRepresentation() {
            if key.hasPrefix(library), key.hasSuffix("." + checkpointUID) { return false }
            if key.hasPrefix(github), let shas = raw as? [String: String], shas[filename] != nil { return false }
        }
        return session.audioAssets.contains { asset in
            asset.relativePath.hasPrefix(uid + "/") &&
                FileManager.default.fileExists(atPath: SessionPaths.resolve(relativePath: asset.relativePath).path)
        }
    }

    static var useRecordingDevice: String {
        L("이 회의를 녹음한 기기에서 승인하고 보내 주세요.",
          "Approve and send on the device that recorded this meeting.")
    }

    static func canResendHere(_ session: RecordingSession) -> Bool {
        guard canShareHere(session), let note = session.note, let at = note.sharedAt else { return false }
        return !note.sharedNeedsReconciliation && note.locallyClaimedForSharingAt == at
    }

    /// The user's own address: preselected, and where "send to me" goes.
    static var ownerEmail: String? {
        [AccountDefaults.string("summaryEmailRecipient"), AccountDefaults.string("cloudAccountEmail")]
            .compactMap { $0.flatMap(MeetingShare.cleanAddress) }
            .first
    }

    static func approve(session: RecordingSession, notes: MeetingNotes, recipients: [String],
                        slackChannel: String?, context: ModelContext) async -> MeetingShare.Outcome {
        guard canShareHere(session) else { return .blocked(useRecordingDevice) }
        let shareID = AccountDefaults.key("meetingShare." + session.directoryName)
        guard activeShares.insert(shareID).inserted else { return .blocked(L("공유 중이에요.", "Sharing is already in progress.")) }
        defer { activeShares.remove(shareID) }
        let mail = ComposioEmailSender.fromArcaConfig()
        if mail == nil, !recipients.isEmpty {
            return .blocked(ComposioEmailSender.EmailError.gmailNotConnected.localizedDescription)
        }
        // An explicit approval on a proven legacy original retains that provenance even
        // after this meeting acquires a supported peer's sync checkpoint.
        if session.locallyAuthoredForSharing == nil { session.locallyAuthoredForSharing = true }
        let note = noteFor(session)
        let title = session.title
        let date = session.createdAt
        let pdf = recipients.isEmpty ? nil
            : MeetingNoteExport.pdfFile(for: session, approvedSummary: notes.summaryMarkdown)
        defer {
            if let pdf { try? FileManager.default.removeItem(at: pdf.deletingLastPathComponent()) }
        }
        let channel = slackChannel?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let outcome = await MeetingShare.approveAndSend(
            note: note,
            key: MeetingShare.idempotencyKey(uid: session.directoryName, title: title, notes: notes),
            recipients: recipients, slackChannel: channel,
            email: { to in
                guard let mail else { throw MeetingShare.SendRefused(L("Gmail이 연결돼 있지 않아요.", "Gmail isn't connected.")) }
                guard let pdf else { throw MeetingShare.SendRefused(L("PDF를 만들지 못했어요.", "Couldn’t create the PDF.")) }
                return try await mail.sendSummaryWithReceipt(to: to, sessionTitle: title, notes: notes, date: date,
                                                             attachment: .init(fileURL: pdf))
            },
            slack: channel.isEmpty ? nil : { channel in try await postSlack(channel, title: title, notes: notes) },
            relay: RelaySync.shared.shareGate(for: session),
            persist: { session.touch(); try context.save() })
        finish(outcome)
        return outcome
    }

    /// One target again, only on the user's word; `unknown` needs the
    /// duplicate warning acknowledged first.
    static func resend(session: RecordingSession, notes: MeetingNotes, target: String,
                       acceptDuplicateRisk: Bool, context: ModelContext) async -> MeetingShare.Outcome {
        guard canResendHere(session), let note = session.note else { return .blocked(useRecordingDevice) }
        let shareID = AccountDefaults.key("meetingShare." + session.directoryName)
        guard activeShares.insert(shareID).inserted else { return .blocked(L("공유 중이에요.", "Sharing is already in progress.")) }
        defer { activeShares.remove(shareID) }
        let mail = ComposioEmailSender.fromArcaConfig()
        let title = session.title
        let date = session.createdAt
        let pdf = mail == nil ? nil
            : MeetingNoteExport.pdfFile(for: session, approvedSummary: notes.summaryMarkdown)
        defer {
            if let pdf { try? FileManager.default.removeItem(at: pdf.deletingLastPathComponent()) }
        }
        let outcome = await MeetingShare.resend(
            note: note, target: target, acceptDuplicateRisk: acceptDuplicateRisk,
            email: { to in
                guard let mail else { throw MeetingShare.SendRefused(L("Gmail을 먼저 연결해 주세요.", "Connect Gmail first.")) }
                guard let pdf else { throw MeetingShare.SendRefused(L("PDF를 만들지 못했어요.", "Couldn’t create the PDF.")) }
                return try await mail.sendSummaryWithReceipt(to: to, sessionTitle: title, notes: notes, date: date,
                                                             attachment: .init(fileURL: pdf))
            },
            slack: { channel in try await postSlack(channel, title: title, notes: notes) },
            persist: { session.touch(); try context.save() })
        finish(outcome)
        return outcome
    }

    private static func noteFor(_ session: RecordingSession) -> SessionNote {
        if let note = session.note { return note }
        let note = SessionNote()
        session.note = note
        return note
    }

    private static func postSlack(_ channel: String, title: String, notes: MeetingNotes) async throws -> String? {
        let data = try await AmbientOps.shared.execute(
            "SLACK_SEND_MESSAGE", toolkit: "slack",
            arguments: ["channel": channel, "text": MeetingShare.slackText(title: title, notes: notes)])
        return (data["ts"] as? String) ?? ((data["response_data"] as? [String: Any])?["ts"] as? String)
    }

    private static func finish(_ outcome: MeetingShare.Outcome) {
        if !outcome.receipts.isEmpty || outcome.alreadySent { RelaySync.shared.scheduleSync(after: 0.5) }
    }
}

#if os(iOS)
/// "승인하고 보내기": the summary that will go out (editable), who gets it,
/// optionally a Slack channel, and one button. Nothing leaves before the tap;
/// once sent the card shows what went where, on every device.
struct ApproveSendCard: View {
    let session: RecordingSession
    let notes: MeetingNotes
    /// Addresses known from the meeting (speakers remembered by name, planned
    /// participants, calendar invitees). Offered, never checked for you.
    let suggestedEmails: [String]

    @Environment(\.modelContext) private var modelContext
    @State private var summary: String?
    /// Chips flipped away from their default (checked ⇄ unchecked).
    @State private var flipped: Set<String> = []
    @State private var added: [String] = []
    @State private var newEmail = ""
    @State private var slackChannel = ""
    @State private var slackConnected: Bool?
    @State private var sending = false
    @State private var failure: String?
    @State private var editing = false
    @State private var confirmResend: String?

    private var candidates: [MeetingShare.Candidate] {
        MeetingShare.recipientCandidates(owner: MeetingShareSend.ownerEmail, confirmed: added, suggested: suggestedEmails)
    }
    private func isOn(_ candidate: MeetingShare.Candidate) -> Bool {
        candidate.preselected != flipped.contains(candidate.id)
    }
    private var recipients: [String] { candidates.filter(isOn).map(\.email) }
    private var note: SessionNote? { session.note }

    var body: some View {
        ArcaInfoCard(maxWidth: .infinity) {
            if let note, let sentAt = MeetingShare.sentDate(of: note), !sending {
                sentState(note: note, at: sentAt)
            } else if MeetingShareSend.canShareHere(session) {
                approveState
            } else {
                Text(MeetingLibrarySync.hasUnsupportedSharePeer(for: session.directoryName)
                     ? L("페어링한 Mac을 업데이트하고 동기화한 뒤 공유해 주세요.",
                         "Update and sync the paired Mac before sharing this meeting.")
                     : MeetingShareSend.useRecordingDevice)
                    .arcaTypography(size: 14, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
            }
        }
        .task {
            #if DEBUG && targetEnvironment(simulator)
            if UserDefaults.standard.bool(forKey: "arcaShareFixtureSlack") { slackConnected = true; return }
            #endif
            guard !SidebarFixtureMode.isActive, MeetingShareSend.canShareHere(session) else {
                slackConnected = false
                return
            }
            slackConnected = await AmbientOps.shared.hasAccount("slack")
        }
        .confirmationDialog(
            L("이미 받았을 수도 있어요", "They may already have it"),
            isPresented: Binding(get: { confirmResend != nil }, set: { if !$0 { confirmResend = nil } }),
            titleVisibility: .visible
        ) {
            Button(L("그래도 다시 보내기", "Send again anyway"), role: .destructive) {
                if let target = confirmResend { resend(target, acceptDuplicateRisk: true) }
            }
            Button(L("취소", "Cancel"), role: .cancel) {}
        } message: {
            Text(L("보내는 중에 연결이 끊겨서 갔는지 알 수 없어요. 받은편지함을 먼저 확인해 보세요. 다시 보내면 두 번 갈 수 있어요.",
                   "The connection dropped mid-send, so we can't tell if it arrived. Check the inbox first. Sending again may deliver it twice."))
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
        FlowChips(items: candidates, isOn: isOn) { candidate in
            if flipped.contains(candidate.id) { flipped.remove(candidate.id) } else { flipped.insert(candidate.id) }
        }
        if candidates.contains(where: { $0.source == .suggested }) {
            Text(L("회의에서 찾은 주소는 눌러서 골라야 보내요.", "Tap a suggested address to include it."))
                .arcaTypography(size: 12, lineHeight: 17).foregroundStyle(ArcaTheme.mute)
        }
        HStack(spacing: 8) {
            TextField(L("메일 주소 더하기", "Add an email"), text: $newEmail)
                .textInputAutocapitalization(.never).keyboardType(.emailAddress).autocorrectionDisabled()
                .onSubmit(addEmail)
            Button(L("더하기", "Add"), action: addEmail).disabled(MeetingShare.cleanAddress(newEmail) == nil)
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
            Text(L("설정 › 연결된 앱에서 Slack을 연결하면 채널에도 보낼 수 있어요.",
                   "Connect Slack in Settings › Connected apps to post to a channel too."))
                .arcaTypography(size: 12, lineHeight: 17).foregroundStyle(ArcaTheme.mute)
        case nil:
            EmptyView()
        }
    }

    private var trimmedChannel: String { slackChannel.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func addEmail() {
        guard let email = MeetingShare.cleanAddress(newEmail.trimmingCharacters(in: .whitespacesAndNewlines)) else {
            failure = L("메일 주소를 하나만, 정확하게 넣어 주세요.", "Enter one valid email address.")
            return
        }
        failure = nil
        flipped.remove(email.lowercased())
        added.append(email)
        newEmail = ""
    }

    // MARK: - After

    @ViewBuilder private func sentState(note: SessionNote, at date: Date) -> some View {
        let ledger = MeetingShare.Ledger.decode(note.sharedReceipts)
        let claimed = ledger?.targets.contains { $0.state == .pending } ?? false
        let needsCheck = note.sharedNeedsReconciliation || (ledger?.targets.contains { $0.state == .unknown }
            ?? (note.sharedAt != nil && note.sharedTo == nil && note.sharedSlackChannel == nil))
        let anyFailed = ledger?.targets.contains { $0.state == .failed } ?? false
        let anySent = ledger?.targets.contains { $0.state == .sent } ?? false
        Label(needsCheck ? (anySent ? L("일부만 보냈어요. 확인이 필요해요", "Partly sent. Needs a check")
                                    : L("확인이 필요해요", "Needs a check"))
              : anyFailed ? (anySent ? L("일부만 보냈어요", "Partly sent") : L("보내지 못했어요", "Not sent"))
                          : claimed ? L("공유를 시작했어요", "Sharing started") : L("보냈어요", "Sent"),
              systemImage: needsCheck || anyFailed || claimed ? "exclamationmark.circle.fill" : "checkmark.circle.fill")
            .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
            .foregroundStyle(needsCheck || anyFailed || claimed ? ArcaTheme.o1 : ArcaTheme.ink)
            .accessibilityIdentifier("approve-send-sent")
        if let ledger {
            ForEach(ledger.targets, id: \.address) { target in targetRow(target) }
        } else if note.sharedAt == nil {
            // Older builds mailed the owner automatically.
            Text(L("내 메일로 보냈어요.", "Sent to your inbox."))
                .arcaTypography(size: 14, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
        } else {
            let targets = [note.sharedTo, note.sharedSlackChannel.map { "Slack \($0)" }]
                .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ", ")
            Text(targets.isEmpty
                 ? L("보내다 멈췄어요. 받은편지함을 확인해 주세요.", "Sending stopped midway. Check the inbox.")
                 : targets)
                .arcaTypography(size: 14, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
        }
        if let failure {
            Text(failure).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
        }
        Text(date.formatted(.dateTime.month().day().hour().minute().locale(Locale(identifier: L("ko_KR", "en_US")))))
            .arcaTypography(size: 12, lineHeight: 17).foregroundStyle(ArcaTheme.mute)
    }

    @ViewBuilder private func targetRow(_ target: MeetingShare.Ledger.Target) -> some View {
        let label = target.kind == .slack ? "Slack \(target.address)" : target.address
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            switch target.state {
            case .sent:
                Image(systemName: "checkmark").foregroundStyle(ArcaTheme.ink)
                Text(label).foregroundStyle(ArcaTheme.dim)
            case .failed:
                Image(systemName: "xmark").foregroundStyle(ArcaTheme.o1)
                Text(label + L(" · 못 보냈어요", " · not sent")).foregroundStyle(ArcaTheme.dim)
                Spacer(minLength: 4)
                if MeetingShareSend.canResendHere(session) {
                    Button(L("다시 보내기", "Send again")) { resend(target.address, acceptDuplicateRisk: false) }
                        .foregroundStyle(ArcaTheme.link).disabled(sending)
                }
            case .unknown, .pending:
                Image(systemName: "questionmark").foregroundStyle(ArcaTheme.o1)
                Text(label + L(" · 확인 필요", " · needs a check")).foregroundStyle(ArcaTheme.dim)
                Spacer(minLength: 4)
                if MeetingShareSend.canResendHere(session) {
                    Button(L("다시 보내기", "Send again")) { confirmResend = target.address }
                        .foregroundStyle(ArcaTheme.link).disabled(sending)
                }
            }
        }
        .arcaTypography(size: 14, lineHeight: 20)
        .lineLimit(1)
    }

    // MARK: - Send

    private func approve() {
        failure = nil
        var outgoing = notes
        if let summary { outgoing.summaryMarkdown = summary }
        let channel = slackConnected == true ? trimmedChannel : ""
        let to = recipients
        sending = true
        Task { @MainActor in
            let outcome = await MeetingShareSend.approve(
                session: session, notes: outgoing, recipients: to, slackChannel: channel, context: modelContext)
            sending = false
            if let blocked = outcome.blocked {
                failure = blocked
            } else if let saveError = outcome.saveError {
                failure = saveError
            } else if outcome.sent.isEmpty, outcome.unknown.isEmpty, let first = outcome.failed.first {
                failure = L("보내지 못했어요. ", "Couldn't send. ") + (first.error ?? "")
            }
            if !outcome.sent.isEmpty { UINotificationFeedbackGenerator().notificationOccurred(.success) }
        }
    }

    private func resend(_ target: String, acceptDuplicateRisk: Bool) {
        failure = nil
        sending = true
        Task { @MainActor in
            let outcome = await MeetingShareSend.resend(
                session: session, notes: notes, target: target,
                acceptDuplicateRisk: acceptDuplicateRisk, context: modelContext)
            sending = false
            failure = outcome.blocked ?? outcome.saveError
                ?? outcome.receipts.first(where: { !$0.ok }).map { L("다시 보내지 못했어요. ", "Couldn't send again. ") + ($0.error ?? "") }
        }
    }
}

/// Wrapping email chips; tap to include or leave someone out.
private struct FlowChips: View {
    let items: [MeetingShare.Candidate]
    let isOn: (MeetingShare.Candidate) -> Bool
    let toggle: (MeetingShare.Candidate) -> Void

    var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(items) { candidate in
                let on = isOn(candidate)
                Button { toggle(candidate) } label: {
                    HStack(spacing: 4) {
                        Image(systemName: on ? "checkmark" : "plus").font(.system(size: 11, weight: .semibold))
                        Text(candidate.source == .owner ? L("나 · \(candidate.email)", "Me · \(candidate.email)")
                             : candidate.email).lineLimit(1)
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
