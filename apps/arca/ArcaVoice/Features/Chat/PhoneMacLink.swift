#if os(iOS)
import ArcaVoiceKit
import Foundation
import Network
import SwiftUI

/// The phone's view of the linked Mac: is it reachable, its thread cards, the open thread, and the
/// outbox of messages waiting for it. One instance for the app; Chat and its drawer read it.
///
/// The Mac stays the source of truth. While it is unreachable the phone shows what it last saw,
/// marked as not connected, and queues what you send (PhoneOutboxQueue) until it comes back.
@MainActor @Observable
final class PhoneMacLink {
    static let shared = PhoneMacLink()

    enum State: Equatable {
        /// Not signed in to Arca, or no Mac has ever been linked: the phone works on its own.
        case noMac
        case connecting
        case online
        /// A Mac was linked before and cannot be reached now.
        case offline
    }

    private(set) var state: State = .noMac
    private(set) var host: String?
    private(set) var threads: [RelayThread] = []
    /// The Mac thread open in Chat. nil = the phone's own chat (unless `drafting`).
    private(set) var openThread: RelayThread?
    /// A new Mac thread is being written; the first message creates it.
    private(set) var drafting = false
    /// Chat shows a Mac thread (open or about to be made), not the phone's own chat.
    var showsMac: Bool { openThread != nil || drafting }
    private(set) var messages: [RelayMessage] = []
    private(set) var questions: [RelayQuestionSet] = []
    private(set) var approvals: [RelayApproval] = []
    private(set) var streaming = false
    private(set) var lastSeen: Date?
    private(set) var failedApproval: String?
    /// Approvals answered on the open thread's socket, by request id, so a failure can put the card back.
    @ObservationIgnored private var answeringApprovals: [String: RelayApproval] = [:]
    private(set) var answering: [String: String] = [:]
    private(set) var failedAnswers = Set<String>()
    let outbox: PhoneOutboxQueue = {
        #if DEBUG && targetEnvironment(simulator)
        if PhoneMacFixture.isActive {
            let suite = UserDefaults(suiteName: "phoneMacFixture")!
            suite.removePersistentDomain(forName: "phoneMacFixture")
            return PhoneOutboxQueue(defaults: suite)
        }
        #endif
        return PhoneOutboxQueue()
    }()

    var isLinked: Bool { state != .noMac }
    var mainThread: RelayThread? { threads.first { $0.main == true || PhoneLastSpot.isMacMainTitle($0.title) } }
    var waitingCount: Int { threads.filter { PhoneCard.pill($0.status) == .waiting }.count }
    var runningCount: Int { threads.filter { [.working, .starting].contains(PhoneCard.pill($0.status)) }.count }

    /// Approvals waiting across all Mac threads (the Actions tab's list).
    private(set) var inbox: [RelayApproval] = []
    @ObservationIgnored private var threadSocket: URLSessionWebSocketTask?
    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var threadLoop: Task<Void, Never>?
    @ObservationIgnored private var activeRequest = ""
    @ObservationIgnored private var sendWaiters: [String: CheckedContinuation<Void, Error>] = [:]
    @ObservationIgnored private var sendingText: [String: String] = [:]
    /// Bumped whenever the open thread's socket is replaced; a stale loop never touches the new one.
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var running = false
    @ObservationIgnored private var pathStarted = false
    /// The new Mac chat being written: every message typed into it goes to the one thread it makes.
    @ObservationIgnored private var draftKey: String?
    @ObservationIgnored private let path = NWPathMonitor()
    @ObservationIgnored private var cacheKey: String { "phoneMacLink.v1" }

    private struct Cache: Codable {
        var host: String?
        var threads: [RelayThread] = []
        var lastSeen: Date?
        var open: RelayThread?
        var messages: [String: [RelayMessage]] = [:]
    }
    @ObservationIgnored private var cache = Cache()

    private init() {
        #if DEBUG && targetEnvironment(simulator)
        if PhoneMacFixture.apply(to: self) { return }
        #endif
        loadCache()
    }

    // MARK: - Lifecycle

    /// Keeps the link up while the app is in front. Call on launch and on every foreground.
    func start() {
        #if DEBUG && targetEnvironment(simulator)
        if PhoneMacFixture.isActive { return }
        #endif
        guard loop == nil else { return }
        running = true
        loop = Task { [weak self] in
            var backoff = 2.0
            while !Task.isCancelled, let self {
                let ok = await self.refresh()
                if ok { backoff = 2 } else { backoff = min(backoff * 2, 30) }
                try? await Task.sleep(for: .seconds(ok ? 20 : backoff))
            }
        }
        guard !pathStarted else { return }
        pathStarted = true
        path.pathUpdateHandler = { [weak self] update in
            guard update.status == .satisfied else { return }
            Task { @MainActor in
                guard let self, self.running else { return }
                _ = await self.refresh()
            }
        }
        path.start(queue: DispatchQueue(label: "app.heyarca.maclink.path"))
    }

    func stop() {
        running = false
        generation += 1
        loop?.cancel(); loop = nil
        threadLoop?.cancel(); threadLoop = nil
        threadSocket?.cancel(with: .goingAway, reason: nil); threadSocket = nil
        // A cancelled loop skips its own cleanup; never leave a send waiting forever.
        failWaiters()
    }

    /// Account changed: forget everything about the previous one.
    func reset() {
        stop()
        state = .noMac; host = nil; threads = []; openThread = nil; messages = []; questions = []; approvals = []
        cache = Cache()
        outbox.reload()
        loadCache()
    }

    /// One list round trip: finds the Mac, reads its cards, flushes the outbox. True when online.
    @discardableResult
    func refresh() async -> Bool {
        #if DEBUG && targetEnvironment(simulator)
        if PhoneMacFixture.isActive { return state == .online }
        #endif
        guard ArcaCloudAccount.storedToken != nil else { state = .noMac; return false }
        guard let online = try? await PhoneRelay.shared.hosts(timeout: 5) else {
            state = cache.host == nil ? .noMac : .offline
            return false
        }
        let chosen = host.flatMap { online.contains($0) ? $0 : nil } ?? cache.host.flatMap { online.contains($0) ? $0 : nil }
            ?? online.sorted().first
        guard let chosen else {
            state = cache.host == nil ? .noMac : .offline
            return false
        }
        if host != chosen { host = chosen; cache.host = chosen }
        if state != .online { state = .connecting }
        do {
            let frame = try await request(RelayFrame(type: "list", request: UUID().uuidString, details: true))
            threads = frame.threads ?? []
            state = .online
            lastSeen = .now
            cache.threads = threads; cache.lastSeen = lastSeen
            saveCache()
            if running, openThread != nil, threadLoop == nil { subscribe() }
            await flushOutbox()
            if waitingCount > 0, let reply = try? await request(RelayFrame(type: "approvals", request: UUID().uuidString)) {
                inbox = reply.approvals ?? []
            } else if waitingCount == 0 {
                inbox = []
            }
            return true
        } catch {
            state = .offline
            return false
        }
    }

    // MARK: - Request/reply on a short-lived socket

    /// Sends one frame and waits for the reply with the same request id.
    private func request(_ frame: RelayFrame, timeout: Double = 12) async throws -> RelayFrame {
        guard let host else { throw RelayError.offline }
        let socket = try PhoneRelay.shared.connection(host: host)
        defer { socket.cancel(with: .goingAway, reason: nil) }
        let deadline = Task {
            try await Task.sleep(for: .seconds(timeout))
            socket.cancel(with: .goingAway, reason: nil)
        }
        defer { deadline.cancel() }
        let bytes = try JSONEncoder().encode(frame)
        try await socket.send(.string(String(decoding: bytes, as: UTF8.self)))
        while true {
            guard case .string(let raw) = try await socket.receive() else { throw RelayError.offline }
            let reply = try JSONDecoder().decode(RelayFrame.self, from: Data(raw.utf8))
            guard reply.request == frame.request else { continue }
            if reply.type == "error" { throw RelayError.offline }
            // A send replies `accepted` first; that is all the outbox needs.
            return reply
        }
    }

    // MARK: - Threads

    /// Opens a Mac thread in Chat (nil goes back to the phone's own chat).
    func open(_ thread: RelayThread?) {
        generation += 1
        draftKey = nil
        threadLoop?.cancel(); threadLoop = nil
        threadSocket?.cancel(with: .goingAway, reason: nil); threadSocket = nil
        failWaiters()
        openThread = thread
        drafting = false
        questions = []; approvals = []; streaming = false
        messages = thread.flatMap { cache.messages[$0.id] } ?? []
        cache.open = thread
        saveCache()
        PhoneLastSpot.update {
            $0.macHost = thread == nil ? nil : host
            $0.macThread = thread?.id
            $0.macTitle = thread?.title
        }
        if thread != nil, state == .online, running { subscribe() }
    }

    /// An empty Mac chat; the first message sent makes the thread on the Mac.
    func startNewThread() {
        open(nil)
        drafting = true
        draftKey = UUID().uuidString
    }

    /// Opens the Mac's main chat (first launch) or the thread left open.
    func openDefault() {
        if let saved = cache.open, threads.isEmpty || threads.contains(where: { $0.id == saved.id }) {
            open(threads.first { $0.id == saved.id } ?? saved)
        } else if let main = mainThread {
            open(main)
        } else if let first = threads.first {
            open(first)
        }
    }

    /// A live subscription to the open thread: a snapshot, then question/approval updates and
    /// a fresh snapshot after each run. Reconnects while the thread stays open.
    private func subscribe() {
        guard let thread = openThread, let host else { return }
        threadLoop?.cancel()
        let mine = generation
        threadLoop = Task { [weak self] in
            var backoff = 2.0
            while !Task.isCancelled, let self, self.openThread?.id == thread.id {
                guard let socket = try? PhoneRelay.shared.connection(host: host) else { break }
                self.threadSocket = socket
                let started = ContinuousClock.now
                // The relay stops routing a phone socket after five minutes.
                let expiry = Task { try await Task.sleep(for: .seconds(285)); socket.cancel(with: .goingAway, reason: nil) }
                self.activeRequest = UUID().uuidString
                do {
                    try await self.write(RelayFrame(type: "open", request: self.activeRequest, thread: thread.id, details: true), on: socket)
                    while !Task.isCancelled {
                        guard case .string(let raw) = try await socket.receive() else { break }
                        let frame = try JSONDecoder().decode(RelayFrame.self, from: Data(raw.utf8))
                        self.handle(frame, thread: thread.id)
                    }
                } catch {}
                expiry.cancel()
                socket.cancel(with: .goingAway, reason: nil)
                // A replaced loop leaves the new thread's sends and cards alone.
                guard !Task.isCancelled, self.generation == mine else { return }
                if self.threadSocket === socket { self.threadSocket = nil }
                self.failWaiters()
                if started.duration(to: .now) >= .seconds(30) { backoff = 2 }
                if !(await self.refresh()) {
                    try? await Task.sleep(for: .seconds(backoff))
                    backoff = min(backoff * 2, 30)
                }
            }
            // Ended on its own: let the next refresh subscribe again.
            if let self, self.generation == mine { self.threadLoop = nil }
        }
    }

    private func write(_ frame: RelayFrame, on socket: URLSessionWebSocketTask) async throws {
        let bytes = try JSONEncoder().encode(frame)
        try await socket.send(.string(String(decoding: bytes, as: UTF8.self)))
    }

    private func failWaiters() {
        for (_, waiter) in sendWaiters { waiter.resume(throwing: RelayError.offline) }
        sendWaiters = [:]
        sendingText = [:]
        streaming = false
        for (_, card) in answeringApprovals where !approvals.contains(card) { approvals.append(card) }
        answeringApprovals = [:]
        answering = [:]
    }

    /// Asks the Mac for the open thread again: after a run ends, or when a send on it failed (the
    /// Mac stops a channel's watcher when a send arrives on it, so it must be reopened).
    private func reopen(_ thread: String) {
        streaming = false
        activeRequest = UUID().uuidString
        guard let socket = threadSocket else { return }
        let open = RelayFrame(type: "open", request: activeRequest, thread: thread, details: true)
        Task { try? await self.write(open, on: socket) }
    }

    private func handle(_ frame: RelayFrame, thread: String) {
        if let waiter = sendWaiters[frame.request], frame.type == "accepted" || frame.type == "error" {
            sendWaiters[frame.request] = nil
            if frame.type == "accepted" {
                // The person's bubble goes in before Arca's reply starts streaming under it.
                if let text = sendingText.removeValue(forKey: frame.request) {
                    messages.append(RelayMessage(id: "user-" + frame.request, role: "user", text: text))
                }
                waiter.resume()
            } else {
                waiter.resume(throwing: RelayError.offline)
                reopen(thread)
            }
            return
        }
        if let card = answeringApprovals.removeValue(forKey: frame.request) {
            if frame.type != "approved" {
                failedApproval = card.id
                if !approvals.contains(card) { approvals.append(card) }
            }
            return
        }
        if let id = answering.removeValue(forKey: frame.request) {
            if frame.type == "answered" { questions.removeAll { $0.id == id } } else { failedAnswers.insert(id) }
            return
        }
        guard frame.request == activeRequest else { return }
        switch frame.type {
        case "snapshot":
            messages = frame.messages ?? []
            questions = frame.pendingQuestions ?? []
            approvals = frame.pendingApprovals ?? []
            streaming = frame.runInProgress == true
            cache.messages[thread] = Array(messages.suffix(60))
            saveCache()
        case "questions":
            questions = frame.pendingQuestions ?? []
            if let cards = frame.pendingApprovals { approvals = cards }
        case "reply", "delta":
            if let i = messages.firstIndex(where: { $0.id == frame.request }) {
                messages[i].text = (frame.type == "delta" ? messages[i].text : "") + (frame.text ?? "")
            } else {
                messages.append(RelayMessage(id: frame.request, role: "assistant", text: frame.text ?? ""))
            }
        case "done", "error":
            // Read the stored turn (or recover from a failed one) and keep listening.
            reopen(thread)
        default: break
        }
    }

    // MARK: - Sending

    /// Sends to the open Mac thread now, or queues it when the Mac is away. A message with no
    /// thread open asks the Mac for a new thread.
    func send(_ text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, showsMac else { return }
        let thread = drafting ? nil : openThread?.id
        guard outbox.enqueue(trimmed, thread: thread, draft: drafting ? draftKey : nil) != nil else { return }
        Task { await flushOutbox() }
    }

    /// Flushes the outbox in order while the Mac is reachable.
    func flushOutbox() async {
        guard state == .online, !outbox.items.isEmpty else { return }
        await outbox.flush(create: { [weak self] title in
            guard let self else { throw RelayError.offline }
            let reply = try await self.request(RelayFrame(type: "create", request: UUID().uuidString, title: title))
            guard reply.type == "created", let id = reply.threadId else { throw RelayError.offline }
            let made = RelayThread(id: id, title: reply.title ?? title, status: "connecting", tier: 1)
            self.threads.insert(made, at: self.threads.firstIndex { ($0.tier ?? 3) > 1 } ?? self.threads.count)
            if self.drafting {
                let key = self.draftKey
                self.open(made)
                // Keep typing into the same new thread until it is open.
                self.draftKey = key
            }
            return id
        }, send: { [weak self] item, thread in
            guard let self else { throw RelayError.offline }
            try await self.deliver(item, thread: thread)
        })
    }

    /// One message to the Mac: on the open thread's live socket when it is that thread (so the reply
    /// streams in), otherwise on a short socket. Returns once the Mac stored it.
    private func deliver(_ item: PhoneOutbox.Item, thread: String) async throws {
        let request = item.id
        let frame = RelayFrame(type: "send", request: request, thread: thread, text: item.text, details: true, approvalCards: true)
        if openThread?.id == thread, let socket = threadSocket {
            activeRequest = request
            streaming = true
            sendingText[request] = item.text
            try await withCheckedThrowingContinuation { (waiter: CheckedContinuation<Void, Error>) in
                sendWaiters[request] = waiter
                Task {
                    do { try await self.write(frame, on: socket) } catch {
                        if let w = self.sendWaiters.removeValue(forKey: request) { w.resume(throwing: error) }
                    }
                }
                // The Mac acknowledges as soon as it stored the message; never wait longer than this.
                Task {
                    try? await Task.sleep(for: .seconds(30))
                    if let w = self.sendWaiters.removeValue(forKey: request) {
                        self.sendingText[request] = nil
                        w.resume(throwing: RelayError.offline)
                        self.reopen(thread)
                    }
                }
            }
        } else {
            let reply = try await self.request(frame, timeout: 20)
            guard reply.type == "accepted" else { throw RelayError.offline }
            if openThread?.id == thread { messages.append(RelayMessage(id: "user-" + request, role: "user", text: item.text)) }
        }
    }

    // MARK: - Approvals and questions

    func approve(_ card: RelayApproval, decision: String) {
        guard card.parentId == nil, let thread = openThread?.id, let socket = threadSocket else {
            Task { await approveOnce(card, decision: decision) }
            return
        }
        let request = UUID().uuidString
        failedApproval = nil
        answeringApprovals[request] = card
        approvals.removeAll { $0.id == card.id }
        let frame = RelayFrame(type: "approve", request: request, thread: thread, approval: card.requestId,
                               decision: decision, child: card.threadId)
        Task { try? await write(frame, on: socket) }
    }

    /// Answers an approval outside the open thread (from the Actions list).
    func approveOnce(_ card: RelayApproval, decision: String) async {
        guard let thread = card.parentId ?? openThread?.id else { return }
        let frame = RelayFrame(type: "approve", request: UUID().uuidString, thread: thread, approval: card.requestId,
                               decision: decision, child: card.threadId)
        if let reply = try? await request(frame), reply.type == "approved" {
            approvals.removeAll { $0.id == card.id }
            inbox.removeAll { $0.id == card.id && $0.parentId == card.parentId }
            _ = await refresh()
        } else {
            failedApproval = card.id
        }
    }

    func answer(_ id: String, values: [String: RelayAnswer]) {
        guard let socket = threadSocket, let thread = openThread?.id, !answering.values.contains(id) else { return }
        let frame = RelayFrame(type: "answer", request: UUID().uuidString, thread: thread, question: id, answers: values)
        answering[frame.request] = id
        failedAnswers.remove(id)
        Task { try? await write(frame, on: socket) }
    }

    // MARK: - Cache

    private func loadCache() {
        guard let raw = AccountDefaults.string(cacheKey), let value = try? JSONDecoder().decode(Cache.self, from: Data(raw.utf8)) else { return }
        cache = value
        host = value.host
        threads = value.threads
        lastSeen = value.lastSeen
        if value.host != nil { state = .offline }
    }

    private func saveCache() {
        #if DEBUG && targetEnvironment(simulator)
        if PhoneMacFixture.isActive { return }
        #endif
        guard let data = try? JSONEncoder().encode(cache) else { return }
        AccountDefaults.set(String(decoding: data, as: UTF8.self), for: cacheKey)
    }

    #if DEBUG && targetEnvironment(simulator)
    fileprivate func applyFixture(state: State, threads: [RelayThread], open: RelayThread?, messages: [RelayMessage],
                                  approvals: [RelayApproval], lastSeen: Date?, outbox texts: [String]) {
        self.state = state
        self.host = "fixture-mac"
        self.threads = threads
        self.openThread = open
        self.messages = messages
        self.approvals = approvals
        self.lastSeen = lastSeen
        self.inbox = approvals.map { var a = $0; a.parentId = open?.id; a.parentTitle = open?.title; return a }
        if outbox.items.isEmpty { for text in texts { outbox.enqueue(text, thread: open?.id) } }
    }
    #endif
}

#if DEBUG && targetEnvironment(simulator)
/// `-arcaMacFixture online|offline|approvals` — simulator screenshots with sample Mac data; nothing leaves the phone.
enum PhoneMacFixture {
    static var mode: String? {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-arcaMacFixture"), args.indices.contains(i + 1) else { return nil }
        return args[i + 1]
    }
    static var isActive: Bool { mode != nil }

    @MainActor static func apply(to link: PhoneMacLink) -> Bool {
        guard let mode else { return false }
        let iso = ISO8601DateFormatter()
        let ago = { (minutes: Double) in iso.string(from: Date.now.addingTimeInterval(-minutes * 60)) }
        var threads = [
            RelayThread(id: "main", title: "메인 관제", updatedAt: ago(2), status: nil, tier: -1, pinned: false, main: true),
            RelayThread(id: "t-login", title: "로그인 오류 고치기", projectId: "arca-app", projectTitle: "Arca app", updatedAt: ago(40),
                        status: "approval", tier: 0, provider: "claudeAgent", branch: "fix/login", diff: .init(additions: 48, deletions: 12), waitingSince: ago(7)),
            RelayThread(id: "t-relay", title: "릴레이 승인 카드 연결", projectId: "arca-desktop", projectTitle: "Arca desktop", updatedAt: ago(1),
                        status: "working", tier: 1, provider: "codex", branch: "phone/mac-remote", diff: .init(additions: 312, deletions: 40)),
            RelayThread(id: "t-ir", title: "IR 덱 숫자 맞추기", projectId: "ir", projectTitle: "투자 자료", updatedAt: ago(180),
                        status: nil, tier: 2, pinned: true, provider: "claudeAgent"),
            RelayThread(id: "t-notes", title: "회의록 요약 품질 점검", projectId: "arca-app", projectTitle: "Arca app", updatedAt: ago(60 * 5),
                        status: "completed", tier: 3, provider: "codex", diff: .init(additions: 9, deletions: 2)),
            RelayThread(id: "t-ergo", title: "Ergo 릴스 캡션 다듬기", projectId: "content", projectTitle: "콘텐츠", updatedAt: ago(60 * 26),
                        status: nil, tier: 3, provider: "claudeAgent"),
        ]
        if mode == "offline" { for i in threads.indices { threads[i].status = nil } }
        let messages = [
            RelayMessage(id: "m1", role: "user", text: "로그인 오류 원인 찾아서 고쳐 줘. 테스트도 돌려 주고."),
            RelayMessage(id: "m2", role: "assistant", text: "원인은 토큰 갱신이 만료 직후 한 번 더 호출되는 경쟁 상태였어요. `AuthSession.refresh()`에 잠금을 넣고 회귀 테스트 2개를 추가했어요.\n\n이제 전체 테스트를 실행하려고 해요."),
        ]
        let approval = RelayApproval(requestId: "req-1", kind: "command", appName: "Shell", prompt: "`pnpm test --filter auth` 실행",
                                     reason: "수정한 로그인 코드가 통과하는지 확인해요.",
                                     options: [.init(decision: "accept", label: "이번만 허용"), .init(decision: "acceptForSession", label: "이 대화에서 계속 허용"),
                                               .init(decision: "decline", label: "거절")])
        switch mode {
        case "offline":
            link.applyFixture(state: .offline, threads: threads, open: threads[1], messages: messages, approvals: [],
                              lastSeen: .now.addingTimeInterval(-38 * 60), outbox: ["끝나면 PR 초안까지 만들어 줘"])
        case "drawer", "online":
            link.applyFixture(state: .online, threads: threads, open: threads[0], messages: [
                RelayMessage(id: "a", role: "assistant", text: "좋은 아침이에요. 밤사이 끝난 작업 2개, 승인 기다리는 작업 1개가 있어요."),
                RelayMessage(id: "b", role: "user", text: "승인 필요한 거 뭐야?"),
                RelayMessage(id: "c", role: "assistant", text: "Arca app의 **로그인 오류 고치기**에서 테스트 실행 허락을 기다려요. 열어서 바로 승인할 수 있어요."),
            ], approvals: [], lastSeen: .now, outbox: [])
        default:
            link.applyFixture(state: .online, threads: threads, open: threads[1], messages: messages, approvals: [approval],
                              lastSeen: .now, outbox: [])
        }
        return true
    }
}
#endif
#endif
