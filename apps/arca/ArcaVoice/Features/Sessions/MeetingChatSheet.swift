import SwiftUI
import SwiftData
import ArcaVoiceKit

/// "Chat about this" — a conversation scoped to one meeting record. The full
/// meeting (summary, decisions, action items, transcript) rides the system
/// prompt, and the thread persists per meeting so reopening continues it.
struct MeetingChatSheet: View {
    let session: RecordingSession

    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var modelContext
    @State private var chat: ChatSession
    @FocusState private var inputFocused: Bool

    init(session: RecordingSession) {
        self.session = session
        _chat = State(initialValue: ChatSession(conversationId: "meeting-\(session.directoryName)"))
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            #if os(macOS)
            ArcaTheme.line.frame(height: 1)
            #else
            Divider()
            #endif
            messages
            #if os(macOS)
            ArcaTheme.line.frame(height: 1)
            #else
            Divider()
            #endif
            inputBar
        }
        #if os(macOS)
        .frame(minWidth: 480, idealWidth: 560, minHeight: 480, idealHeight: 600)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
        #endif
        .onAppear {
            #if DEBUG && targetEnvironment(simulator)
            if UserDefaults.standard.bool(forKey: "arcaMeetingChatPreview") {
                chat.restore(from: [
                    ChatLogEntry(role: "user", text: "What did the fictional Juniper team agree?", conversationId: chat.conversationId),
                    ChatLogEntry(role: "assistant", text: "Rowan will review the fictional draft on Friday. No request was sent.", conversationId: chat.conversationId)
                ])
                inputFocused = false
                return
            }
            #endif
            let stored = (try? modelContext.fetch(FetchDescriptor<ChatLogEntry>()))?
                .filter { $0.conversationId == chat.conversationId }
                .sorted { $0.createdAt < $1.createdAt } ?? []
            if !stored.isEmpty {
                chat.restore(from: stored)
            }
            chat.attachContext({ MeetingChatContext.block(for: session, tagged: $0) },
                               noteStore: RecordingNoteStore(record: session))
            inputFocused = true
        }
        .onDisappear {
            chat.endConversation()
        }
    }

    #if os(macOS)
    private var header: some View {
        HStack(spacing: 10) {
            ArcaAvatarView(size: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(L("이 회의에 대해 묻기", "Ask about this meeting"))
                    .arcaTypography(size: 17, lineHeight: 22, weight: .medium, tracking: -0.17)
                    .accessibilityAddTraits(.isHeader)
                Text(session.title)
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                    .lineLimit(1)
            }
            Spacer()
            ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close"), desktop: true) {
                dismiss()
            }
            .keyboardShortcut(.cancelAction)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
    #else
    private var header: some View {
        HStack(spacing: 10) {
            ArcaAvatarView(size: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(L("이 회의에 대해 묻기", "Ask about this meeting"))
                    .font(.headline)
                Text(session.title)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer()
            Button {
                dismiss()
            } label: {
                Image(systemName: "xmark.circle.fill")
                    .font(.system(size: 18))
                    .foregroundStyle(.tertiary)
            }
            .buttonStyle(.arcaPress)
            .keyboardShortcut(.cancelAction)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
    #endif

    private var messages: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    ForEach(chat.messages) { message in
                        MeetingChatBubble(message: message).id(message.id)
                        ForEach(chat.noteEdits[message.id] ?? []) { receipt in
                            MeetingNoteEditRow(receipt: receipt, canUndo: chat.canUndoNoteEdit(receipt)) {
                                chat.undoNoteEdit(receipt.id, in: message.id)
                            }
                            .id(receipt.id)
                        }
                    }
                    if chat.isThinking {
                        HStack(spacing: 8) {
                            ArcaAvatarView(size: 22)
                            DotLoader(size: 16)
                        }
                        .padding(.leading, 4)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            }
            .onChange(of: chat.messages.last?.parts.last?.text) { scrollToBottom(proxy) }
            .onChange(of: bottomID) { scrollToBottom(proxy) }
            .overlay {
                if chat.messages.isEmpty {
                    #if os(macOS)
                    ArcaEmptyState(
                        title: L("이 회의에 대해 물어볼 수 있어요", "Ask anything about this meeting"),
                        message: L("요약, 결정, 할 일, 받아쓰기를 모두 알고 있어요.\n\"홍혜수님이 뭐라고 했지?\", \"후속 메일 초안 써줘\"처럼 물어보면 돼요.",
                                   "I know the summary, decisions, to-dos and full transcript.\nTry \"What did Hyesoo say?\" or \"Draft the follow-up email.\""))
                    #else
                    ContentUnavailableView(
                        L("이 회의에 대해 물어볼 수 있어요", "Ask anything about this meeting"),
                        systemImage: "bubble.left.and.text.bubble.right",
                        description: Text(L("요약, 결정, 할 일, 받아쓰기를 모두 알고 있어요.\n\"홍혜수님이 뭐라고 했지?\", \"후속 메일 초안 써줘\"처럼 물어보면 돼요.",
                                            "I know the summary, decisions, to-dos and full transcript.\nTry \"What did Hyesoo say?\" or \"Draft the follow-up email.\""))
                    )
                    #endif
                }
            }
        }
    }

    /// The last row of the thread: a note edit receipt under the last reply
    /// when there is one, so its Undo is on screen.
    private var bottomID: UUID? {
        guard let last = chat.messages.last else { return nil }
        return chat.noteEdits[last.id]?.last?.id ?? last.id
    }

    private func scrollToBottom(_ proxy: ScrollViewProxy) {
        guard let id = bottomID else { return }
        withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .bottom) }
    }

    #if os(macOS)
    private var inputBar: some View {
        ArcaComposerShell(desktop: true) {
            TextField("", text: $chat.draftText, axis: .vertical)
                .textFieldStyle(.plain)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .lineLimit(1...4)
                .arcaPlaceholder(L("이 회의에 대해 묻기", "Ask about this meeting"),
                                 isEmpty: chat.draftText.isEmpty, size: 15, lineHeight: 20, tracking: -0.15)
                .accessibilityLabel(L("이 회의에 대해 묻기", "Ask about this meeting"))
                .focused($inputFocused)
                .onSubmit { chat.send() }
            ArcaPrimaryRoundButton(symbol: "arrow.up", label: L("보내기", "Send")) {
                chat.send()
            }
            .opacity(chat.draftText.isEmpty || chat.isThinking ? 0.4 : 1)
            .disabled(chat.draftText.isEmpty || chat.isThinking)
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }
    #else
    private var inputBar: some View {
        HStack(spacing: 8) {
            TextField(L("이 회의에 대해 묻기", "Ask about this meeting"),
                      text: $chat.draftText, axis: .vertical)
                .textFieldStyle(.plain)
                .lineLimit(1...4)
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 14))
                .focused($inputFocused)
                .onSubmit { chat.send() }
            Button {
                chat.send()
            } label: {
                Image(systemName: "arrow.up.circle.fill")
                    .font(.system(size: 26))
                    .foregroundStyle(chat.draftText.isEmpty ? Color.secondary : ArcaFace.ember)
            }
            .buttonStyle(.arcaPress)
            .disabled(chat.draftText.isEmpty || chat.isThinking)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }
    #endif
}

private struct MeetingChatBubble: View {
    let message: ChatMessage
    var body: some View {
        ChatBubbleView(message: message, compact: true, showFace: false)
    }
}

/// The line under a reply that changed the meeting note: what changed, where,
/// and an Undo that puts the note back as it was before.
struct MeetingNoteEditRow: View {
    let receipt: MeetingNoteEditReceipt
    /// True while the note is still what this edit left.
    let canUndo: Bool
    let onUndo: () -> Void

    private var changedSince: Bool {
        if case .applied = receipt.state { return !canUndo }
        return false
    }

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: symbol)
                .font(.system(size: 14, weight: .medium))
                .foregroundStyle(tint)
                .frame(width: 16, height: 18)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .medium)
                    .foregroundStyle(ArcaTheme.ink)
                if let changes {
                    let (rows, more) = changes.receiptRows()
                    ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                        Text(row)
                            .arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.dim)
                    }
                    if more > 0 {
                        Text(L("외 \(more)줄", "and \(more) more"))
                            .arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.mute)
                    }
                }
                if changedSince {
                    Text(L("그 뒤로 노트가 바뀌어서 지금은 되돌릴 수 없어요", "The note changed after this, so Undo isn't available now"))
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.mute)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityElement(children: .combine)
            Spacer(minLength: 8)
            if canUndo {
                Button(action: onUndo) {
                    Text(L("되돌리기", "Undo"))
                        .arcaTypography(size: 13, lineHeight: 18, weight: .medium)
                        .foregroundStyle(ArcaTheme.link)
                        #if os(macOS)
                        .contentShape(Rectangle())
                        #endif
                }
                .accessibilityLabel(L("되돌리기", "Undo"))
                .buttonStyle(.plain)
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }

    private var symbol: String {
        switch receipt.state {
        case .applied: return "checkmark.circle.fill"
        case .undone: return "arrow.uturn.backward.circle"
        case .refused: return "exclamationmark.circle"
        }
    }

    private var tint: Color {
        switch receipt.state {
        case .applied: return SettingsStatusColor.success
        case .undone: return ArcaTheme.mute
        case .refused: return ArcaTheme.o1
        }
    }

    private var title: String {
        switch receipt.state {
        case .applied(let changes):
            return L("노트를 고쳤어요 · \(MeetingNoteEditTool.lineCounts(changes))",
                     "Updated the note · \(MeetingNoteEditTool.lineCounts(changes))")
        case .undone:
            return L("되돌렸어요. 고치기 전 노트로 돌아갔어요.", "Undone. The note is back as it was before.")
        case .refused(.tagMismatch):
            return L("가리킨 줄이 지금 노트와 달라서 바꾸지 않았어요", "A line tag didn't match the note, so nothing changed")
        case .refused(.outOfRange):
            return L("노트에 없는 줄이라 바꾸지 않았어요", "That line isn't in the note, so nothing changed")
        case .refused(.invalidEdit):
            return L("고칠 위치가 맞지 않아서 바꾸지 않았어요", "The edit didn't fit the note, so nothing changed")
        case .refused(.notAllowed):
            return L("결정과 할 일은 한 줄씩 고치기만 할 수 있어요", "Decisions and action items can only be changed line by line")
        case .refused(.turnLimit):
            return L("이번 답에서는 더 바꾸지 않았어요. 더 고칠지 물어볼게요.", "No more changes in this reply. Arca asks before changing more.")
        case .refused(.noChange):
            return L("이미 같은 내용이라 바꾸지 않았어요", "Already the same, so nothing changed")
        case .refused(.tooManyEdits), .refused(.tooLarge), .refused(.tooManyReplacedLines):
            return L("바꿀 내용이 너무 커서 바꾸지 않았어요", "Too large a change, so nothing changed")
        case .refused(let refusal):
            return MeetingNoteEditTool.refusalSummary(refusal)
        }
    }

    private var changes: MeetingNoteEdit.Changes? {
        switch receipt.state {
        case .applied(let changes), .undone(let changes): return changes
        case .refused: return nil
        }
    }
}

/// Builds the system-prompt grounding block for a meeting-scoped chat.
enum MeetingChatContext {
    /// `tagged`: the reply can call `edit_meeting_note`, so the note is shown
    /// as tagged lines; otherwise as plain text.
    static func block(for session: RecordingSession, tagged: Bool, transcriptCap: Int = 24_000) -> String {
        var lines: [String] = []
        lines.append("## The user is chatting about this meeting record")
        lines.append("Title: \(session.title)")
        lines.append("When: \(session.createdAt.formatted(.dateTime.year().month().day().hour().minute()))")
        if session.duration > 0 {
            lines.append("Duration: \(Int(session.duration / 60)) min")
        }
        if let app = session.meetingApp {
            lines.append("App: \(app)")
        }

        if let note = session.note {
            let snapshot = MeetingNoteSnapshot(summaryMarkdown: note.summaryMarkdown, decisionsJSON: note.decisionsJSON,
                                               actionItemsJSON: note.actionItemsJSON)
            let items = snapshot.actionItems
            if tagged {
                lines.append(contentsOf: taggedNote(snapshot))
            } else {
                if let summary = note.summaryMarkdown, !summary.isEmpty {
                    lines.append("\n### Summary\n\(summary)")
                }
                let decisions = snapshot.lines(.decisions)
                if !decisions.isEmpty {
                    lines.append("\n### Decisions\n" + decisions.map { "- \($0)" }.joined(separator: "\n"))
                }
                if !items.isEmpty {
                    lines.append("\n### Action Items\n" + items.map { "- \($0.text)" + details($0) }.joined(separator: "\n"))
                }
            }
            if let enhanced = note.enhancedMarkdown, !enhanced.isEmpty {
                lines.append("\n### User's Notes\n\(enhanced)")
            }
        }

        let transcript = session.segments
            .sorted { $0.start < $1.start }
            .map { segment -> String in
                let speaker = segment.speakerKey
                    ?? (segment.channelRaw == "microphone" ? "Me" : "Other")
                return "\(speaker): \(segment.text)"
            }
            .joined(separator: "\n")
        if !transcript.isEmpty {
            // Very long meetings: keep the opening and the ending, elide the
            // middle — the cap keeps token cost sane.
            let clipped: String
            if transcript.count > transcriptCap {
                let head = transcript.prefix(transcriptCap * 2 / 3)
                let tail = transcript.suffix(transcriptCap / 3)
                clipped = "\(head)\n[… 중간 생략 …]\n\(tail)"
            } else {
                clipped = transcript
            }
            lines.append("\n### Transcript\n\(clipped)")
        }

        lines.append("\nGround every answer in this record. Reply in the user's language.")
        return lines.joined(separator: "\n")
    }

    /// The note's three sections as `N#ID|text` lines, each numbered from 1,
    /// for the reply that can call `edit_meeting_note`.
    private static func taggedNote(_ note: MeetingNoteSnapshot) -> [String] {
        var lines = ["\nThe note below is shown as tagged lines `N#ID|text`. The `N#ID` tags are references for "
            + "\(MeetingNoteEditTool.name) only: never show them to the user, and quote the note without them."]
        let summary = note.lines(.summary)
        lines.append("\n### Summary (section \"summary\")\n" + (summary.isEmpty ? "(empty)" : Hashline.format(summary)))
        let decisions = note.lines(.decisions)
        if !decisions.isEmpty {
            lines.append("\n### Decisions (section \"decisions\")\n" + Hashline.format(decisions))
        }
        let items = note.actionItems
        if !items.isEmpty {
            lines.append("\n### Action Items (section \"action_items\")\n" + note.taggedLines(.actionItems))
            let details = items.enumerated().compactMap { index, item -> String? in
                let text = Self.details(item)
                return text.isEmpty ? nil : "\(index + 1):\(text)"
            }
            if !details.isEmpty {
                lines.append("Assignees and due dates by action item line (not editable here):\n"
                    + details.joined(separator: "\n"))
            }
        }
        return lines
    }

    private static func details(_ item: MeetingNotes.ActionItem) -> String {
        var text = ""
        if let assignee = item.assigneeName { text += " (담당: \(assignee))" }
        if let due = item.due { text += " (마감: \(due.formatted(.dateTime.month().day())))" }
        return text
    }
}
