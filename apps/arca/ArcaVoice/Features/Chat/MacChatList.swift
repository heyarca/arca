#if os(macOS)
import SwiftUI
import ArcaVoiceKit

struct MacConversationSummary: Identifiable {
    let id: String
    let title: String
    let preview: String
    let lastAt: Date
    let count: Int
    let projectName: String?

    static func summaries(_ entries: [ChatLogEntry]) -> [Self] {
        Dictionary(grouping: entries, by: \.conversationId).compactMap { id, turns in
            let sorted = turns.sorted { $0.createdAt < $1.createdAt }
            guard let last = sorted.last else { return nil }
            let firstUser = sorted.first { $0.roleRaw == "user" && !$0.text.isEmpty }?.text
            return Self(id: id,
                        title: CompanionHomeLogic.conversationTitle(firstUserText: firstUser, fallbackText: last.text, maxCharacters: 28),
                        preview: previewLine(last), lastAt: last.createdAt, count: turns.count,
                        projectName: sorted.first { $0.projectName?.isEmpty == false }?.projectName)
        }.sorted { $0.lastAt > $1.lastAt }
    }

    private static func previewLine(_ entry: ChatLogEntry) -> String {
        let text = entry.text.trimmingCharacters(in: .whitespacesAndNewlines)
        if !text.isEmpty {
            let plain = String(MarkdownInlineParser.compact(text, allowsLinks: false).characters)
            return plain.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        }
        if entry.imageData != nil { return L("사진", "Photo") }
        if !entry.taskIDs.isEmpty { return L("작업", "Task") }
        return L("빈 메시지", "Empty message")
    }

    func timeLabel(now: Date = .now, calendar: Calendar = .current) -> String {
        if calendar.isDate(lastAt, inSameDayAs: now) { return lastAt.formatted(date: .omitted, time: .shortened) }
        if calendar.isDate(lastAt, equalTo: now, toGranularity: .weekOfYear) {
            return lastAt.formatted(.dateTime.weekday(.abbreviated))
        }
        return lastAt.formatted(.dateTime.month(.abbreviated).day())
    }
}

struct MacChatLogSnapshot: Equatable {
    let conversationID: String
    let role: String
    let text: String
    let createdAt: Date
    let project: String?
    let hasImage: Bool
    let taskUIDs: String?

    init(_ entry: ChatLogEntry) {
        conversationID = entry.conversationId
        role = entry.roleRaw
        text = entry.text
        createdAt = entry.createdAt
        project = entry.projectName
        hasImage = entry.imageData != nil
        taskUIDs = entry.taskUIDs
    }
}

/// The Mac chat column: the same Arca history and projects as the iPhone
/// drawer (`ChatSidebarView`), at desktop size.
struct MacChatList: View {
    let entries: [ChatLogEntry]
    var store = ChatProjectsStore.shared
    var ownerName: String? = nil
    let selectedID: String?
    let onNew: () -> Void
    let onOpen: (String) -> Void
    /// Kept for callers; projects now live in `ChatProjectsStore`.
    var onAssign: (String, String) -> Void = { _, _ in }
    var onNewProject: (String) -> Void = { _ in }
    let onDelete: (String) -> Void

    var body: some View {
        ChatSidebarView(store: store, ownerName: ownerName ?? AppServices.shared.ownerDisplayName,
                        selectedID: selectedID, desktop: true,
                        onNew: onNew, onOpen: onOpen, onDelete: onDelete)
            .padding(.top, 6)
            .frame(width: 300).frame(maxHeight: .infinity)
            .background(ArcaTheme.bg)
            .onChange(of: entries.map(MacChatLogSnapshot.init), initial: true) { _, _ in
                store.refresh(from: entries)
            }
    }
}
#endif
