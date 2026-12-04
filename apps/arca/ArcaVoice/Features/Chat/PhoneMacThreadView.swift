#if os(iOS)
import ArcaVoiceKit
import SwiftUI

/// The Mac thread open in Chat: its messages, the approvals and questions it waits on, and what the
/// phone still has to send. Offline it keeps the last messages it saw, under a clear banner.
struct PhoneMacThreadView: View {
    let link: PhoneMacLink
    let headerClearance: CGFloat

    private var online: Bool { link.state == .online }
    private var queued: [PhoneOutbox.Item] {
        link.drafting ? link.outbox.items.filter { $0.thread == nil } : link.outbox.box.waiting(in: link.openThread?.id)
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                if link.state == .offline || link.state == .noMac {
                    PhoneMacOfflineBanner(lastSeen: link.lastSeen, queued: link.outbox.items.count)
                }
                if link.messages.isEmpty && queued.isEmpty {
                    empty
                }
                ForEach(link.messages) { message in
                    VStack(alignment: message.role == "user" ? .trailing : .leading, spacing: 6) {
                        ChatBubbleView(message: Self.bubble(message), compact: true, showFace: false)
                        if let changed = message.changedFiles, changed.count > 0 { PhoneChangedFilesRow(changed: changed) }
                        if let work = message.workSteps, work.count > 0 { PhoneWorkStepsRow(work: work) }
                    }
                    .frame(maxWidth: .infinity, alignment: message.role == "user" ? .trailing : .leading)
                }
                if link.streaming && link.messages.last?.role != "assistant" {
                    HStack(spacing: 8) {
                        DotLoader(size: 14, color: ArcaTheme.ember)
                        Text(L("맥에서 작업 중…", "Working on your Mac…"))
                            .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
                    }
                }
                ForEach(link.approvals) { card in
                    PhoneApprovalCard(card: card, online: online, failed: link.failedApproval == card.id) { decision in
                        link.approve(card, decision: decision)
                    }
                }
                ForEach(link.questions) { item in
                    PhoneQuestionCard(item: item, busy: !online || link.answering.values.contains(item.id),
                                      failed: link.failedAnswers.contains(item.id)) { values in
                        link.answer(item.id, values: values)
                    }
                }
                ForEach(queued) { item in
                    PhoneOutboxBubble(text: item.text, online: online)
                }
                Color.clear.frame(height: 1).id("bottom")
            }
            .frame(maxWidth: 408, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.top, headerClearance)
            .frame(maxWidth: .infinity)
        }
        .defaultScrollAnchor(.bottom)
        .scrollDismissesKeyboard(.interactively)
        .animation(.spring(response: 0.32, dampingFraction: 0.86), value: link.approvals)
        .animation(.easeOut(duration: 0.2), value: queued.count)
    }

    private var empty: some View {
        VStack(spacing: 12) {
            Image("ArcaCurrentCharacter").resizable().scaledToFit().frame(width: 132, height: 132)
            Text(link.drafting ? L("맥에서 새 대화를 시작해요", "Start a new chat on your Mac")
                               : L("맥의 Arca와 이어서 이야기해요", "Pick up with Arca on your Mac"))
                .arcaText(.title2).foregroundStyle(ArcaTheme.ink)
                .multilineTextAlignment(.center)
            if !online {
                Text(L("지금 보내면 맥이 켜질 때 바로 이어서 할게요", "Send now and Arca picks it up when your Mac is on"))
                    .arcaTypography(size: 14, lineHeight: 20).foregroundStyle(ArcaTheme.mute)
                    .multilineTextAlignment(.center)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.top, 48)
    }

    /// The Mac message in the phone's own bubble, so both chats read the same.
    static func bubble(_ m: RelayMessage) -> ChatMessage {
        var text = m.text
        let images = m.attachments?.filter { $0.type == "image" }.count ?? 0
        let files = (m.attachments?.count ?? 0) - images
        if images + files > 0 {
            let parts = [images > 0 ? L("이미지 \(images)장", "\(images) image\(images == 1 ? "" : "s")") : nil,
                         files > 0 ? L("파일 \(files)개", "\(files) file\(files == 1 ? "" : "s")") : nil].compactMap { $0 }
            text += (text.isEmpty ? "" : "\n\n") + "📎 " + parts.joined(separator: " · ")
        }
        return ChatMessage(id: stableID(m.id), role: m.role == "user" ? .user : .assistant, parts: [.text(text)])
    }

    /// The same Mac message id always maps to the same bubble id.
    static func stableID(_ id: String) -> UUID {
        if let uuid = UUID(uuidString: id) { return uuid }
        var a: UInt64 = 0xcbf29ce484222325, b: UInt64 = 0x84222325cbf29ce4
        for byte in id.utf8 { a = (a ^ UInt64(byte)) &* 0x100000001b3; b = (b ^ UInt64(byte)) &* 0x100000001b3 &+ 7 }
        let bytes = withUnsafeBytes(of: a.bigEndian) { Array($0) } + withUnsafeBytes(of: b.bigEndian) { Array($0) }
        return UUID(uuid: (bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
                           bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]))
    }
}
#endif
