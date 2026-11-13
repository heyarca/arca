#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacChatPreviews {
    static func entries(_ state: String = "figma") -> [ChatLogEntry] {
        if state == "empty" { return [] }
        let rows: [(String, String, String?, TimeInterval)] = state == "long-ko" ? [
            ("아주 긴 대화 제목도 한 줄 안에서 읽을 수 있어야 해요", "회의에서 정한 내용을 정리했고 다음 주에 검토할 문서와 담당자도 확인했어요. 긴 미리보기는 한 줄에서 잘립니다.", "프로젝트 계획", 0),
            ("A very long conversation title that should truncate without moving the date", "A very long preview line that must remain a single line rather than making this card taller than its neighbours.", nil, -86400)
        ] : [
            ("Follow-up to Kim", "I drafted it from what you promised at 14:32.", "Seed round", 0),
            ("Pricing options", "Annual first, then metered usage after the integration.", "Seed round", -86400 * 2),
            ("Deck v3 feedback", "Three slides to shorten before Friday.", "Seed round", -86400 * 8),
            ("Plan my week", "Two calls, one review, and the Helsinki trip.", nil, -86400),
            ("Helsinki trip", "Flights are held until Thursday.", nil, -86400 * 10)
        ]
        let chosen = state == "one" ? Array(rows.prefix(1)) : rows
        var result = chosen.enumerated().flatMap { index, row in
            [ChatLogEntry(role: "user", text: row.0, conversationId: "chat-\(index)", projectName: row.2, createdAt: Date.now.addingTimeInterval(row.3 - 60)),
             ChatLogEntry(role: "assistant", text: row.1, conversationId: "chat-\(index)", projectName: row.2, createdAt: Date.now.addingTimeInterval(row.3))]
        }
        if state == "many" {
            result += (1...18).map { ChatLogEntry(role: "user", text: "Project discussion \($0)", conversationId: "many-\($0)", projectName: "Project \($0)") }
        }
        return result
    }

    static func list(_ state: String) -> some View {
        MacChatList(conversations: MacConversationSummary.summaries(entries(state)), selectedID: "chat-0",
                    onNew: {}, onOpen: { _ in }, onAssign: { _, _ in }, onNewProject: { _ in }, onDelete: { _ in })
    }

    static func render(to dir: URL) {
        for state in ["figma", "empty", "one", "long-ko", "many"] {
            for scheme in [ColorScheme.light, .dark] {
                let view = NSHostingView(rootView: list(state).frame(width: 300, height: 900)
                    .environment(\.colorScheme, scheme))
                let window = NSWindow(contentRect: NSRect(x: -10000, y: -10000, width: 300, height: 900),
                                      styleMask: [.borderless], backing: .buffered, defer: false)
                window.appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)
                window.contentView = view
                view.frame = NSRect(x: 0, y: 0, width: 300, height: 900)
                view.layoutSubtreeIfNeeded()
                window.displayIfNeeded()
                guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { continue }
                view.cacheDisplay(in: view.bounds, to: rep)
                try? rep.representation(using: .png, properties: [:])?.write(to: dir.appendingPathComponent("mac-chat-list-\(state)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
    }
}
#endif
