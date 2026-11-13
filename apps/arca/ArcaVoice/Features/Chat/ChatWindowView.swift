#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

/// The chat, on its own. Opened from the floating ARCA or the menu; keeps one
/// running conversation per day so the window can be closed and reopened
/// without losing the thread, and shows up in the home's chat list like any
/// other conversation.
struct ChatWindowView: View {
    @Environment(\.modelContext) private var context
    @Environment(\.colorScheme) private var colorScheme
    @State private var chat: ChatSession
    @State private var restored = false

    init() {
        let day = MeetingNoteMarkdown.dayString(from: .now)
        _chat = State(initialValue: ChatSession(conversationId: "window-\(day)"))
    }

    var body: some View {
        VStack(spacing: 0) {
            MacChatHeader(thinking: chat.isThinking) {
                chat.endConversation()
                chat = ChatSession()
            }
            if chat.messages.isEmpty {
                VStack(spacing: 18) {
                    ArcaPet(size: 176, mood: .idle, onTap: {})
                    Text(L("회의 요약, 오늘 할 일, 지난 기억까지 물어볼 수 있어요.", "Ask about meeting notes, today's to-dos or past memories."))
                        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                        .foregroundStyle(ArcaTheme.mute).multilineTextAlignment(.center)
                }
                .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                MacChatMessages(messages: chat.messages, dates: chat.messageDates,
                                horizontalPadding: 16, bottomPadding: 8) { text in
                    _ = try? ChatToolbox.saveNote(title: String(text.prefix(40)), markdown: text)
                }
            }
            CompanionChatInput(text: $chat.draftText, maxLines: 6, onSend: { chat.send() }, onSendImage: { chat.send(image: $0) })
                .id(chat.conversationId)
                .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 16)
        }
        .padding(1)
        .frame(minWidth: 440, minHeight: 520)
        .background(ArcaTheme.bg)
        .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 26, style: .continuous)
            .strokeBorder(ArcaTheme.ink.opacity(colorScheme == .light ? 0.10 : 0.14)))
        .background(MacWindowChrome())
        .toolbar {
            ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: 1) }.hidden()
        }
        .foregroundStyle(ArcaTheme.ink)
        .onAppear {
            guard !restored else { return }
            restored = true
            let id = chat.conversationId
            let entries = (try? context.fetch(FetchDescriptor<ChatLogEntry>(
                predicate: #Predicate { $0.conversationId == id }, sortBy: [SortDescriptor(\.createdAt)]))) ?? []
            if !entries.isEmpty { chat.restore(from: entries) }
        }
        .onDisappear { chat.endConversation() }
        .ignoresSafeArea(.container, edges: .top)
    }
}
#endif

#if DEBUG && os(macOS)
extension ChatWindowView {
    static func preview(_ chat: ChatSession) -> ChatWindowView {
        var view = ChatWindowView()
        view._chat = State(initialValue: chat)
        view._restored = State(initialValue: true)
        return view
    }
}
#endif
