#if os(iOS)
import ArcaVoiceKit
import SwiftUI

/// "맥" / "맥 연결 안 됨" under the chat header: which Arca this chat is, and whether it hears you.
struct PhoneMacStatusChip: View {
    let state: PhoneMacLink.State
    /// The open thread's title; the main chat shows none.
    var title: String? = nil

    var body: some View {
        HStack(spacing: 5) {
            Circle().fill(state == .online ? ArcaTheme.live : ArcaTheme.mute).frame(width: 6, height: 6)
            Text(label).font(.caption2.weight(.medium)).lineLimit(1).fixedSize()
            if let title, !title.isEmpty {
                Text("· " + Self.clip(title)).font(.caption2.weight(.medium)).lineLimit(1)
            }
        }
        .frame(maxWidth: 240)
        .fixedSize()
        .foregroundStyle(state == .online ? ArcaTheme.dim : ArcaTheme.mute)
        .padding(.horizontal, 8).padding(.vertical, 4)
        .background(ArcaTheme.surface, in: Capsule())
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("mac-status")
    }

    /// Keeps the chip under the header: at most 18 characters of the title.
    static func clip(_ title: String) -> String {
        title.count > 18 ? String(title.prefix(17)) + "…" : title
    }

    private var label: String {
        switch state {
        case .online: L("맥", "Mac")
        case .connecting: L("맥 연결 중", "Connecting")
        case .offline, .noMac: L("맥 연결 안 됨", "Mac not connected")
        }
    }
}

/// The strip at the top of a Mac thread while the Mac cannot be reached.
struct PhoneMacOfflineBanner: View {
    let lastSeen: Date?
    let queued: Int

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "moon.zzz").font(.system(size: 15, weight: .medium)).foregroundStyle(ArcaTheme.o1)
                .frame(width: 20).padding(.top, 1)
            VStack(alignment: .leading, spacing: 2) {
                Text(L("맥 연결 안 됨", "Your Mac isn't connected"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                Text(detail).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(14)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("mac-offline")
    }

    private var detail: String {
        let seen = lastSeen.map { L("마지막 연결 \(PhoneCard.ago(from: $0)) 전. ", "Last seen \(PhoneCard.ago(from: $0)) ago. ") } ?? ""
        return seen + (queued > 0
            ? L("보낸 메시지 \(queued)개는 맥이 켜지면 이어서 할게요.", "\(queued) message\(queued == 1 ? "" : "s") will go when your Mac is back.")
            : L("지금 보내는 메시지는 맥이 켜지면 이어서 할게요.", "Anything you send now goes when your Mac is back."))
    }
}

/// A message waiting in the outbox: the user's bubble, with a quiet line saying when it goes.
struct PhoneOutboxBubble: View {
    let text: String
    let online: Bool

    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            ArcaTextBubble(isUser: true) { Text(text) }
                .opacity(0.72)
            Label(online ? L("보내는 중", "Sending") : L("맥이 켜지면 이어서 할게요", "Sends when your Mac is back"),
                  systemImage: online ? "arrow.up.circle" : "clock")
                .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                .foregroundStyle(ArcaTheme.mute)
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("outbox-item")
    }
}

/// An approval the Mac waits on, answered from the phone with the options the Mac offered.
struct PhoneApprovalCard: View {
    let card: RelayApproval
    let online: Bool
    var failed = false
    /// Shown in the Actions list, where the card names its thread.
    var showsThread = false
    let decide: (String) -> Void
    @Environment(\.colorScheme) private var scheme

    private var amber: Color { scheme == .dark ? Color(hex: 0xF0B84A) : Color(hex: 0xA86F00) }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Circle().fill(amber).frame(width: 7, height: 7)
                Text(L("승인 필요", "Needs approval")).arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                    .foregroundStyle(amber)
                if let app = card.appName, !app.isEmpty {
                    Text("· " + app).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            if showsThread, let title = card.threadTitle ?? card.parentTitle {
                Text(title).arcaTypography(size: 13, lineHeight: 18, weight: .medium).foregroundStyle(ArcaTheme.dim).lineLimit(1)
            }
            Text(markdown(card.headline))
                .arcaTypography(size: 16, lineHeight: 22, weight: .medium)
                .fixedSize(horizontal: false, vertical: true)
            if let reason = card.reason, !reason.isEmpty, reason != card.headline {
                Text(reason).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                    .fixedSize(horizontal: false, vertical: true)
            }
            ForEach(card.choices.compactMap(\.warning).filter { !$0.isEmpty }, id: \.self) { warning in
                Label(warning, systemImage: "exclamationmark.triangle")
                    .arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.rec)
            }
            buttons
            if !online {
                Text(L("맥이 연결되면 승인할 수 있어요", "You can answer once your Mac is connected"))
                    .arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
            } else if failed {
                Text(L("답을 보내지 못했어요. 다시 눌러 주세요.", "Couldn't send your answer. Try again."))
                    .arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.rec)
            }
        }
        .padding(16)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
        .overlay(alignment: .leading) {
            Capsule().fill(Color(hex: 0xE8A317)).frame(width: 3).padding(.vertical, 16)
        }
        .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("approval-card")
    }

    private var buttons: some View {
        let choices = card.choices
        let primary = choices.first { !RelayApproval.isDecline($0.decision) }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { ForEach(choices, id: \.decision) { button($0, primary: $0 == primary) } }
            VStack(alignment: .leading, spacing: 8) { ForEach(choices, id: \.decision) { button($0, primary: $0 == primary) } }
        }
        .disabled(!online)
    }

    private func button(_ option: RelayApproval.Option, primary: Bool) -> some View {
        Button {
            UIImpactFeedbackGenerator(style: primary ? .medium : .light).impactOccurred()
            decide(option.decision)
        } label: {
            Text(RelayApproval.label(option))
                .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                .lineLimit(1)
                .padding(.horizontal, 16).frame(minHeight: 40)
                .foregroundStyle(primary ? ArcaTheme.primaryGlyph : (RelayApproval.isDecline(option.decision) ? ArcaTheme.rec : ArcaTheme.ink))
                .background(primary ? ArcaTheme.primaryButton : ArcaTheme.surface2, in: Capsule())
                .overlay { if !primary { Capsule().strokeBorder(ArcaTheme.line2, lineWidth: 1) } }
        }
        .buttonStyle(.arcaPress)
        .opacity(online ? 1 : 0.45)
    }

    private func markdown(_ text: String) -> AttributedString {
        (try? AttributedString(markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(text)
    }
}

/// Actions tab: approvals waiting on the Mac, answerable here.
struct PhoneMacApprovalsSection: View {
    @State private var link = PhoneMacLink.shared

    var body: some View {
        if !link.inbox.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Image(systemName: "desktopcomputer").font(.system(size: 14, weight: .medium))
                    Text(L("맥에서 기다리는 승인", "Waiting on you on your Mac"))
                        .arcaTypography(size: 17, lineHeight: 22, weight: .semibold)
                    Spacer(minLength: 0)
                }
                ForEach(link.inbox, id: \.self) { card in
                    PhoneApprovalCard(card: card, online: link.state == .online, failed: link.failedApproval == card.id, showsThread: true) { decision in
                        Task { await link.approveOnce(card, decision: decision) }
                    }
                }
            }
            .frame(maxWidth: 408, alignment: .leading)
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity)
            .accessibilityIdentifier("actions.mac-approvals")
        }
    }
}
#endif
