#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import ArcaVoiceKit

/// The meeting chat after ARCA changed the note: applied (a replaced, an
/// inserted and a deleted line), undone, refused because a line tag did not
/// match, and Undo refused because the note changed again. Fictional text; the rows'
/// Undo does nothing here.
@MainActor
enum MacMeetingNoteEditPreviews {
    static func render(to directory: URL) {
        let oldLanguage = ArcaLanguage.shared.choice
        defer { ArcaLanguage.shared.set(oldLanguage) }
        for language in [ArcaLanguageChoice.english, .korean] {
            ArcaLanguage.shared.set(language)
            for state in ["applied", "undone", "tag-mismatch", "changed-since"] {
                for scheme in [ColorScheme.light, .dark] {
                    MacWindowPreviews.capture(thread(state: state), size: NSSize(width: 480, height: 440),
                        scheme: scheme, settleNativeLayout: true,
                        to: directory.appendingPathComponent(
                            "mac-meeting-chat-edit-\(state)-\(language == .korean ? "ko" : "en")-\(scheme == .light ? "light" : "dark").png"))
                }
            }
        }
    }

    private static func thread(state: String) -> some View {
        let changes = MeetingNoteEdit.Changes(lines: [
            .init(section: .summary,
                  before: "The recap, the deck and the budget note all go to Fictional Yunseong this week.",
                  after: "The recap, the deck and the budget note all go to Fictional Taeyang this week."),
            .init(section: .summary, before: nil, after: L("예산은 다음 주에 정해요", "The budget is set next week.")),
            .init(section: .summary, before: L("Fictional Yunseong 님이 날짜를 정해요", "Fictional Yunseong picks the date."), after: nil),
            .init(section: .decisions, before: "Fictional Yunseong owns the date.", after: "Fictional Taeyang owns the date."),
            .init(section: .actionItems, before: "Send the weekly deck", after: "Send the weekly deck to Taeyang"),
        ])
        let note = MeetingNoteSnapshot(summaryMarkdown: "Fictional summary.", decisionsJSON: nil, actionItemsJSON: nil)
        let receipt: MeetingNoteEditReceipt
        let reply: String
        var canUndo = false
        switch state {
        case "undone":
            receipt = MeetingNoteEditReceipt(state: .undone(changes))
            reply = L("이름을 Fictional Taeyang 님으로 고치고, 예산 줄을 넣고, 날짜 줄을 지웠어요.",
                      "Changed the name to Fictional Taeyang, added the budget line and removed the date line.")
        case "tag-mismatch":
            receipt = MeetingNoteEditReceipt(state: .refused(.tagMismatch(message: "")))
            reply = L("노트가 그사이 바뀌어서 아무것도 바꾸지 않았어요. 다시 말씀해 주시면 지금 노트에 맞춰 고칠게요.",
                      "The note changed in the meantime, so nothing changed. Ask again and I'll fix the current note.")
        default:
            receipt = MeetingNoteEditReceipt(state: .applied(changes), before: note, after: note)
            canUndo = state == "applied"
            reply = L("이름을 Fictional Taeyang 님으로 고치고, 예산 줄을 넣고, 날짜 줄을 지웠어요.",
                      "Changed the name to Fictional Taeyang, added the budget line and removed the date line.")
        }
        let user = ChatMessage(role: .user, parts: [.text(L("Fictional Yunseong 아니고 Fictional Taeyang 맞아요",
                                                           "It is not Fictional Yunseong, it is Fictional Taeyang"))])
        let pill: ChatMessage.Part
        if case .refused(let refusal) = receipt.state {
            pill = .tool(MeetingNoteEditTool.name, summary: MeetingNoteEditTool.refusalSummary(refusal), status: .failed)
        } else {
            pill = .tool(MeetingNoteEditTool.name, summary: L("노트 5줄을 고쳤어요", "Changed 5 lines in the note"), status: .done)
        }
        let assistant = ChatMessage(role: .assistant, parts: [pill, .text(reply)])
        var rows: [ChatMessage] = [user, assistant]
        if state == "undone" {
            rows.append(ChatMessage(role: .assistant, parts: [.text(L(
                "노트를 고치기 전으로 되돌렸어요. (\(MeetingNoteEditTool.lineCounts(changes)))",
                "Put the note back as it was before that change. (\(MeetingNoteEditTool.lineCounts(changes)))"))]))
        }
        return VStack(alignment: .leading, spacing: 10) {
            ChatBubbleView(message: rows[0], compact: true, showFace: false)
            ChatBubbleView(message: rows[1], compact: true, showFace: false)
            MeetingNoteEditRow(receipt: receipt, canUndo: canUndo, onUndo: {})
            if rows.count > 2 {
                ChatBubbleView(message: rows[2], compact: true, showFace: false)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
    }
}
#endif
