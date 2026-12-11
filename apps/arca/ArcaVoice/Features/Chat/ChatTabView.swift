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
    @Binding var fallbackDraft: String?
    var onWorld: () -> Void = {}
    var onSettings: () -> Void = {}
    @Query(sort: \ChatLogEntry.createdAt, order: .forward) private var log: [ChatLogEntry]
    @State private var chat = ChatSession()
    @State private var voice = VoiceTalk()
    @State private var projects = ChatProjectsStore.shared

    var body: some View {
        let entries = log
        // The persisted history stays live while the drawer is closed. Keep its
        // snapshot out of the view that updates as the drawer follows the finger.
        ChatTabContent(log: entries, chat: $chat, voice: voice, projects: projects, fallbackDraft: $fallbackDraft,
                       onWorld: onWorld, onSettings: onSettings)
            .onChange(of: entries.map(ChatSidebarLogSnapshot.init), initial: true) { _, snapshot in
                projects.refresh(fromSnapshot: snapshot)
            }
            .task {
                // Land on the chat left open last, or the main chat with Arca on the first
                // launch (or when that chat is gone), never an empty scratch thread.
                guard !SidebarFixtureMode.isActive, chat.messages.isEmpty,
                      !PhoneChatStorage.isLocal(chat.conversationId) else { return }
                let id = PhoneLastSpot.chatToOpen(saved: PhoneLastSpot.load()?.chat, main: PhoneChatStorage.mainID,
                                                  exists: { id in log.contains { $0.conversationId == id } })
                let next = ChatSession(conversationId: id)
                next.restore(from: log.filter { $0.conversationId == id })
                chat = next
            }
            .onChange(of: chat.conversationId) { _, id in
                guard !SidebarFixtureMode.isActive else { return }
                PhoneLastSpot.update { $0.chat = id }
            }
    }
}

private struct ChatTabContent: View {
    let log: [ChatLogEntry]
    @Binding var chat: ChatSession
    let voice: VoiceTalk
    let projects: ChatProjectsStore
    @Binding var fallbackDraft: String?
    let onWorld: () -> Void
    let onSettings: () -> Void
    @State private var link = PhoneMacLink.shared
    @Environment(\.modelContext) private var context
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @FocusState private var inputFocused: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// 0 = closed, 1 = open; follows the finger while dragging.
    @State private var drawerProgress: CGFloat = 0
    @State private var drawerDragStart: CGFloat?
    @GestureState private var drawerGestureActive = false
    @State private var scrollPosition = ScrollPosition(y: 0)
    @State private var isAwayFromLatest = false
    @State private var isAtLatest = true
    @State private var pendingImage: Data?
    @State private var voiceReplySession: ChatSession?
    @State private var savedRecording: RecordingSession?
    private var recording: RecordingCoordinator { AppServices.shared.coordinator }
    private var headerClearance: CGFloat { link.showsMac || chat.isOnDeviceConversation ? 119 : 97 }
    #if DEBUG && targetEnvironment(simulator)
    @State private var previewMutationApplied = false
    @State private var previewReplyExpanded = false
    @State private var previewUserSent = false
    #endif

    var body: some View {
        GeometryReader { proxy in
            let width = min(proxy.size.width * 0.84, 360)
            ZStack(alignment: .leading) {
                if drawerProgress > 0 {
                    PhoneMacDrawer(link: link, ownerName: SidebarFixtureMode.isActive
                                        ? (UserDefaults.standard.string(forKey: "ownerName") ?? "Arca")
                                        : (AppServices.shared.ownerDisplayName.isEmpty
                                            ? AppServices.shared.ownerName : AppServices.shared.ownerDisplayName),
                                   phoneSelected: link.showsMac ? nil : chat.conversationId,
                                   onOpenMac: { thread in closeDrawer(); openMac(thread) },
                                   onNewMac: { closeDrawer(); startNewMacChat() },
                                   onOpenPhone: { id in closeDrawer(); openPhone(id) },
                                   onNewPhone: { closeDrawer(); startNewChat(onIPhone: true) },
                                   onWorld: { closeDrawer(); onWorld() },
                                   onSettings: { closeDrawer(); onSettings() },
                                   store: projects)
                        .frame(width: width)
                        .frame(maxHeight: .infinity)
                        .background(ArcaTheme.bg)
                        .offset(x: (drawerProgress - 1) * width * 0.25)
                        .accessibilityHidden(drawerProgress < 1)
                        .accessibilityAddTraits(.isModal)
                }
                chatBody
                    .clipShape(RoundedRectangle(cornerRadius: drawerProgress > 0 ? 28 : 0, style: .continuous))
                    .shadow(color: .black.opacity(0.10 * drawerProgress), radius: 18, x: -4)
                    .overlay {
                        // Keep the closing gesture attached even if the finger has
                        // already moved the drawer fully closed before lifting.
                        if drawerProgress > 0 || (drawerDragStart ?? 0) > 0 {
                            ArcaTheme.bg.opacity(0.55 * drawerProgress)
                                .clipShape(RoundedRectangle(cornerRadius: 28, style: .continuous))
                                .contentShape(Rectangle())
                                .onTapGesture { closeDrawer() }
                                .gesture(drawerDrag(width: width))
                                .accessibilityElement()
                                .accessibilityLabel(L("대화로 돌아가기", "Back to chat"))
                                .accessibilityAddTraits(.isButton)
                                .accessibilityAction { closeDrawer() }
                                .accessibilityHidden(drawerProgress == 0)
                        }
                    }
                    .offset(x: drawerProgress * width)
                // Left-edge swipe opens, like going back a page.
                if (drawerDragStart ?? drawerProgress) == 0 {
                    Color.clear
                        .frame(width: 20)
                        .frame(maxHeight: .infinity)
                        .contentShape(Rectangle())
                        .gesture(drawerDrag(width: width))
                        .accessibilityHidden(true)
                }
            }
        }
        .onChange(of: fallbackDraft, initial: true) { _, draft in
            guard let draft else { return }
            fallbackDraft = nil
            guard !draft.isEmpty else {
                startNewChat(onIPhone: true)
                return
            }
            // World's prompts go to the Arca you are talking to.
            if link.showsMac { link.send(draft) } else { sendOnIPhone(draft, image: nil) }
        }
        .onChange(of: drawerGestureActive) { _, active in
            // Unlike onEnded, gesture state also resets when the system cancels.
            guard !active, let start = drawerDragStart else { return }
            drawerDragStart = nil
            withAnimation(drawerAnimation) { drawerProgress = start }
        }
        #if DEBUG && targetEnvironment(simulator)
        .task {
            let args = ProcessInfo.processInfo.arguments
            if args.contains("-arcaSidebarFixture") { ChatSidebarFixtures.seed(context: context) }
            if args.contains("-arcaDrawerOpen") {
                try? await Task.sleep(for: .milliseconds(600))
                openDrawer()
            }
            if args.contains("-arcaSidebarSuggest") {
                let entries = ChatSidebarFixtures.seedSuggestion(context: context)
                let next = ChatSession(conversationId: ChatSidebarFixtures.suggestionConversationId)
                next.restore(from: entries)
                stopConversationVoice()
                chat = next
            }
            if let i = args.firstIndex(of: "-arcaOpenConversation"), args.indices.contains(i + 1) {
                try? await Task.sleep(for: .milliseconds(600))
                openConversation(args[i + 1])
            }
        }
        #endif
    }

    // MARK: - Drawer

    private var drawerAnimation: Animation {
        reduceMotion ? .easeOut(duration: 0.15) : .spring(response: 0.36, dampingFraction: 0.86)
    }

    private func openDrawer() {
        inputFocused = false
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        withAnimation(drawerAnimation) { drawerProgress = 1 }
    }

    private func closeDrawer() {
        withAnimation(drawerAnimation) { drawerProgress = 0 }
    }

    private func drawerDrag(width: CGFloat) -> some Gesture {
        DragGesture(minimumDistance: 12, coordinateSpace: .global)
            .updating($drawerGestureActive) { _, active, _ in active = true }
            .onChanged { value in
                guard abs(value.translation.width) > abs(value.translation.height) else { return }
                let start = drawerDragStart ?? drawerProgress
                if drawerDragStart == nil {
                    drawerDragStart = start
                    inputFocused = false
                }
                drawerProgress = min(1, max(0, start + value.translation.width / width))
            }
            .onEnded { value in
                guard drawerDragStart != nil else { return }
                drawerDragStart = nil
                let projected = drawerProgress + (value.predictedEndTranslation.width - value.translation.width) / width
                if projected > 0.5 {
                    if drawerProgress < 1 { UIImpactFeedbackGenerator(style: .light).impactOccurred() }
                    withAnimation(drawerAnimation) { drawerProgress = 1 }
                } else {
                    closeDrawer()
                }
            }
    }

    private var chatBody: some View {
        VStack(spacing: 0) {
            ZStack(alignment: .top) {
                if link.showsMac {
                    PhoneMacThreadView(link: link, headerClearance: headerClearance)
                        .frame(maxWidth: horizontalSizeClass == .regular ? .infinity : 440)
                } else {
                    messages.frame(maxWidth: horizontalSizeClass == .regular ? .infinity : 440)
                }
                if !chat.messages.isEmpty || link.showsMac {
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
        .sheet(item: $savedRecording) { session in
            SessionDetailView(session: session, onClose: { savedRecording = nil })
        }
        .alert(L("녹음을 시작하지 못했어요", "Couldn't start recording"), isPresented: Binding(
            get: { recording.errorMessage != nil },
            set: { if !$0 { recording.errorMessage = nil } }
        )) {
            Button(L("확인", "OK")) { recording.errorMessage = nil }
        } message: {
            Text(recording.errorMessage ?? "")
        }
        .onDisappear {
            stopConversationVoice()
            chat.endConversation()
        }
        // Speak replies aloud while in a voice back-and-forth.
        .onChange(of: voiceReplyUpdate) { previous, current in
            guard previous.session === current.session, voiceReplySession === chat, !voice.isListening,
                  let reply = latestFinishedAssistantReply else { return }
            voice.speak(reply.displayText)
        }
        // arca://talk (island or Action Button) can arrive before Chat mounts.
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
            stopConversationVoice()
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
                    pendingImage = data
                    chat.draftText = note.userInfo?["text"] as? String ?? ""
                    sendDraft()
                } else if let text = note.userInfo?["text"] as? String {
                    chat.draftText = text
                    sendDraft()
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
        #if DEBUG && targetEnvironment(simulator)
        .onAppear {
            ChatTaskPreviews.seedSimulator(chat, context: context)
            if ProcessInfo.processInfo.arguments.contains("-arcaChatPendingPhoto") {
                pendingImage = ChatTaskPreviews.attachmentFixture()
            }
        }
        .task(id: voice.isListening) {
            guard VoiceTalk.scriptedDelay != nil, voice.isListening else { return }
            let args = ProcessInfo.processInfo.arguments
            if args.contains("-arcaVoiceFixtureShare") {
                NotificationCenter.default.post(name: .arcaChatWithShare, object: nil,
                                                userInfo: ["conversationId": "sidebar-fixture-sk"])
            }
            if args.contains("-arcaVoiceFixtureOverlap") {
                chat.finishVoiceReplyFixture(holdPostReplyWork: holdsVoiceFixtureWork)
            }
        }
        .task(id: chat.draftText) {
            let args = ProcessInfo.processInfo.arguments
            if VoiceTalk.scriptedDelay != nil, chat.draftText == VoiceTalk.scriptedWords,
               args.contains("-arcaVoiceFixtureStream") {
                await chat.playVoiceReplyFixture(waitForNextUtterance: args.contains("-arcaVoiceFixtureOverlap"),
                                                 holdPostReplyWork: holdsVoiceFixtureWork)
            }
        }
        .task {
            if ProcessInfo.processInfo.arguments.contains("-arcaChatFocus") {
                await Task.yield()
                inputFocused = true
            }
        }
        #endif
    }

    // MARK: - Header

    private var companionName: String {
        SidebarFixtureMode.isActive ? "Arca" : HatchedCompanion.load()?.name ?? "Arca"
    }

    /// The open Mac thread's title under the header; none for the main chat.
    private var macThreadTitle: String? {
        if link.drafting { return L("새 대화", "New chat") }
        guard let thread = link.openThread, thread.main != true, !PhoneLastSpot.isMacMainTitle(thread.title) else { return nil }
        return thread.title
    }

    private var header: some View {
        ArcaFloatingHeader(wingWidth: 126) {
            ArcaHeaderRoundButton(label: L("대화 목록", "Conversations")) {
                openDrawer()
            }
            #if DEBUG && targetEnvironment(simulator)
            .accessibilityValue(Text(verbatim: scriptedSpeechMarker), isEnabled: VoiceTalk.scriptedDelay != nil)
            #endif
        } center: {
            ArcaHeaderIdentity(name: companionName) {
                ChatHeaderPetAvatar(thinking: chat.isThinking || link.streaming, listening: voice.isListening)
            }
            .overlay(alignment: .bottom) {
                if link.showsMac {
                    PhoneMacStatusChip(state: link.state, title: macThreadTitle).offset(y: 16)
                } else if chat.isOnDeviceConversation {
                    PhoneChatSourceChip(onIPhone: true).offset(y: 16)
                }
            }
            .allowsHitTesting(false)
        } trailing: {
            HStack(spacing: 8) {
                NoticeBellButton(floating: true)
                ArcaHeaderCapsuleButton(title: L("새 대화", "New"), action: {
                    if link.isLinked { startNewMacChat() } else { startNewChat(onIPhone: true) }
                })
                .accessibilityLabel(L("새 대화", "New chat"))
            }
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
                Button(action: toggleRecording) {
                    Image("ArcaCurrentCharacter")
                        .resizable()
                        .scaledToFit()
                        .frame(width: 176, height: 176)
                        .frame(width: 240, height: 196)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(recording.controlPhase == .starting || recording.controlPhase == .stopping)
                .accessibilityIdentifier("chat-home-record")
                .accessibilityLabel(recording.phase == .recording
                    ? L("녹음 끝내기", "Stop recording") : L("녹음 시작", "Start recording"))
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
            if chat.messages.isEmpty, !inputFocused, !link.showsMac {
                ActionButtonCard().padding(.horizontal, 16)
            }
            if !link.showsMac, let suggestion = offeredSuggestion {
                // Messages sit 16 pt in, the composer 24: line the card up
                // with the bubbles above it.
                ChatProjectSuggestionBar(conversationId: chat.conversationId, suggestion: suggestion)
                    .padding(.horizontal, -8)
            }
            if recording.controlPhase != .idle {
                recordingBar
            } else if voice.isListening {
                listeningBar
            } else if let notice = voice.notice {
                Text(notice)
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 4)
                    .transition(.opacity)
            }
            #if DEBUG && targetEnvironment(simulator)
            if holdsVoiceFixtureWork, chat.isThinking, chat.messages.last?.isPending == false {
                Button(L("테스트 작업 끝내기", "Finish scripted work"), action: chat.finishVoiceFixtureWork)
                    .accessibilityIdentifier("voice-fixture-finish-work")
            }
            #endif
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
                        voiceReplySession = nil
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
        .animation(reduceMotion ? nil : .spring(response: 0.3, dampingFraction: 0.9), value: offeredSuggestion)
    }

    /// The inline "put this chat in a project?" offer, while it applies.
    private var offeredSuggestion: ChatTopicMatcher.Suggestion? {
        guard !chat.isThinking, let last = chat.messages.last, last.role == .assistant, !last.isPending else { return nil }
        let userTurns = chat.messages.count { $0.role == .user }
        guard projects.shouldOffer(chat.conversationId, userTurns: userTurns, hasReply: true) else { return nil }
        return projects.suggestions[chat.conversationId]
    }

    // MARK: - Voice turn

    private struct VoiceReplyUpdate: Equatable {
        let session: ChatSession
        let messageID: UUID?

        static func == (lhs: Self, rhs: Self) -> Bool {
            lhs.session === rhs.session && lhs.messageID == rhs.messageID
        }
    }

    private var voiceReplyUpdate: VoiceReplyUpdate {
        VoiceReplyUpdate(session: chat, messageID: latestFinishedAssistantReply?.id)
    }

    private var latestFinishedAssistantReply: ChatMessage? {
        guard let last = chat.messages.last,
              last.role == .assistant, !last.isPending else { return nil }
        return last
    }

    #if DEBUG && targetEnvironment(simulator)
    private var holdsVoiceFixtureWork: Bool {
        VoiceTalk.scriptedDelay != nil && ProcessInfo.processInfo.arguments.contains("-arcaVoiceFixturePostReplyWork")
    }

    private var scriptedSpeechMarker: String {
        holdsVoiceFixtureWork ? "\(voice.scriptedSpeechCount): \(voice.scriptedSpokenText)" : voice.scriptedSpokenText
    }
    #endif

    private var recordingBar: some View {
        HStack(spacing: 8) {
            switch recording.controlPhase {
            case .starting:
                ProgressView().controlSize(.small)
                Text(L("녹음 시작 중", "Starting recording"))
            case .recording:
                switch recording.captureHealth {
                case .capturing:
                    Image(systemName: "record.circle.fill").foregroundStyle(ArcaTheme.ember)
                    Text(L("녹음 중", "Recording"))
                    if let startedAt = recording.startedAt {
                        Text(startedAt, style: .timer).monospacedDigit()
                    }
                case .interrupted(let reason), .stopped(let reason):
                    Label(reason, systemImage: "pause.circle.fill")
                }
                Spacer()
                Button(action: toggleRecording) {
                    Image(systemName: "stop.fill")
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(L("녹음 끝내기", "Stop recording"))
                .accessibilityIdentifier("chat-record-stop")
            case .stopping:
                ProgressView().controlSize(.small)
                Text(L("녹음 저장 중", "Saving recording"))
            case .idle:
                EmptyView()
            }
        }
        .arcaText(.body)
        .foregroundStyle(ArcaTheme.ink)
        .padding(.horizontal, 12)
        .frame(minHeight: 44)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 16))
        .accessibilityIdentifier("chat-recording-status")
    }

    private func toggleRecording() {
        let services = AppServices.shared
        switch RecordingControl.decide(.toggle, phase: recording.controlPhase, lastStopAt: recording.lastStopAt) {
        case .start:
            stopConversationVoice()
            services.startRecording()
        case .stop:
            Task { savedRecording = await services.stopRecordingNow(openInLibrary: false) }
        case .stopAfterStart, .cleanUpOnly, .ignore:
            break
        }
    }

    private func beginVoiceTurn() async {
        #if DEBUG && targetEnvironment(simulator)
        guard !SidebarFixtureMode.isActive || VoiceTalk.scriptedDelay != nil else { return }
        #else
        guard !SidebarFixtureMode.isActive else { return }
        #endif
        guard recording.controlPhase == .idle, !voice.isListening else { return }
        voiceReplySession = chat
        voice.onAutoFinish = { [session = chat] text in
            voice.onAutoFinish = nil
            guard session === chat else { return }
            chat.draftText = text
            sendDraft()
        }
        await voice.startListening()
    }

    private func stopConversationVoice() {
        voiceReplySession = nil
        voice.onAutoFinish = nil
        voice.stopListening()
        voice.stopSpeaking()
    }

    private func endVoiceTurn() {
        voice.onAutoFinish = nil
        let text = voice.stopListening()
        guard !text.isEmpty else { return }
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        chat.draftText = text
        sendDraft()
    }

    /// A Mac thread takes the message (now, or from the outbox when the Mac is back); the phone's
    /// own chat stays in its local history, including photos.
    private func sendDraft() {
        guard !SidebarFixtureMode.isActive, !chat.isThinking,
              ArcaVoiceApp.activeAccountId == AccountStore.currentAccountId() else { return }
        let text = chat.draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        let image = pendingImage
        guard !text.isEmpty || image != nil else { return }
        if PhoneChatRoute.usesMacThread(isShowingMac: link.showsMac, hasImage: image != nil) {
            guard !link.streaming else { return }
            chat.draftText = ""
            link.send(text)
            return
        }
        sendOnIPhone(text, image: image)
    }

    private func sendOnIPhone(_ text: String, image: Data?) {
        let allowsCloud = true // phone-side answers always prefer the cloud; Apple Intelligence is the offline fallback
        if link.showsMac { openPhone(PhoneChatStorage.mainID) }
        if !chat.isOnDeviceConversation {
            let wasVoice = voiceReplySession === chat
            chat.endConversation()
            chat = ChatSession(conversationId: PhoneChatStorage.makeID())
            voiceReplySession = wasVoice ? chat : nil
        }
        chat.draftText = text
        if chat.sendOnPhone(text, image: image, allowsCloud: allowsCloud) {
            pendingImage = nil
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

    private func startNewChat(onIPhone: Bool = false) {
        if link.showsMac { link.open(nil) }
        stopConversationVoice()
        chat.endConversation()
        pendingImage = nil
        chat = onIPhone ? ChatSession(conversationId: PhoneChatStorage.makeID()) : ChatSession()
        inputFocused = true
    }

    // MARK: - Mac threads

    private func openMac(_ thread: RelayThread) {
        stopConversationVoice()
        pendingImage = nil
        link.open(thread)
        PhoneLastSpot.update { $0.phoneChat = false }
    }

    private func startNewMacChat() {
        stopConversationVoice()
        pendingImage = nil
        link.startNewThread()
        PhoneLastSpot.update { $0.phoneChat = false }
        inputFocused = true
    }

    /// The phone's own chat: leaves the Mac thread, then opens the phone conversation.
    private func openPhone(_ id: String) {
        if link.showsMac { link.open(nil) }
        PhoneLastSpot.update { $0.phoneChat = true }
        if id != chat.conversationId || chat.messages.isEmpty { forceOpenConversation(id) }
    }

    private func forceOpenConversation(_ id: String) {
        stopConversationVoice()
        chat.endConversation()
        pendingImage = nil
        let next = ChatSession(conversationId: id)
        next.restore(from: log.filter { $0.conversationId == id })
        chat = next
    }

    private func openConversation(_ id: String) {
        guard id != chat.conversationId else { return }
        stopConversationVoice()
        chat.endConversation()
        pendingImage = nil
        let next = ChatSession(conversationId: id)
        next.restore(from: log.filter { $0.conversationId == id })
        chat = next
    }
}

#endif
