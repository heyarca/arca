import Foundation
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import FoundationModels
#endif

/// A live conversation with ARCA — anchored in the Mac's notch or the iPhone
/// chat tab. Holds the message history, drives Claude turns with long-term
/// memory injected, and (on macOS) can delegate browser tasks to Codex.
@MainActor
@Observable
final class ChatSession {
    let conversationId: String
    private(set) var messages: [ChatMessage] = [] {
        didSet {
            for message in messages where messageDates[message.id] == nil {
                messageDates[message.id] = Date()
            }
        }
    }
    private(set) var messageDates: [UUID: Date] = [:]
    /// Turns (and routing looks) in flight. Never gates sending — a new
    /// message is taken while earlier ones are still being answered.
    private var inFlight = 0
    var isThinking: Bool { inFlight > 0 }
    /// A browser task ARCA proposed and is waiting to run (nil = none pending).
    private(set) var proposedBrowserTask: String?
    private(set) var codexRunning = false
    var draftText: String = ""
    /// Guards duplicate memory extraction when a chat surface closes twice.
    @ObservationIgnored private var memoriesExtracted = false
    @ObservationIgnored private var hasNewTurns = false
    /// Extra grounding that rides every turn's system prompt — e.g. the full
    /// meeting record when this chat is scoped to one session. Built at the
    /// start of each turn, so a turn sees the record as it is now.
    /// Its argument is true when this reply can call `edit_meeting_note`.
    @ObservationIgnored private var contextBlock: (@MainActor (_ noteToolOffered: Bool) -> String)?
    /// The meeting note this chat may change through `edit_meeting_note`.
    @ObservationIgnored private var noteStore: (any MeetingNoteStore)?
    /// Note edits made during each assistant turn, by message id. Kept for the
    /// open chat only; the reply text is what persists.
    private(set) var noteEdits: [UUID: [MeetingNoteEditReceipt]] = [:]

    @ObservationIgnored private let isFixture: Bool
    #if os(iOS)
    @ObservationIgnored private lazy var onDeviceChat = OnDeviceChat()
    var isOnDeviceConversation: Bool { PhoneChatStorage.isLocal(conversationId) }
    #endif

    private var canSend: Bool {
        !isFixture && ArcaVoiceApp.activeAccountId == AccountStore.currentAccountId()
    }

    init(conversationId: String = UUID().uuidString, isFixture: Bool = SidebarFixtureMode.isActive) {
        self.conversationId = conversationId
        self.isFixture = isFixture
        guard canSend else { return }
        // Server memory is fetched once per conversation, off the turn path;
        // turns read the cache so a slow network never delays a reply.
        if BrainClient.isAvailable {
            Task.detached(priority: .utility) { await BrainClient.refreshContext() }
        }
        // A meeting that finished while no chat was open still gets its say.
        Task { @MainActor [weak self] in self?.takeMeetingProposals() }
        NotificationCenter.default.addObserver(forName: .arcaMeetingTasks, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.takeMeetingProposals() }
        }
    }

    /// "회의에서 나온 일 4개 — 맡길까?" with one card per item.
    private func takeMeetingProposals() {
        for proposal in TaskEngine.shared.takeMeetingProposals() {
            let text = L("‘\(proposal.meeting)’ 회의에서 나온 일 \(proposal.taskIDs.count)개 — 맡길까요?",
                         "\(proposal.taskIDs.count) things came out of ‘\(proposal.meeting)’ — want me on them?")
            messages.append(ChatMessage(role: .assistant, parts: [.text(text)] + proposal.taskIDs.map { .task($0) }))
            persist(role: "assistant", text: text, taskIDs: proposal.taskIDs)
        }
    }

    /// Scopes this conversation to a specific record (a meeting, a day log…):
    /// the block is rebuilt and injected into the system prompt on every turn.
    /// With a note store, ARCA can also change that meeting's note.
    func attachContext(_ block: @escaping @MainActor (_ noteToolOffered: Bool) -> String,
                       noteStore: (any MeetingNoteStore)? = nil) {
        contextBlock = block
        self.noteStore = noteStore
    }

    /// Puts the note back as it was before one edit, and says so in the
    /// thread, so the next turn and a reopened chat both know.
    func undoNoteEdit(_ receiptID: UUID, in messageID: UUID) {
        guard let noteStore, var receipts = noteEdits[messageID],
              let index = receipts.firstIndex(where: { $0.id == receiptID }) else { return }
        let undone = MeetingNoteEditTool.undo(&receipts[index], store: noteStore)
        noteEdits[messageID] = receipts
        guard undone, case .undone(let changes) = receipts[index].state else { return }
        let counts = MeetingNoteEditTool.lineCounts(changes)
        let text = L("노트를 고치기 전으로 되돌렸어요. (\(counts))", "Put the note back as it was before that change. (\(counts))")
        messages.append(ChatMessage(role: .assistant, parts: [.text(text)]))
        persist(role: "assistant", text: text)
    }

    func canUndoNoteEdit(_ receipt: MeetingNoteEditReceipt) -> Bool {
        receipt.canUndo(current: noteStore?.load())
    }

    /// The OpenAI fallback has no tools, so it must not be told to use one,
    /// and it must not deny an edit Claude already made in this turn.
    private func noteInstruction(toolOffered: Bool, liveID: UUID) -> String {
        guard noteStore != nil else { return "" }
        return "\n\n" + MeetingNoteEditTool.instruction(toolOffered: toolOffered,
                                                        madeThisTurn: noteEdits[liveID] ?? [])
    }

    private func editNote(inputJSON: String, liveID: UUID) -> (summary: String, result: String, ok: Bool) {
        guard let noteStore else {
            return (L("이 대화에서는 노트를 고칠 수 없어요", "This chat can't change a note"), "No meeting note in this chat.", false)
        }
        let outcome = MeetingNoteEditTool.run(inputJSON: inputJSON, store: noteStore,
                                              earlierThisTurn: noteEdits[liveID] ?? [])
        if let receipt = outcome.receipt {
            noteEdits[liveID, default: []].append(receipt)
        }
        return (outcome.summary, outcome.result, outcome.ok)
    }

    func restore(from entries: [ChatLogEntry]) {
        let ordered = entries.sorted { $0.createdAt < $1.createdAt }
        messageDates = [:]
        messages = ordered.map { entry in
            var parts: [ChatMessage.Part] = []
            if let data = entry.imageData {
                parts.append(.image(data))
            }
            if !entry.text.isEmpty {
                parts.append(.text(entry.text))
            }
            parts += entry.taskIDs.map { .task($0) }
            if parts.isEmpty {
                parts.append(.text(" "))
            }
            return ChatMessage(
                role: PhoneChatStorage.isUserRole(entry.roleRaw) ? .user : .assistant,
                parts: parts
            )
        }
        messageDates = Dictionary(uniqueKeysWithValues: zip(messages, ordered).map { ($0.id, $1.createdAt) })
        draftText = ""
        inFlight = 0
        noteEdits = [:]
        proposedBrowserTask = nil
        codexRunning = false
        memoriesExtracted = false
        hasNewTurns = false
    }

    #if DEBUG
    func appendPreviewUserMessage() {
        messages.append(ChatMessage(role: .user, parts: [.text("Preview user turn sent from older messages.")]))
    }

    func appendPreviewMessage() {
        messages.append(ChatMessage(role: .assistant, parts: [.text("New preview reply. No request was sent.")], isPending: true))
    }

    func expandPreviewMessage() {
        guard let index = messages.indices.last, messages[index].isPending else { return }
        messages[index].parts = [.text("New preview reply. No request was sent.\n\nThis reply grew after the first layout. The latest turn stays above the composer while older turns remain in chronological order.\n\nThe preview is complete.")]
        messages[index].isPending = false
    }

    #if os(iOS) && targetEnvironment(simulator)
    func playVoiceReplyFixture(waitForNextUtterance: Bool, holdPostReplyWork: Bool) async {
        guard isFixture, !isThinking else { return }
        inFlight += 1
        appendPreviewMessage()
        guard !waitForNextUtterance else { return }
        do {
            try await Task.sleep(for: .seconds(1))
        } catch {
            inFlight -= 1
            return
        }
        finishVoiceReplyFixture(holdPostReplyWork: holdPostReplyWork)
    }

    func finishVoiceReplyFixture(holdPostReplyWork: Bool) {
        guard isFixture, isThinking, messages.last?.isPending == true else { return }
        expandPreviewMessage()
        if !holdPostReplyWork { inFlight -= 1 }
    }

    func finishVoiceFixtureWork() {
        guard isFixture, isThinking, messages.last?.isPending == false else { return }
        inFlight -= 1
    }
    #endif
    #endif

    /// Seeds the conversation with an image (a dragged or captured screenshot).
    func begin(withImage data: Data, mediaType: String = "image/jpeg", prompt: String? = nil) {
        guard canSend else { return }
        messages = []
        var parts: [ChatMessage.Part] = [.image(data, mediaType: mediaType)]
        parts.append(.text(prompt ?? "I'm looking at this screen. Tell me what you see and what I should do. I'll ask follow-up questions after this."))
        let userMessage = ChatMessage(role: .user, parts: parts)
        messages.append(userMessage)
        hasNewTurns = true
        persist(role: "user", text: prompt ?? "Asked about this screen", imageData: data)
        runTurn()
    }

    /// A picked photo carries only the user's own draft, or no text at all.
    func send(image: Data) {
        guard canSend else { return }
        let text = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        draftText = ""
        var parts: [ChatMessage.Part] = [.image(image)]
        if !text.isEmpty { parts.append(.text(text)) }
        messages.append(ChatMessage(role: .user, parts: parts))
        hasNewTurns = true
        persist(role: "user", text: text, imageData: image)
        runTurn()
    }

    /// Sends the user's typed follow-up. Never waits on an earlier turn or a
    /// running task: the message is taken now, and a quick routing look
    /// decides whether ARCA answers inline or starts a task card for it.
    func send() {
        guard canSend else { return }
        let text = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        draftText = ""
        submit(text)
    }

    /// The one path every message takes, typed or spoken. `voice` is the
    /// "Arca에게 말하기" shortcut: an outward ask (send, pay, post) never runs
    /// from there — it becomes a desk task forced to `.send`, which the desk
    /// only ever drafts and parks at 확인 필요 until the user taps 승인.
    func submit(_ text: String, voice: Bool = false) {
        guard canSend else { return }
        messages.append(ChatMessage(role: .user, parts: [.text(text)]))
        hasNewTurns = true
        persist(role: "user", text: text)
        if voice, VoiceReply.isOutward(text) {
            startTask(title: String(text.prefix(60)), kind: .send, ack: VoiceReply.approvalAck,
                      request: text, sibling: nil)
            return
        }
        guard let key = ArcaCloud.anthropicKey, !key.isEmpty, TaskEngine.shared.desk != nil else {
            runTurn()
            return
        }
        let running = runningChatTasks()
        inFlight += 1
        Task { @MainActor in
            defer { inFlight -= 1 }
            let decision = (try? await ChatRouter(apiKey: key).route(text, running: running.map(\.title),
                                                                     editsNote: noteStore != nil)) ?? .answer
            switch decision {
            case .answer:
                runTurn()
            case .task(let title, let kind, let ack, let attachTo):
                startTask(title: title, kind: kind, ack: ack, request: text,
                          sibling: attachTo.map { running[$0] })
            }
        }
    }

    #if os(iOS)
    func sendOnPhone(_ text: String, image: Data?, allowsCloud: Bool) -> Bool {
        guard canSend, isOnDeviceConversation, !isThinking,
              let context = AppServices.shared.container?.mainContext else { return false }
        let history = messages.map { OnDeviceChat.Turn(isUser: $0.role == .user, text: $0.displayText) }
        let accountID = AccountStore.currentAccountId()
        let attemptedEnrollment = allowsCloud && !Self.modelKeys.hasKey
        var parts: [ChatMessage.Part] = image.map { [.image($0)] } ?? []
        if !text.isEmpty { parts.append(.text(text)) }

        let entry = ChatLogEntry(role: "user", text: text, conversationId: conversationId, imageData: image)
        context.insert(entry)
        do { try context.save() }
        catch {
            context.delete(entry)
            messages.append(ChatMessage(role: .assistant, parts: [.text(L("저장하지 못했어요. 다시 보내 주세요.",
                                                                          "Couldn’t save this message. Send it again."))]))
            return false
        }

        draftText = ""
        messages.append(ChatMessage(role: .user, parts: parts))
        inFlight += 1
        Task { @MainActor in
            defer { inFlight -= 1 }
            let model = await PhoneChatRoute.model(allowsCloud: allowsCloud, hasModelKey: { Self.modelKeys.hasKey }) {
                _ = await CloudModelSetup.authorize(refreshProviderGrant: false)
            }
            guard canSend, AccountStore.currentAccountId() == accountID else { return }
            if model == .cloud {
                runTurn(enrollAttempted: attemptedEnrollment) { liveID in
                    guard self.canSend, AccountStore.currentAccountId() == accountID else { return }
                    let networkNote = liveID.map { _ in
                        L("인터넷 연결이 끊겨 이 iPhone에서 답해요.",
                          "The network is unavailable, so this iPhone will answer.")
                    }
                    if let liveID { self.messages.removeAll { $0.id == liveID } }
                    self.replyOnDevice(text, hasImage: image != nil, history: history, context: context,
                                       note: networkNote ?? Self.cloudUnavailableNote)
                }
            } else {
                if OnDeviceChat.requiresMac(text) {
                    entry.roleRaw = PhoneChatStorage.queuedRole
                    try? context.save()
                }
                replyOnDevice(text, hasImage: image != nil, history: history, context: context,
                              note: allowsCloud ? Self.cloudUnavailableNote : nil)
            }
        }
        return true
    }

    private static var cloudUnavailableNote: String {
        L("Arca Cloud에 연결하지 못해 이 iPhone에서 답해요.",
          "Arca Cloud is unavailable, so this iPhone will answer.")
    }

    private func replyOnDevice(_ text: String, hasImage: Bool, history: [OnDeviceChat.Turn],
                               context: ModelContext, note: String?) {
        let korean = ArcaLanguageResolver.isKorean
        let memory = OnDeviceChat.memoryBlock(
            facts: MemoryPrompt.knownFactsForDedup(memoryFacts()),
            brain: BrainClient.cachedContext?.promptBlock(maxBuffer: 10, maxPages: 15) ?? "")
        let status: String?
        if OnDeviceChat.requiresMac(text) {
            status = L("이 iPhone에 작업을 저장했어요. Mac이 연결되면 Mac 대화에서 요청을 다시 보내 주세요.",
                       "I saved the task on this iPhone. Send it in a Mac chat once your Mac is connected.")
        } else if hasImage {
            status = L("Apple Intelligence로는 사진을 볼 수 없어요. 사진을 설명하거나 Mac에서 열어 주세요.",
                       "On-device chat can’t read photos. Describe the photo or open it on your Mac.")
        } else {
            status = onDeviceChat.unavailableMessage(korean: korean)
        }

        let withNote: (String) -> String = { reply in
            note.map { $0 + "\n\n" + reply } ?? reply
        }
        if let status {
            let reply = withNote(status)
            context.insert(ChatLogEntry(role: "assistant", text: reply, conversationId: conversationId))
            try? context.save()
            messages.append(ChatMessage(role: .assistant, parts: [.text(reply)]))
            return
        }
        let id = UUID()
        messages.append(ChatMessage(id: id, role: .assistant, parts: [], isPending: true))
        inFlight += 1

        Task { @MainActor in
            defer { inFlight -= 1 }
            var reply = ""
            do {
                try await onDeviceChat.stream(text, history: history, memory: memory) { snapshot in
                    reply = snapshot
                    if let index = messages.firstIndex(where: { $0.id == id }) {
                        messages[index].parts = [.text(withNote(snapshot))]
                    }
                }
            } catch LanguageModelSession.GenerationError.unsupportedLanguageOrLocale {
                reply = L("Apple Intelligence가 이 언어를 지원하지 않아요. 한국어나 영어로 다시 보내 주세요.",
                          "Apple Intelligence doesn’t support this language. Try again in English or Korean.")
            } catch {
                reply = onDeviceChat.unavailableMessage(korean: korean) ??
                    L("이 iPhone에서 답을 만들지 못했어요. 질문을 짧게 바꿔 다시 보내 주세요.",
                      "This iPhone couldn’t answer. Try a shorter message.")
            }
            guard let index = messages.firstIndex(where: { $0.id == id }) else { return }
            if reply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                reply = L("답을 받지 못했어요. 다시 보내 주세요.", "No reply came back. Send it again.")
            }
            reply = withNote(reply)
            let entry = ChatLogEntry(role: "assistant", text: reply, conversationId: conversationId)
            context.insert(entry)
            do { try context.save() }
            catch {
                context.delete(entry)
                reply += "\n\n" + L("이 답을 저장하지 못했어요.", "Couldn’t save this reply.")
            }
            messages[index].parts = [.text(reply)]
            messages[index].isPending = false
        }
    }
    #endif

    // MARK: - Voice ("Arca에게 말하기")

    /// Every spoken message lands in this one conversation, so it shows up in
    /// the chat history like any other thread.
    static let voiceConversationId = "arca-voice"
    static var voiceTaskSource: String { "chat:\(voiceConversationId)" }

    /// Runs a spoken message through the normal chat path and returns what to
    /// say back: the start of the answer, "맡겼어요…" for a task, or the
    /// approval line for an outward ask. Gives up talking after `timeout`;
    /// the answer still lands in the chat.
    static func askByVoice(_ text: String, timeout: Duration = .seconds(20)) async -> String {
        let session = ChatSession(conversationId: voiceConversationId)
        if let context = AppServices.shared.container?.mainContext {
            let id = voiceConversationId
            let entries = (try? context.fetch(FetchDescriptor<ChatLogEntry>(
                predicate: #Predicate { $0.conversationId == id },
                sortBy: [SortDescriptor(\.createdAt)]))) ?? []
            session.restore(from: Array(entries.suffix(20)))
        }
        let start = session.messages.count + 1
        session.submit(text, voice: true)
        let reply = await VoiceReply.waitFor(timeout: timeout, every: .milliseconds(250)) { @MainActor in
            VoiceReply.reply(after: session.messages.dropFirst(start).filter { $0.role == .assistant }.map {
                VoiceReply.Turn(text: $0.displayText, hasTask: $0.parts.contains { $0.taskID != nil }, pending: $0.isPending)
            })
        }
        return reply ?? VoiceReply.timeoutReply
    }

    /// The chat's tasks still working, oldest first — what "그것도 같이" means.
    private func runningChatTasks() -> [TodoTask] {
        guard let context = AppServices.shared.container?.mainContext else { return [] }
        let ids = Set(messages.flatMap(\.parts).compactMap(\.taskID))
        let running = TaskState.running.rawValue
        let tasks = (try? context.fetch(FetchDescriptor<TodoTask>(
            predicate: #Predicate { $0.stateRaw == running }, sortBy: [SortDescriptor(\.createdAt)]))) ?? []
        return tasks.filter { ids.contains($0.uid) }
    }

    private func startTask(title: String, kind: TaskActionKind, ack: String, request: String, sibling: TodoTask?) {
        guard let context = AppServices.shared.container?.mainContext else { return }
        // A follow-on ("메타아이앤씨도") runs beside the task it builds on and
        // carries that task's ask, so it can do the same thing for the new one.
        var detail = request
        if let sibling {
            detail += L("\n\n같이 진행 중인 일: \(sibling.title)\n\(sibling.detail)",
                        "\n\nRelated task in progress: \(sibling.title)\n\(sibling.detail)")
        }
        let task = TodoTask(title: title, detail: detail, actionKind: kind, source: "chat:\(conversationId)")
        context.insert(task)
        try? context.save()
        messages.append(ChatMessage(role: .assistant, parts: [.text(ack), .task(task.uid)]))
        persist(role: "assistant", text: ack, taskIDs: [task.uid])
        TaskEngine.shared.start(task)
        BrainClient.track("chat_task")
    }

    /// Appends a turn to the persisted chat log so every surface (Mac
    /// dashboard, iPhone tab) shows the same history.
    private func persist(role: String, text: String, imageData: Data? = nil, taskIDs: [UUID] = []) {
        guard let context = AppServices.shared.container?.mainContext else { return }
        context.insert(ChatLogEntry(role: role, text: text, conversationId: conversationId,
                                    imageData: imageData, taskUIDs: taskIDs))
        try? context.save()
        RelaySync.shared.scheduleSync()
        // Sidebar titles and project suggestions are computed locally.
        if role == "assistant" {
            let userTexts = messages.filter { $0.role == .user }.map(\.displayText)
                .filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
            ChatProjectsStore.shared.noteExchange(conversationId: conversationId, userTexts: userTexts,
                                                  replyText: text)
        }
    }

    // MARK: - Long-term memory

    private func memoryFacts() -> [MemoryFact] {
        guard let context = AppServices.shared.container?.mainContext else { return [] }
        let all = (try? context.fetch(FetchDescriptor<MemoryFact>())) ?? []
        return all
    }

    /// Call when the chat surface closes — distills the conversation into
    /// durable memories (skips trivial exchanges; needs an Anthropic key).
    func endConversation() {
        guard canSend else { return }
        guard !memoriesExtracted else { return }
        guard hasNewTurns else { return }
        // Nothing worth remembering in a one-sided or empty exchange.
        guard messages.count >= 2 else { return }
        memoriesExtracted = true
        guard let key = ArcaCloud.anthropicKey, !key.isEmpty else { return }
        let transcript = messages
            .map { "\($0.role == .user ? "User" : "ARCA"): \($0.displayText)" }
            .joined(separator: "\n")
        let known = MemoryPrompt.knownFactsForDedup(memoryFacts())
        let model = UserDefaults.standard.string(forKey: "chatModel") ?? "claude-sonnet-5"
        Task { @MainActor in
            guard let extracted = try? await MemoryExtractor(apiKey: key, model: model)
                .extract(fromConversation: transcript, knownFacts: known),
                  !extracted.isEmpty,
                  let context = AppServices.shared.container?.mainContext else { return }
            for memory in extracted {
                context.insert(MemoryFact(text: memory.text, kind: memory.kind, source: "chat"))
            }
            try? context.save()
            await BrainClient.remember(extracted.map {
                BrainEntry(text: $0.text, kind: $0.kind, source: "chat", sourceRef: conversationId)
            })
        }
    }

    private static var modelKeys: (anthropic: String?, openAI: String?, hasKey: Bool) {
        let expiredGrant = ArcaCloud.inviteToken.map { ArcaCloud.isFreeTier && ArcaCloud.freeGrantExpired($0) } ?? false
        let anthropic = expiredGrant ? nil : ArcaCloud.anthropicKey
        let openAI = KeychainStore.get(.openAI)
        return (anthropic, openAI, anthropic?.isEmpty == false || openAI?.isEmpty == false)
    }

    private func runTurn(enrollAttempted: Bool = false, onPhoneFallback: ((UUID?) -> Void)? = nil) {
        guard canSend else { return }
        let (anthropicKey, openAIKey, hasModelKey) = Self.modelKeys
        let renewalDue = ArcaCloud.inviteToken.map { ArcaCloud.isFreeTier && ArcaCloud.freeGrantNeedsRenewal($0) } ?? false
        if !enrollAttempted, CloudModelSetup.isAuthorized, !hasModelKey || renewalDue {
            inFlight += 1
            Task { @MainActor in
                _ = await ArcaCloud.enrollIfNeeded()
                inFlight -= 1
                runTurn(enrollAttempted: true, onPhoneFallback: onPhoneFallback)
            }
            return
        }
        guard hasModelKey else {
            if let onPhoneFallback {
                onPhoneFallback(nil)
                return
            }
            appendAssistant(L("대화하려면 설정의 AI 계정에서 Arca Cloud를 설정하거나 API 키를 추가해 주세요. 녹음과 기기 받아쓰기는 계속 쓸 수 있어요.",
                              "To chat, set up Arca Cloud or add an API key in Settings under AI account. Recording and on-device transcription still work."))
            return
        }
        BrainClient.track("chat_turn")
        inFlight += 1
        proposedBrowserTask = nil
        let model = UserDefaults.standard.string(forKey: "chatModel") ?? "claude-sonnet-5"
        // Other turns may still be streaming; their half-written replies
        // aren't part of what this turn answers.
        let history = messages.filter { !$0.isPending }
        var memoryBlock = MemoryPrompt.systemBlock(facts: memoryFacts(), brain: BrainClient.cachedContext)
        // How ARCA itself works + the user's real settings, so "통화도
        // 자동 녹음돼?" gets the app's answer, not generic advice.
        memoryBlock += "\n\n" + ArcaManual.guide + ArcaManual.settingsBlock()
        // Built when each provider is asked, so a fallback that takes over
        // after a note edit in this turn reads the edited record.
        // The Claude reply sees the note as tagged lines it can edit; the
        // fallback, which has no tools, sees it as plain text.
        let baseSystem = memoryBlock
        let system: @MainActor (_ toolOffered: Bool) -> String = { [contextBlock, noteStore] toolOffered in
            (contextBlock.map { "\n\n" + $0(toolOffered && noteStore != nil) } ?? "") + baseSystem
        }

        // The live assistant turn: thoughts, tool steps and text stream into
        // this one message as they arrive, then it's finalized.
        let liveID = UUID()
        messages.append(ChatMessage(id: liveID, role: .assistant, parts: [], isPending: true))

        Task { @MainActor in
            do {
                let raw: String
                if let apiKey = anthropicKey, !apiKey.isEmpty {
                    do {
                        raw = try await runClaudeAgent(apiKey: apiKey, model: model,
                                                       system: system(true) + noteInstruction(toolOffered: true, liveID: liveID),
                                                       history: history, liveID: liveID)
                    } catch {
                        DebugTrace.log("chat: claude failed — \(error)")
                        guard let apiKey = openAIKey, !apiKey.isEmpty else { throw error }
                        do {
                            raw = try await OpenAIChat(apiKey: apiKey,
                                                       extraSystem: system(false) + noteInstruction(toolOffered: false, liveID: liveID))
                                .reply(to: history)
                        } catch let fallbackError {
                            // The user asked Claude; when the fallback also dies,
                            // the Claude failure is the one worth reading.
                            DebugTrace.log("chat: openai fallback failed — \(fallbackError)")
                            #if os(iOS)
                            if onPhoneFallback != nil, PhoneChatRoute.canFallBack(after: fallbackError) {
                                throw fallbackError
                            }
                            #endif
                            throw error
                        }
                    }
                } else if let apiKey = openAIKey, !apiKey.isEmpty {
                    raw = try await OpenAIChat(apiKey: apiKey,
                                               extraSystem: system(false) + noteInstruction(toolOffered: false, liveID: liveID))
                        .reply(to: history)
                } else {
                    raw = L("설정에서 OpenAI나 Anthropic 키를 넣으면 대화할 수 있어요.", "Add an OpenAI or Anthropic key in Settings to chat.")
                }
                let visible = ClaudeChat.stripActionTags(raw)
                finalizeLive(id: liveID, text: visible.isEmpty ? L("답을 받지 못했어요. 다시 보내 주세요.", "No reply came back. Send it again.") : visible)
                #if os(macOS)
                proposedBrowserTask = ClaudeChat.browserTask(in: raw)
                #endif
                // Calendar actions run immediately — the user already asked;
                // asking again ("shall I add it?") is the failure mode.
                if let draft = ClaudeChat.calendarDraft(in: raw) {
                    await createCalendarEvent(from: draft)
                }
                // Email is external-risk (OpenWorker-style gate): send now at
                // the user's trust level, otherwise queue a one-tap approval.
                if let email = ClaudeChat.emailDraft(in: raw) {
                    await handleEmailAction(email)
                }
                // Food is zero-risk and purely additive — logging it needs no
                // gate. The user already told us what they ate.
                if let meal = ClaudeChat.mealDraft(in: raw) {
                    await logMeal(meal)
                }
            } catch {
                #if os(iOS)
                if let onPhoneFallback, PhoneChatRoute.canFallBack(after: error) {
                    onPhoneFallback(liveID)
                    inFlight -= 1
                    return
                }
                #endif
                finalizeLive(id: liveID, text: UserFacingError.message(for: error))
            }
            inFlight -= 1
        }
    }

    /// Streams one Claude turn with thinking and tools into the live message.
    private func runClaudeAgent(apiKey: String, model: String, system: String,
                                history: [ChatMessage], liveID: UUID) async throws -> String {
        let agent = ClaudeAgent(apiKey: apiKey, model: model)
        let dateFormatter = DateFormatter()
        dateFormatter.locale = Locale(identifier: "en_US_POSIX")
        dateFormatter.dateFormat = "yyyy-MM-dd (EEEE) HH:mm"
        let dateBlock = "\nRight now it is \(dateFormatter.string(from: Date())) in the user's time zone (\(TimeZone.current.identifier))."
        let fullSystem = ClaudeChat.systemPrompt + dateBlock + system

        return try await agent.turn(
            system: fullSystem,
            history: history,
            tools: ChatToolbox.specs + (noteStore == nil ? [] : [MeetingNoteEditTool.spec]),
            webSearch: true,
            execute: { name, inputJSON in
                if name == MeetingNoteEditTool.name {
                    return await self.editNote(inputJSON: inputJSON, liveID: liveID)
                }
                return await ChatToolbox.execute(name: name, inputJSON: inputJSON)
            },
            onEvent: { event in
                Task { @MainActor in self.apply(event, to: liveID) }
            })
    }

    private func apply(_ event: ClaudeAgentEvent, to liveID: UUID) {
        guard let index = messages.firstIndex(where: { $0.id == liveID }) else { return }
        var parts = messages[index].parts
        switch event {
        case .thinking(let delta):
            if let last = parts.indices.last, parts[last].kind == .thought {
                parts[last].text = (parts[last].text ?? "") + delta
            } else {
                parts.append(.thought(delta))
            }
        case .text(let delta):
            if let last = parts.indices.last, parts[last].kind == .text {
                parts[last].text = (parts[last].text ?? "") + delta
            } else {
                parts.append(.text(delta))
            }
        case .toolStarted(_, let name, let inputJSON):
            parts.append(.tool(name, summary: ChatToolbox.label(for: name, inputJSON: inputJSON), status: .running))
        case .toolFinished(_, let name, let summary, let ok):
            if let running = parts.lastIndex(where: { $0.kind == .tool && $0.toolName == name && $0.toolStatus == .running }) {
                parts[running].text = summary
                parts[running].toolStatus = ok ? .done : .failed
            }
        case .webSearch(let query):
            parts.append(.tool("web_search", summary: L("웹 검색: \(query)", "Web search: \(query)"), status: .done))
        case .finished:
            break
        }
        messages[index].parts = parts
    }

    /// Replaces the streamed text with the cleaned final text (action tags
    /// stripped), keeps the thoughts and tool steps, and persists the words.
    private func finalizeLive(id: UUID, text: String) {
        guard let index = messages.firstIndex(where: { $0.id == id }) else {
            appendAssistant(text)
            return
        }
        var parts = messages[index].parts.filter { $0.kind != .text }
        parts.append(.text(text))
        messages[index].parts = parts
        messages[index].isPending = false
        persist(role: "assistant", text: text)
        CompanionProgress.shared.award(.chatTurn)
        for part in messages[index].parts where part.kind == .tool && part.toolStatus == .done {
            switch part.toolName {
            case "save_note": CompanionProgress.shared.award(.noteSaved)
            case "run_browser_task": CompanionProgress.shared.award(.browserTask)
            default: break
            }
        }
    }

    private func appendAssistant(_ text: String) {
        messages.append(ChatMessage(role: .assistant, parts: [.text(text)]))
        persist(role: "assistant", text: text)
        // Chat is the only thing the trial balance pays for — recording and
        // transcription are unlimited. Billed on the reply rather than the
        // send, so a request that failed before reaching the model is free.
        TrialCredit.consumeChatMessage()
    }

    /// Executes or queues an `[EMAIL: …]` action, gated by declared action
    /// risk vs the user's autonomy level (ActionRisk, ported from OpenWorker).
    private func handleEmailAction(_ draft: EmailActionDraft) async {
        if ChatAction.email.allowedWithoutApproval(at: AutonomyLevel.current) {
            guard let sender = ComposioEmailSender.fromArcaConfig() else {
                appendAssistant("커넥터에서 Gmail을 연결하면 메일을 보낼 수 있어요.")
                return
            }
            do {
                try await sender.send(to: draft.to, subject: draft.subject,
                                      htmlBody: draft.htmlBody)
                appendAssistant("메일을 보냈어요. \(draft.to), \"\(draft.subject)\"")
            } catch {
                appendAssistant("메일을 보내지 못했어요. \(UserFacingError.message(for: error))")
            }
        } else {
            // Below send autonomy: park it in the approval inbox (투두 레일의
            // 답장 대기) instead of silently dropping or nagging in chat.
            guard let context = AppServices.shared.container?.mainContext else { return }
            let proposal = ReplyProposal(
                source: "gmail", channel: draft.to,
                author: draft.to,
                original: "챗에서 작성: \(draft.subject)",
                draft: draft.body)
            proposal.subject = draft.subject
            context.insert(proposal)
            try? context.save()
            appendAssistant("메일 초안을 만들었어요. \(draft.to), \"\(draft.subject)\". 할 일의 답장 대기에서 승인하면 보내져요. 자율도를 '루틴 처리+발송'으로 올리면 바로 보내요.")
        }
    }

    /// Records a `[MEAL: …]` the model estimated.
    ///
    /// The reply already stated the estimate, so nothing is echoed on the happy
    /// path — a second "기록했어요" line under the model's own sentence is noise.
    /// Only the cases where the user's mental model would otherwise be wrong get
    /// a line: the Mac can't reach Apple Health at all, and a failed write needs
    /// to be admitted rather than silently retried.
    private func logMeal(_ draft: MealActionDraft) async {
        guard let entry = await VitalsEngine.shared.logMeal(draft) else { return }
        #if os(macOS)
        appendAssistant("식사를 기록했어요. 애플 건강에는 아이폰이 다음 동기화 때 넣어요.")
        #else
        if !entry.writtenToHealth {
            appendAssistant("식사는 Arca에 저장했어요. 애플 건강에는 다음 동기화 때 다시 넣어 볼게요.")
        }
        #endif
    }

    /// Executes a `[CALENDAR: …]` action the model emitted and reports the
    /// outcome in the conversation. No confirmation round-trip by design.
    private func createCalendarEvent(from draft: CalendarEventDraft) async {
        guard let start = draft.startDate else {
            appendAssistant("시작 시간을 알아보지 못해서 일정을 넣지 못했어요. 시간을 다시 알려 주세요. (\(draft.start))")
            return
        }
        do {
            try await CalendarEventCreator.create(
                title: draft.title,
                start: start,
                durationMinutes: draft.durationMinutes ?? 60,
                location: draft.location,
                description: draft.description ?? "")
            let when = start.formatted(.dateTime.month().day().weekday().hour().minute())
            appendAssistant("캘린더에 넣었어요. \(draft.title), \(when)")
        } catch {
            appendAssistant("일정을 넣지 못했어요. \(UserFacingError.message(for: error))")
        }
    }

    // MARK: - Codex browser delegation (Mac only)

    #if os(macOS)
    func runProposedBrowserTask() {
        guard let task = proposedBrowserTask, !codexRunning else { return }
        proposedBrowserTask = nil
        codexRunning = true
        messages.append(ChatMessage(role: .assistant, parts: [.text("🌐 I'll run this in the browser: \(task)")]))
        let progressID = UUID()
        messages.append(ChatMessage(id: progressID, role: .assistant, parts: [.text("…")], isPending: true))

        Task { @MainActor in
            var log = ""
            for await line in CodexBridge.run(task: task) {
                log += (log.isEmpty ? "" : "\n") + line
                if let index = messages.firstIndex(where: { $0.id == progressID }) {
                    messages[index].parts = [.text(String(log.suffix(1200)))]
                }
            }
            if let index = messages.firstIndex(where: { $0.id == progressID }) {
                messages[index].isPending = false
                if messages[index].displayText.trimmingCharacters(in: .whitespaces) == "…" {
                    messages[index].parts = [.text("Done.")]
                }
            }
            codexRunning = false
        }
    }
    #endif
}

/// The explicit setup choice is account-scoped. An existing, valid legacy
/// grant still works but does not by itself opt in to minting device proof.
@MainActor
enum CloudModelSetup {
    private static let key = "cloudModelSetupAuthorized"

    static var isAuthorized: Bool { AccountDefaults.bool(key) == true }

    static func authorize(refreshProviderGrant: Bool = true) async -> Bool {
        let accountID = AccountStore.currentAccountId()
        guard !SidebarFixtureMode.isActive, accountID == ArcaVoiceApp.activeAccountId else { return false }
        guard await ArcaCloud.enrollIfNeeded(refreshProviderGrant: refreshProviderGrant),
              AccountStore.currentAccountId() == accountID, ArcaVoiceApp.activeAccountId == accountID else { return false }
        AccountDefaults.set(true, for: key)
        PassRetryScheduler.shared.keysChanged()
        return true
    }
}
