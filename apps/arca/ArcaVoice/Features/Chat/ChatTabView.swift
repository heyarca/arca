#if os(iOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

/// ARCA chat on iPhone — the Crafted pass. A floating header with the pet
/// identity over a list that scrolls (and fades) under it, bubbles and task
/// action cards, and a glass composer floating above the tab bar. Persisted
/// history restores into the same shapes; the empty state is the pet, one
/// question, and three starter prompts.
struct ChatTabView: View {
    @Environment(\.modelContext) private var context
    @Query(sort: \ChatLogEntry.createdAt, order: .forward) private var log: [ChatLogEntry]
    @State private var chat = ChatSession()
    @State private var voice = VoiceTalk()
    @FocusState private var inputFocused: Bool
    @State private var showConversations = false

    /// Height of the floating header block below the top safe area.
    private static let headerBlockHeight: CGFloat = 108

    var body: some View {
        GeometryReader { geometry in
            let contentTop = geometry.safeAreaInsets.top + Self.headerBlockHeight
            ZStack(alignment: .top) {
                messages(contentTop: contentTop, availableHeight: geometry.size.height)
                header
            }
            .safeAreaInset(edge: .bottom, spacing: 0) { composerArea }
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
        }
        .background(ArcaBackground())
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
        .sheet(isPresented: $showConversations) {
            conversationsSheet
        }
    }

    // MARK: - Header

    private var companionName: String { HatchedCompanion.load()?.name ?? "ARCA" }

    private var header: some View {
        ArcaFloatingHeader {
            ArcaHeaderRoundButton(label: L("대화 목록", "Conversations")) {
                inputFocused = false
                showConversations = true
            }
        } center: {
            ArcaHeaderIdentity(name: companionName) { ArcaPetAvatar(size: 58) }
                .allowsHitTesting(false)
        } trailing: {
            ArcaHeaderCapsuleButton(title: L("새 대화", "New"), action: startNewChat)
        }
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .background(alignment: .top) {
            LinearGradient(colors: [ArcaTheme.bg, ArcaTheme.bg.opacity(0.92), ArcaTheme.bg.opacity(0)],
                           startPoint: .top, endPoint: .bottom)
                .frame(height: 176)
                .ignoresSafeArea(edges: .top)
                .allowsHitTesting(false)
        }
    }

    // MARK: - Messages

    private var activeLog: [ChatLogEntry] {
        log.filter { $0.conversationId == chat.conversationId }
    }

    private func messages(contentTop: CGFloat, availableHeight: CGFloat) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                if chat.messages.isEmpty && activeLog.isEmpty {
                    emptyState(availableHeight: availableHeight)
                        .padding(.top, contentTop)
                        .padding(.bottom, 12)
                } else {
                    LazyVStack(alignment: .leading, spacing: 12) {
                        if chat.messages.isEmpty {
                            if let last = activeLog.last {
                                timestamp(last.createdAt)
                            }
                            ForEach(activeLog.suffix(30)) { entry in
                                HistoryBubble(entry: entry)
                            }
                        }
                        ForEach(chat.messages) { message in
                            LiveBubble(message: message).id(message.id)
                        }
                        if chat.isThinking {
                            HStack(spacing: 8) {
                                DotLoader(size: 14, color: ArcaTheme.ember)
                                Text(L("생각 중…", "Thinking…"))
                                    .arcaTypography(size: 13, lineHeight: 16)
                                    .foregroundStyle(ArcaTheme.mute)
                            }
                            .padding(.leading, 4)
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.top, contentTop)
                    .padding(.bottom, 12)
                    // The conversation hugs the composer, like the reference;
                    // older messages scroll under the header.
                    .frame(maxWidth: .infinity,
                           minHeight: max(0, availableHeight - 74),
                           alignment: .bottomLeading)
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .simultaneousGesture(TapGesture().onEnded { inputFocused = false })
            .onChange(of: chat.messages.last?.parts.last?.text) {
                if let id = chat.messages.last?.id {
                    withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .bottom) }
                }
            }
        }
    }

    private func timestamp(_ date: Date) -> some View {
        Text(date, format: .dateTime.month().day())
            .arcaTypography(size: 12, lineHeight: 18)
            .foregroundStyle(ArcaTheme.faint)
            .frame(maxWidth: .infinity, alignment: .center)
            .padding(.bottom, -3)
    }

    // MARK: - Empty state

    private func emptyState(availableHeight: CGFloat) -> some View {
        VStack(spacing: 14) {
            Spacer(minLength: 0)
            Button {
                Task { await beginVoiceTurn() }
            } label: {
                ChatEmptyPet()
            }
            .buttonStyle(.arcaPress)
            .accessibilityLabel(L("아카에게 말하기", "Talk to ARCA"))
            Text(L("무엇이든 물어보세요", "Ask anything"))
                .arcaText(.title2)
                .foregroundStyle(ArcaTheme.ink)
            VStack(spacing: 8) {
                ForEach(ChatStarters.prompts, id: \.self) { prompt in
                    Button {
                        chat.draftText = prompt
                        chat.send()
                    } label: {
                        ArcaTextBubble { Text(prompt) }
                            .fixedSize()
                            .frame(maxWidth: .infinity, alignment: .center)
                    }
                    .buttonStyle(.arcaPress)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: max(0, availableHeight - Self.headerBlockHeight - 70))
    }


    // MARK: - Composer

    private var composerArea: some View {
        VStack(spacing: 8) {
            if voice.isListening {
                listeningBar
            } else if let notice = voice.notice {
                Text(notice)
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 4)
                    .transition(.opacity)
            }
            ChatComposer(
                text: $chat.draftText,
                listening: voice.isListening,
                focus: $inputFocused,
                onMic: {
                    UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                    if voice.isListening {
                        endVoiceTurn()
                    } else {
                        Task { await beginVoiceTurn() }
                    }
                },
                onSend: {
                    if chat.draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        Task { await beginVoiceTurn() }
                    } else {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        voice.voiceRepliesOn = false
                        chat.send()
                    }
                },
                onImage: startImageChat
            )
            .frame(maxWidth: .infinity)
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 10)
        .animation(.easeOut(duration: 0.2), value: voice.isListening)
    }

    /// A photo picked in the composer starts a fresh image conversation —
    /// the same path the share extension uses.
    private func startImageChat(_ data: Data) {
        chat.endConversation()
        chat = ChatSession()
        chat.begin(withImage: data)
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
                .arcaTypography(size: 15, lineHeight: 20)
                .foregroundStyle(voice.liveTranscript.isEmpty ? ArcaTheme.mute : ArcaTheme.ink)
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            ArcaPrimaryRoundButton(symbol: "arrow.up", label: L("보내기", "Send"), action: endVoiceTurn)
        }
        .padding(.leading, 9).padding(.trailing, 8).padding(.vertical, 7)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    // MARK: - Conversations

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

    private var conversationsSheet: some View {
        NavigationStack {
            ScrollView {
                ArcaListCard {
                    if conversations.isEmpty {
                        ArcaListRow(height: 58, showsSeparator: false) {
                            Text(L("아직 대화가 없어요", "No conversations yet"))
                                .foregroundStyle(ArcaTheme.mute)
                        }
                    } else {
                        ForEach(Array(conversations.enumerated()), id: \.element.id) { index, conversation in
                            Button {
                                showConversations = false
                                openConversation(conversation.id)
                            } label: {
                                ArcaListRow(height: 58, showsSeparator: index < conversations.count - 1) {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(conversation.title).lineLimit(1)
                                        HStack(spacing: 4) {
                                            Text(L("대화 \(conversation.count)번", "\(conversation.count) turns"))
                                            Text(conversation.lastAt, style: .relative)
                                        }
                                        .arcaTypography(size: 13, lineHeight: 16)
                                        .foregroundStyle(ArcaTheme.mute)
                                    }
                                }
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(conversation.title)
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            }
            .background(ArcaBackground())
            .navigationTitle(L("대화", "Conversations"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(L("닫기", "Close")) { showConversations = false }
                }
            }
        }
        .presentationDetents([.medium, .large])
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
        VStack(alignment: isUser ? .trailing : .leading, spacing: 0) {
            HStack(alignment: .top, spacing: 0) {
                if isUser { Spacer(minLength: 46) }
                VStack(alignment: isUser ? .trailing : .leading, spacing: 2) {
                    if let data = entry.imageData, let ui = UIImage(data: data) {
                        Image(uiImage: ui)
                            .resizable().scaledToFit()
                            .frame(maxWidth: 260, maxHeight: 180)
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }
                    if !entry.text.isEmpty {
                        ArcaTextBubble(isUser: isUser) {
                            Text(entry.text).textSelection(.enabled)
                        }
                    }
                }
                if !isUser { Spacer(minLength: 46) }
            }
            if !entry.taskIDs.isEmpty {
                VStack(alignment: isUser ? .trailing : .leading, spacing: 4) {
                    ForEach(entry.taskIDs, id: \.self) { ChatTaskCard(taskID: $0) }
                }
                .padding(.top, entry.text.isEmpty ? 0 : 4)
            }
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
