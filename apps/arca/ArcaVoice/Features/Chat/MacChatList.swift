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

struct MacChatList: View {
    @Environment(\.colorScheme) private var colorScheme
    let entries: [ChatLogEntry]
    @State private var conversations: [MacConversationSummary] = []
    let selectedID: String?
    let onNew: () -> Void
    let onOpen: (String) -> Void
    let onAssign: (String, String) -> Void
    let onNewProject: (String) -> Void
    let onDelete: (String) -> Void

    private var groups: [(name: String, conversations: [MacConversationSummary])] {
        let general = L("일반", "General")
        let grouped = Dictionary(grouping: conversations) { $0.projectName ?? general }
        return grouped.keys.sorted {
            if $0 == general { return false }
            if $1 == general { return true }
            return $0.localizedCompare($1) == .orderedAscending
        }.map { ($0, grouped[$0]!.sorted { $0.lastAt > $1.lastAt }) }
    }

    private var projects: [String] {
        Array(Set(conversations.compactMap(\.projectName))).sorted()
    }

    var body: some View {
        VStack(spacing: 14) {
            HStack(spacing: 8) {
                Text(L("채팅", "Chats"))
                    .arcaTypography(size: 22, lineHeight: 28, weight: .bold, tracking: -0.352)
                    .frame(maxWidth: .infinity, alignment: .leading).frame(height: 28)
                Button(action: onNew) {
                    Image("MacCompose").renderingMode(.template).resizable().frame(width: 18, height: 18)
                        .frame(width: 36, height: 36).arcaGlass(radius: 18, desktop: true)
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .accessibilityLabel(L("새 채팅", "New chat"))
                .help(L("새 채팅", "New chat"))
                .contextMenu {
                    Button(L("브라우저", "Browser")) { BrowserAgentWindow.present() }
                }
            }
            .padding(.leading, 8).padding(.trailing, 2).frame(height: 44)
            ScrollView {
                VStack(spacing: 14) {
                    if conversations.isEmpty {
                        Text(L("아직 대화가 없어요", "No conversations yet"))
                            .arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.mute)
                            .frame(maxWidth: .infinity, alignment: .leading).padding(12)
                    }
                    ForEach(groups, id: \.name) { group in
                        VStack(spacing: 8) {
                            HStack {
                                Text(group.name).lineLimit(1)
                                Spacer()
                                Text("\(group.conversations.count)")
                            }
                            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                            .foregroundStyle(ArcaTheme.mute).padding(.horizontal, 8).frame(height: 16)
                            VStack(spacing: 2) {
                                ForEach(group.conversations) { conversation in row(conversation) }
                            }
                            .padding(6)
                            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 24))
                        }
                    }
                }
            }
        }
        .padding(.horizontal, 12).padding(.top, 14).padding(.bottom, 12)
        .frame(width: 300).frame(maxHeight: .infinity)
        .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
        .onChange(of: entries.map(MacChatLogSnapshot.init), initial: true) { _, _ in
            conversations = MacConversationSummary.summaries(entries)
        }
    }

    private func row(_ conversation: MacConversationSummary) -> some View {
        Button { onOpen(conversation.id) } label: {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Text(conversation.title)
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                        .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                    Text(conversation.timeLabel())
                        .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.mute).fixedSize()
                }
                .frame(height: 20)
                Text(conversation.preview).arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim).lineLimit(1).frame(height: 18)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 12).padding(.vertical, 10)
            .padding(selectedID == conversation.id ? 1 : 0)
            .background {
                if selectedID == conversation.id {
                    RoundedRectangle(cornerRadius: 18)
                        .fill(ArcaTheme.surface2)
                        .overlay {
                            RoundedRectangle(cornerRadius: 18)
                                .strokeBorder(ArcaTheme.ink.opacity(0.05), lineWidth: 1)
                        }
                        .shadow(color: colorScheme == .light ? ArcaTheme.ink.opacity(0.04) : .black.opacity(0.16),
                                radius: 2, y: 1)
                }
            }
            .contentShape(RoundedRectangle(cornerRadius: 18))
        }
        .buttonStyle(.arcaPress)
        .help(L("\(conversation.count)턴", "\(conversation.count) turns"))
        .accessibilityValue(L("\(conversation.count)턴", "\(conversation.count) turns"))
        .accessibilityAddTraits(selectedID == conversation.id ? .isSelected : [])
        .contextMenu {
            Menu(L("프로젝트 지정", "Assign project")) {
                ForEach(projects, id: \.self) { project in
                    Button(project) { onAssign(project, conversation.id) }
                }
                Divider()
                Button(L("새 프로젝트", "New project")) { onNewProject(conversation.id) }
            }
            Button(L("삭제", "Delete"), role: .destructive) { onDelete(conversation.id) }
        }
    }
}
#endif
