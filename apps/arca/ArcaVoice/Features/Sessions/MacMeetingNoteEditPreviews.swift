#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import ArcaVoiceKit

/// The meeting chat after ARCA changed the note: applied, undone, not found,
/// and Undo refused because the note changed again. Fictional text; the rows'
/// Undo does nothing here.
@MainActor
enum MacMeetingNoteEditPreviews {
    static func render(to directory: URL) {
        let oldLanguage = ArcaLanguage.shared.choice
        defer { ArcaLanguage.shared.set(oldLanguage) }
        for language in [ArcaLanguageChoice.english, .korean] {
            ArcaLanguage.shared.set(language)
            for state in ["applied", "undone", "not-found", "changed-since"] {
                for scheme in [ColorScheme.light, .dark] {
                    MacWindowPreviews.capture(thread(state: state), size: NSSize(width: 480, height: 360),
                        scheme: scheme, settleNativeLayout: true,
                        to: directory.appendingPathComponent(
                            "mac-meeting-chat-edit-\(state)-\(language == .korean ? "ko" : "en")-\(scheme == .light ? "light" : "dark").png"))
                }
            }
        }
    }

    private static func thread(state: String) -> some View {
        let rename = [MeetingNoteEdit.Replacement(find: "Fictional Yunseong", replace: "Fictional Taeyang", all: true)]
        let note = MeetingNoteSnapshot(summaryMarkdown: "Fictional summary.", decisionsJSON: nil, actionItemsJSON: nil)
        let counts = MeetingNoteEdit.Counts(summary: 2, decisions: 1)
        let receipt: MeetingNoteEditReceipt
        let reply: String
        var canUndo = false
        switch state {
        case "undone":
            receipt = MeetingNoteEditReceipt(replacements: rename, state: .undone(counts))
            reply = L("요약 2곳과 결정 1곳의 이름을 고쳤어요. 새 이름은 Fictional Taeyang 님이에요.",
                      "Changed the name to Fictional Taeyang in 2 places in the summary and 1 decision.")
        case "not-found":
            let missing = [MeetingNoteEdit.Replacement(find: "Fictional Minji", replace: "Fictional Mina", all: true)]
            receipt = MeetingNoteEditReceipt(replacements: missing,
                                             state: .refused(.notFound(find: "Fictional Minji", assigneeMatches: 0)))
            reply = L("노트에는 그 이름이 없어서 아무것도 바꾸지 않았어요. 받아쓰기는 들은 그대로 두어요.",
                      "That name isn't in the note, so nothing changed. The transcript stays as recorded.")
        default:
            receipt = MeetingNoteEditReceipt(replacements: rename, state: .applied(counts), before: note, after: note)
            canUndo = state == "applied"
            reply = L("요약 2곳과 결정 1곳의 이름을 고쳤어요. 새 이름은 Fictional Taeyang 님이에요.",
                      "Changed the name to Fictional Taeyang in 2 places in the summary and 1 decision.")
        }
        let user = ChatMessage(role: .user, parts: [.text(L("Fictional Yunseong 아니고 Fictional Taeyang 맞아요",
                                                           "It is not Fictional Yunseong, it is Fictional Taeyang"))])
        let pill: ChatMessage.Part
        if case .refused(let refusal) = receipt.state {
            pill = .tool(MeetingNoteEditTool.name, summary: MeetingNoteEditTool.refusalSummary(refusal), status: .failed)
        } else {
            pill = .tool(MeetingNoteEditTool.name, summary: L("노트 3곳을 고쳤어요", "Changed 3 places in the note"), status: .done)
        }
        let assistant = ChatMessage(role: .assistant, parts: [pill, .text(reply)])
        var rows: [ChatMessage] = [user, assistant]
        if state == "undone" {
            rows.append(ChatMessage(role: .assistant, parts: [.text(L(
                "노트를 고치기 전으로 되돌렸어요. (Fictional Yunseong → Fictional Taeyang)",
                "Put the note back as it was before that change. (Fictional Yunseong → Fictional Taeyang)"))]))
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
