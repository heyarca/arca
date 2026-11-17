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
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Query(sort: \ChatLogEntry.createdAt, order: .forward) private var log: [ChatLogEntry]
    @State private var chat = ChatSession()
    @State private var voice = VoiceTalk()
    @FocusState private var inputFocused: Bool
    @State private var showConversations = false
    @State private var scrollPosition = ScrollPosition(y: 0)
    @State private var isAwayFromLatest = false
    @State private var isAtLatest = true
    @State private var pendingImage: Data?
    private let headerClearance: CGFloat = 97
    #if DEBUG && targetEnvironment(simulator)
    @State private var previewMutationApplied = false
    @State private var previewReplyExpanded = false
    @State private var previewUserSent = false
    #endif

    var body: some View {
        VStack(spacing: 0) {
            ZStack(alignment: .top) {
                messages.frame(maxWidth: horizontalSizeClass == .regular ? .infinity : 440)
                if !chat.messages.isEmpty {
                    VStack(spacing: 0) {
                        ChatHeaderFade().frame(height: 176)
                        Spacer(minLength: 0)
                    }
                    .ignoresSafeArea(edges: .top)
                    .allowsHitTesting(false)
                }
                header
            }
            composerArea.padding(.top, 10)
                .anchorPreference(key: ChatComposerBoundsKey.self, value: .bounds) { $0 }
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
            pendingImage = nil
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
            #if DEBUG && targetEnvironment(simulator)
            ChatTaskPreviews.seedSimulator(chat, context: context)
            if ProcessInfo.processInfo.arguments.contains("-arcaChatPendingPhoto") {
                pendingImage = ChatTaskPreviews.attachmentFixture()
            }
            #endif
            voice.onAutoFinish = { text in
                chat.draftText = text
                sendDraft()
            }
        }
        .sheet(isPresented: $showConversations) {
            conversationsSheet
        }
        #if DEBUG && targetEnvironment(simulator)
        .task {
            if ProcessInfo.processInfo.arguments.contains("-arcaChatFocus") {
                await Task.yield()
                inputFocused = true
            }
        }
        #endif
    }

    // MARK: - Header

    private var companionName: String { HatchedCompanion.load()?.name ?? "Arca" }

    private var header: some View {
        ArcaFloatingHeader {
            ArcaHeaderRoundButton(label: L("대화 목록", "Conversations")) {
                inputFocused = false
                showConversations = true
            }
        } center: {
            ArcaHeaderIdentity(name: companionName) {
                ChatHeaderPetAvatar(thinking: chat.isThinking, listening: voice.isListening)
            }
                .allowsHitTesting(false)
        } trailing: {
            ArcaHeaderCapsuleButton(title: L("새 대화", "New"), action: startNewChat)
                .accessibilityLabel(L("새 대화", "New chat"))
        }
        .padding(.horizontal, 16)
        .padding(.top, 6)
    }

    // MARK: - Messages

    private var messages: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                if chat.isThinking && chat.messages.last?.isPending != true {
                    HStack(spacing: 8) {
                        DotLoader(size: 14, color: ArcaTheme.ember)
                        Text(L("생각 중…", "Thinking…"))
                            .arcaTypography(size: 13, lineHeight: 16)
                            .foregroundStyle(ArcaTheme.mute)
                    }
                    .scaleEffect(x: 1, y: -1)
                }
                ForEach(datedMessages.reversed()) { row in
                    VStack(spacing: 9) {
                        if let date = row.sectionDate {
                            Text(ChatTimestamp.label(date))
                                .arcaTypography(size: 12, lineHeight: 18)
                                .foregroundStyle(ArcaTheme.faint)
                                .frame(maxWidth: .infinity)
                        }
                        ChatBubbleView(message: row.message, compact: true, showFace: false)
                    }
                    .scaleEffect(x: 1, y: -1)
                    .accessibilityElement(children: .contain)
                    .accessibilitySortPriority(row.sortPriority)
                }
            }
            .frame(maxWidth: horizontalSizeClass == .regular ? 408 : .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity)
            .padding(.bottom, headerClearance)
        }
        // Offset zero is the latest turn, even before older rows are measured.
        .defaultScrollAnchor(.top)
        .scrollPosition($scrollPosition)
        .onScrollGeometryChange(for: ScrollEdges.self) { geometry in
            let offset = geometry.contentOffset.y + geometry.contentInsets.top
            return ScrollEdges(atLatest: offset <= 1, showsLatestButton: offset > 44)
        } action: { _, edges in
            isAtLatest = edges.atLatest
            isAwayFromLatest = edges.showsLatestButton
        }
        .scaleEffect(x: 1, y: -1)
        .overlay {
            if chat.messages.isEmpty {
                emptyState
                    .frame(maxWidth: horizontalSizeClass == .regular ? 440 : .infinity)
                    .padding(.top, headerClearance)
            }
        }
        .overlay(alignment: .bottom) {
            if !isAtLatest && !chat.messages.isEmpty {
                ChatHeaderFade().frame(height: 32)
                    .scaleEffect(x: 1, y: -1)
                    .allowsHitTesting(false)
            }
        }
        .overlay(alignment: .bottomTrailing) {
            if isAwayFromLatest && !chat.messages.isEmpty {
                Button {
                    withAnimation(.easeOut(duration: 0.2)) { scrollPosition.scrollTo(y: 0) }
                } label: {
                    Image(systemName: "chevron.down")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(ArcaTheme.ink)
                        .frame(width: 33, height: 33)
                        .arcaGlass(radius: 16.5, floating: true)
                        .padding(5.5)
                        .contentShape(Rectangle())
                        .padding(-5.5)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(L("최근 메시지로 이동", "Scroll to latest message"))
                .padding(.trailing, 13)
                .padding(.bottom, 1)
                .frame(maxWidth: horizontalSizeClass == .regular ? 440 : .infinity, alignment: .trailing)
                .frame(maxWidth: .infinity)
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .simultaneousGesture(TapGesture().onEnded { inputFocused = false })
        .id(chat.conversationId)
        .onChange(of: chat.conversationId) {
            scrollPosition.scrollTo(y: 0)
            isAwayFromLatest = false
            isAtLatest = true
        }
        #if DEBUG && targetEnvironment(simulator)
        .onChange(of: isAwayFromLatest) { _, away in
            if away && !previewUserSent && ProcessInfo.processInfo.arguments.contains("-arcaChatSendFromOlder") {
                previewUserSent = true
                chat.appendPreviewUserMessage()
                revealLatest()
            }
        }
        .onScrollGeometryChange(for: CGFloat.self) { $0.contentSize.height } action: { _, height in
            let offset = UserDefaults.standard.double(forKey: "arcaChatScrollOffset")
            let expandsReply = ProcessInfo.processInfo.arguments.contains("-arcaChatExpandPreview")
            if previewMutationApplied {
                if expandsReply && !previewReplyExpanded {
                    previewReplyExpanded = true
                    chat.expandPreviewMessage()
                }
                return
            }
            guard !chat.messages.isEmpty, height > max(headerClearance, offset) else { return }
            previewMutationApplied = true
            if offset > 0 { scrollPosition.scrollTo(y: offset) }
            if expandsReply || ProcessInfo.processInfo.arguments.contains("-arcaChatAppendPreview") {
                chat.appendPreviewMessage()
            }
        }
        #endif
    }

    private struct DatedMessage: Identifiable {
        let message: ChatMessage
        let sectionDate: Date?
        let sortPriority: Double
        var id: UUID { message.id }
    }

    private var datedMessages: [DatedMessage] {
        let snapshot = chat.messages
        let dates = chat.messageDates
        var previous: Date?
        return snapshot.enumerated().map { index, message in
            let date = dates[message.id]
            let startsSection = date.map { date in
                previous.map { !Calendar.current.isDate(date, inSameDayAs: $0)
                    || date.timeIntervalSince($0) >= 30 * 60 } ?? true
            } ?? false
            previous = date
            return DatedMessage(message: message, sectionDate: startsSection ? date : nil,
                                sortPriority: Double(snapshot.count - index))
        }
    }

    private struct ScrollEdges: Equatable {
        let atLatest: Bool
        let showsLatestButton: Bool
    }

    // MARK: - Empty state

    /// Centered by the scroll view's overlay, clear of the composer inset.
    private var emptyState: some View {
        VStack(spacing: 14) {
            if !inputFocused {
                ChatEmptyPet(onTap: { Task { await beginVoiceTurn() } })
                    .accessibilityElement()
                    .accessibilityLabel(L("아카에게 말하기", "Talk to Arca"))
                    .accessibilityAddTraits(.isButton)
                    .accessibilityAction { Task { await beginVoiceTurn() } }
            }
            Text(L("무엇이든 물어보세요", "Ask anything"))
                .arcaText(.title2)
                .foregroundStyle(ArcaTheme.ink)
            VStack(spacing: 8) {
                ForEach(ChatStarters.prompts, id: \.self) { prompt in
                    Button {
                        chat.draftText = prompt
                        sendDraft()
                    } label: {
                        ChatStarterChip(prompt: prompt)
                            .frame(maxWidth: .infinity, alignment: .center)
                    }
                    .buttonStyle(.arcaPress)
                }
            }
        }
        .padding(.horizontal, 16)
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
                attachment: pendingImage,
                onMic: {
                    UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                    if voice.isListening {
                        endVoiceTurn()
                    } else {
                        Task { await beginVoiceTurn() }
                    }
                },
                onSend: {
                    if pendingImage == nil && chat.draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        Task { await beginVoiceTurn() }
                    } else {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        voice.voiceRepliesOn = false
                        sendDraft()
                    }
                },
                onImage: { [session = chat] data in
                    guard session === chat else { return }
                    voice.stopSpeaking()
                    pendingImage = data
                    inputFocused = true
                },
                onRemoveImage: { pendingImage = nil }
            )
            .frame(maxWidth: .infinity)
        }
        .padding(.horizontal, 24)
        .padding(.bottom, 10)
        .animation(.easeOut(duration: 0.2), value: voice.isListening)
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
        sendDraft()
    }

    private func sendDraft() {
        if let image = pendingImage {
            chat.send(image: image)
            pendingImage = nil
        } else {
            chat.send()
        }
        revealLatest()
    }

    private func revealLatest() {
        scrollPosition.scrollTo(y: 0)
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
                title: title.isEmpty ? L("제목 없는 대화", "Untitled chat") : title,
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
                                        HStack {
                                            Text(conversation.title).lineLimit(1)
                                            if conversation.id == chat.conversationId {
                                                Image(systemName: "checkmark")
                                                    .accessibilityHidden(true)
                                            }
                                        }
                                        HStack(spacing: 4) {
                                            Text(L("대화 \(conversation.count)번", "\(conversation.count) \(conversation.count == 1 ? "turn" : "turns")"))
                                            Text(conversation.lastAt, style: .relative)
                                        }
                                        .arcaTypography(size: 13, lineHeight: 16)
                                        .foregroundStyle(ArcaTheme.mute)
                                    }
                                }
                            }
                            .buttonStyle(.plain)
                            .accessibilityElement(children: .combine)
                            .accessibilityAddTraits(conversation.id == chat.conversationId ? .isSelected : [])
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
        pendingImage = nil
        chat = ChatSession()
        inputFocused = true
    }

    private func openConversation(_ id: String) {
        guard id != chat.conversationId else { return }
        chat.endConversation()
        pendingImage = nil
        let next = ChatSession(conversationId: id)
        next.restore(from: log.filter { $0.conversationId == id })
        chat = next
        voice.stopSpeaking()
    }
}

private struct ConversationSummary: Identifiable {
    let id: String
    let title: String
    let lastAt: Date
    let count: Int
}

#endif
