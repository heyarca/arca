#if os(iOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

/// ARCA chat on iPhone — the same companion that lives in the Mac's notch.
/// Persisted history on top (ChatLogEntry, shared with the Mac dashboard once
/// sync lands), the live conversation below, memory injected every turn.
struct ChatTabView: View {
    @Environment(\.modelContext) private var context
    @Query(sort: \ChatLogEntry.createdAt, order: .forward) private var log: [ChatLogEntry]
    @State private var chat = ChatSession()
    @State private var voice = VoiceTalk()
    @FocusState private var inputFocused: Bool

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                ChatPetHeader(thinking: chat.isThinking, listening: voice.isListening)
                    .padding(.horizontal, 16).padding(.vertical, 6)
                conversationRail
                messages
                    // Swipe the thread down (or tap it) to put the keyboard
                    // away — with it up there was no way back to the tabs.
                    .scrollDismissesKeyboard(.interactively)
                    .simultaneousGesture(TapGesture().onEnded { inputFocused = false })
                if voice.isListening {
                    listeningBar
                } else if let notice = voice.notice {
                    Text(notice)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 16).padding(.vertical, 8)
                        .transition(.opacity)
                }
                inputBar
            }
            .background(ArcaChatBackdrop())
            // Swipe in from the left edge = back, like every other iOS screen:
            // the keyboard goes away and you land on the home.
            .overlay(alignment: .leading) {
                Color.clear
                    .frame(width: 22)
                    .contentShape(Rectangle())
                    .gesture(DragGesture(minimumDistance: 16).onEnded { value in
                        guard value.translation.width > 70,
                              abs(value.translation.height) < value.translation.width else { return }
                        inputFocused = false
                        AppServices.shared.pendingRoute = "home"
                    })
            }
            .navigationTitle(L("채팅", "Chat"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        startNewChat()
                    } label: {
                        Label(L("새 대화", "New chat"), systemImage: "plus.bubble")
                    }
                }
            }
        }
        .onDisappear {
            voice.stopSpeaking()
            chat.endConversation()
        }
        // Speak replies aloud while in a voice back-and-forth.
        .onChange(of: chat.messages.last?.id) {
            guard voice.voiceRepliesOn, !chat.isThinking,
                  let last = chat.messages.last, last.role == .assistant else { return }
            voice.speak(last.displayText)
        }
        // arca://talk (island / Action Button) and a hold on the home face
        // drop straight into voice — whether or not this tab existed yet.
        .onChange(of: AppServices.shared.voiceTurnRequested, initial: true) { _, requested in
            guard requested else { return }
            AppServices.shared.voiceTurnRequested = false
            Task { await beginVoiceTurn() }
        }
        .onReceive(NotificationCenter.default.publisher(for: .arcaOpenTalk)) { _ in
            Task { await beginVoiceTurn() }
        }
        // "Open full chat" from a shared item — continue its conversation
        // (image + analysis already persisted), or start one from the image.
        .onReceive(NotificationCenter.default.publisher(for: .arcaChatWithShare)) { note in
            guard let conversationId = note.userInfo?["conversationId"] as? String else { return }
            voice.stopSpeaking()
            chat.endConversation()
            let existing = log.filter { $0.conversationId == conversationId }
            let next = ChatSession(conversationId: conversationId)
            if !existing.isEmpty {
                next.restore(from: existing)
                chat = next
            } else {
                chat = next
                if let data = note.userInfo?["imageData"] as? Data {
                    chat.begin(withImage: data, prompt: note.userInfo?["text"] as? String)
                } else if let text = note.userInfo?["text"] as? String {
                    chat.draftText = text
                    chat.send()
                }
            }
            inputFocused = true
        }
        // Only a permission problem gets an alert, because only the user can
        // fix it, in Settings. Cancels and silence end quietly; everything
        // else is one line above the composer.
        .alert(L("음성 대화가 꺼져 있어요", "Voice chat is off"), isPresented: Binding(
            get: { voice.permissionProblem != nil },
            set: { if !$0 { voice.permissionProblem = nil } }
        )) {
            Button(L("설정 열기", "Open Settings")) {
                voice.permissionProblem = nil
                if let url = URL(string: UIApplication.openSettingsURLString) {
                    UIApplication.shared.open(url)
                }
            }
            Button(L("닫기", "Close"), role: .cancel) { voice.permissionProblem = nil }
        } message: {
            Text(voice.permissionProblem ?? "")
        }
        .task(id: voice.notice) {
            guard voice.notice != nil else { return }
            try? await Task.sleep(for: .seconds(4))
            voice.notice = nil
        }
        .onAppear {
            voice.onAutoFinish = { text in
                chat.draftText = text
                chat.send()
            }
        }
    }

    private var conversations: [ConversationSummary] {
        let grouped = Dictionary(grouping: log) { $0.conversationId }
        return grouped.compactMap { id, entries in
            guard let last = entries.max(by: { $0.createdAt < $1.createdAt }) else { return nil }
            let title = entries.first(where: { $0.roleRaw == "user" && !$0.text.isEmpty })?.text
                ?? last.text
            return ConversationSummary(
                id: id,
                title: title.isEmpty ? L("제목 없는 대화", "Untitled chat") : String(title.prefix(48)),
                lastAt: last.createdAt,
                count: entries.count
            )
        }
        .sorted { $0.lastAt > $1.lastAt }
    }

    private var activeLog: [ChatLogEntry] {
        log.filter { $0.conversationId == chat.conversationId }
    }

    @ViewBuilder
    private var conversationRail: some View {
        if !conversations.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(conversations) { conversation in
                        Button {
                            openConversation(conversation.id)
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(conversation.title)
                                    .font(.caption.weight(.semibold))
                                    .lineLimit(1)
                                HStack(spacing: 3) {
                                    Text(L("대화 \(conversation.count)번 ·",
                                           conversation.count == 1 ? "1 turn ·" : "\(conversation.count) turns ·"))
                                    Text(conversation.lastAt, style: .relative)
                                }
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 7)
                            .frame(maxWidth: 160, alignment: .leading)
                            .background(
                                RoundedRectangle(cornerRadius: 12)
                                    .fill(conversation.id == chat.conversationId
                                          ? ArcaFace.ember.opacity(0.18)
                                          : Color.secondary.opacity(0.10))
                            )
                        }
                        .buttonStyle(.arcaPress)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
            }
            .background(.bar)
        }
    }

    // MARK: - Voice turn

    private func beginVoiceTurn() async {
        voice.voiceRepliesOn = true
        await voice.startListening()
    }

    private func endVoiceTurn() {
        let text = voice.stopListening()
        guard !text.isEmpty else { return }
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        chat.draftText = text
        chat.send()
    }

    private var listeningBar: some View {
        HStack(spacing: 10) {
            ArcaAvatarView(size: 34)
            Text(voice.liveTranscript.isEmpty ? L("듣고 있어요", "Listening") : voice.liveTranscript)
                .font(.subheadline)
                .foregroundStyle(voice.liveTranscript.isEmpty ? .secondary : .primary)
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button {
                endVoiceTurn()
            } label: {
                Image(systemName: "arrow.up.circle.fill")
                    .font(.system(size: 28))
                    .foregroundStyle(ArcaFace.ember)
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 10)
        .background(ArcaFace.ember.opacity(0.1))
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    private var messages: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    // Earlier conversations (persisted) — dimmed context.
                    if chat.messages.isEmpty {
                        ForEach(activeLog.suffix(30)) { entry in
                            HistoryBubble(entry: entry)
                        }
                    }
                    ForEach(chat.messages) { message in
                        LiveBubble(message: message).id(message.id)
                    }
                    if chat.isThinking {
                        HStack(spacing: 8) {
                            ArcaAvatarView(size: 22)
                            DotLoader(size: 16)
                        }
                        .padding(.leading, 4)
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
            }
            .onChange(of: chat.messages.last?.parts.last?.text) {
                if let id = chat.messages.last?.id {
                    withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .bottom) }
                }
            }
            .overlay {
                if chat.messages.isEmpty && activeLog.isEmpty {
                    VStack(spacing: 18) {
                        ArcaEmptyState(
                            title: L("무엇이든 물어보세요", "Ask anything"))
                            .frame(maxHeight: 320)
                        VStack(spacing: 8) {
                            ForEach([L("오늘 뭐 했는지 정리해줘", "Sum up what I did today"),
                                     L("이번 주 할 일 중 급한 것부터 알려줘", "What's most urgent this week?"),
                                     L("최근 회의에서 결정된 것들 알려줘", "What was decided in recent meetings?")], id: \.self) { prompt in
                                Button {
                                    chat.draftText = prompt
                                    chat.send()
                                } label: {
                                    Text(prompt)
                                        .font(.system(.subheadline, design: .rounded, weight: .medium))
                                        .foregroundStyle(.white.opacity(0.9))
                                        .padding(.horizontal, 16).padding(.vertical, 10)
                                        .background(.white.opacity(0.08), in: Capsule())
                                }
                                .buttonStyle(.arcaPress)
                            }
                        }
                    }
                }
            }
        }
    }

    private var inputBar: some View {
        HStack(spacing: 8) {
            // Voice turn: tap to talk, tap the ember arrow (or here) to send.
            Button {
                UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                if voice.isListening {
                    endVoiceTurn()
                } else {
                    Task { await beginVoiceTurn() }
                }
            } label: {
                Image(systemName: voice.isListening ? "waveform.circle.fill" : "mic.circle.fill")
                    .font(.system(size: 30))
                    .foregroundStyle(voice.isListening ? ArcaFace.ember : Color.secondary)
                    .symbolEffect(.pulse, isActive: voice.isListening)
            }
            TextField(L("ARCA에게 물어보세요", "Ask ARCA"), text: $chat.draftText, axis: .vertical)
                .textFieldStyle(.plain)
                .lineLimit(1...4)
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 18))
                .focused($inputFocused)
                .onSubmit { chat.send() }
            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                voice.voiceRepliesOn = false
                chat.send()
            } label: {
                Image(systemName: "arrow.up.circle.fill")
                    .font(.system(size: 30))
                    .foregroundStyle(chat.draftText.isEmpty ? Color.secondary : ArcaFace.ember)
            }
            .disabled(chat.draftText.isEmpty)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(.bar)
    }

    private func startNewChat() {
        chat.endConversation()
        chat = ChatSession()
        inputFocused = true
    }

    private func openConversation(_ id: String) {
        guard id != chat.conversationId else { return }
        chat.endConversation()
        let next = ChatSession(conversationId: id)
        next.restore(from: log.filter { $0.conversationId == id })
        chat = next
        voice.stopSpeaking()
    }
}

private struct HistoryBubble: View {
    let entry: ChatLogEntry
    private var isUser: Bool { entry.roleRaw == "user" }

    var body: some View {
        HStack {
            if isUser { Spacer(minLength: 40) }
            VStack(alignment: isUser ? .trailing : .leading, spacing: 6) {
                if let data = entry.imageData, let ui = UIImage(data: data) {
                    Image(uiImage: ui)
                        .resizable()
                        .scaledToFit()
                        .frame(maxWidth: 220, maxHeight: 160)
                        .clipShape(RoundedRectangle(cornerRadius: 12))
                        .opacity(0.85)
                }
                if !entry.text.isEmpty {
                    Text(entry.text)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 12).padding(.vertical, 8)
                        .background(
                            isUser ? AnyShapeStyle(ArcaFace.ember.opacity(0.25)) : AnyShapeStyle(.quaternary.opacity(0.5)),
                            in: RoundedRectangle(cornerRadius: 14))
                }
                ForEach(entry.taskIDs, id: \.self) { ChatTaskCard(taskID: $0) }
            }
            if !isUser { Spacer(minLength: 40) }
        }
    }

}

private struct ConversationSummary: Identifiable {
    let id: String
    let title: String
    let lastAt: Date
    let count: Int
}

private struct LiveBubble: View {
    let message: ChatMessage
    private var isUser: Bool { message.role == .user }

    var body: some View {
        ChatBubbleView(message: message, compact: true, showFace: false)
    }
}
#endif
