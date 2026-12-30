import Foundation
import NotchCore

/// Reads the local Arca daemon on 127.0.0.1 with the bearer the shell handed over on stdin.
/// Nothing is cached on disk (ephemeral session) and nothing is written.
final class Daemon: @unchecked Sendable {
    private let base: String
    private let bearer: String
    private let session: URLSession
    /// Sends wait for the engine to take the turn, which can start it first: a longer quiet limit.
    private let sends: URLSession

    init(port: Int, bearer: String, configuration: URLSessionConfiguration = .ephemeral) {
        base = "http://127.0.0.1:\(port)"
        self.bearer = bearer
        let config = configuration
        config.timeoutIntervalForRequest = 5
        config.httpMaximumConnectionsPerHost = 2
        config.urlCache = nil
        config.connectionProxyDictionary = [:]
        session = URLSession(configuration: config)
        let slow = config.copy() as! URLSessionConfiguration
        slow.timeoutIntervalForRequest = 60
        sends = URLSession(configuration: slow)
    }

    /// nil when the daemon is unreachable; otherwise the HTTP status and body. `slow` waits up to a
    /// minute for the answer: a send to several people takes that long, and giving up early would
    /// only leave the person unsure whether it left.
    func call(_ method: String, _ path: String, body: Data? = nil, slow: Bool = false) async -> (status: Int, data: Data)? {
        guard let url = URL(string: base + path) else { return nil }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let body {
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        if slow { request.timeoutInterval = 60 }
        guard let (data, response) = try? await (slow ? sends : session).data(for: request),
              let http = response as? HTTPURLResponse else { return nil }
        return (http.statusCode, data)
    }

    func captureStatus() async -> Capture? {
        guard let response = await call("POST", "/v3/meetings/capture/status", body: Data("{}".utf8)),
              response.status == 200 else { return nil }
        return try? JSONDecoder().decode(Capture.self, from: response.data)
    }

    func get(_ path: String) async -> Data? {
        guard let result = await call("GET", path), result.status == 200 else { return nil }
        return result.data
    }

    /// Sends a chat message. A turn that starts now answers with an event stream once the engine
    /// took it; the helper only needs to know it was accepted, so it hangs up on the headers and the
    /// run goes on in the daemon. A queued message answers 202 at once.
    func sendMessage(_ path: String, body: Data) async -> Bool {
        guard let url = URL(string: base + path) else { return false }
        var request = URLRequest(url: url, timeoutInterval: 60)
        request.httpMethod = "POST"
        request.httpBody = body
        request.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        guard let (bytes, response) = try? await sends.bytes(for: request) else { return false }
        bytes.task.cancel()
        return ((response as? HTTPURLResponse)?.statusCode).map { (200..<300).contains($0) } ?? false
    }
}

/// A thread or record id as one URL path segment.
func segment(_ id: String) -> String? {
    id.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_:")))
}

/// Polls the daemon only as often as the notch can show a difference. The thread list (a cached
/// file read on the daemon side that never wakes the engine) every 5 s, every 2 s while a run works
/// or the panel is open, and right away when the shell forwards a chat event. The recording state
/// every 10 s (6 s while one runs; the timer ticks locally), recent meetings every 30 s, and the
/// to-dos (asks and promises) every 20 s, only while the panel is open. Asleep displays stop the reads.
@MainActor
final class Poller {
    private let daemon: Daemon
    private let model: NotchModel
    private var loop: Task<Void, Never>?
    private var sleeper: Task<Void, Never>?
    private var dirty = false
    private var asleep = false
    private var threads: [ThreadRow] = []
    /// Running threads whose detail says they wait on the person.
    private var asking: [String: ThreadStatus] = [:]
    private var checkedDetails = false
    private var capture: Capture?
    private var captureAt = Date.distantPast
    private var recentAt = Date.distantPast
    /// When a recording was last seen running: the notes of a meeting that just ended follow soon.
    private var lastCaptureAt = Date.distantPast
    private var share: (id: String, state: ShareState?, at: Date)?
    /// The approve-to-send route ships with the share feature; an older daemon answers 404.
    private var shareMissingAt = Date.distantPast
    /// The sidebar's main chat, from the window.
    var mainId: String? { didSet { if mainId != oldValue { nudge() } } }
    private var asks: [AskRow] = []
    private var promises: PromiseIndex?
    private var todosAt = Date.distantPast
    /// To-dos checked off here: hidden until the daemon stops listing them.
    private var done: Set<String> = []
    private var checks: [String: Task<Void, Never>] = [:]

    init(daemon: Daemon, model: NotchModel) {
        self.daemon = daemon
        self.model = model
    }

    func start() {
        loop = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                let urgent = self.dirty
                self.dirty = false
                if !self.asleep { await self.tick(urgent: urgent) }
                let interval: Double = self.asleep ? 60 : self.dirty ? 0.15 : self.fast ? 2 : 5
                let nap = Task { _ = try? await Task.sleep(nanoseconds: UInt64(interval * 1_000_000_000)) }
                self.sleeper = nap
                await nap.value
                self.sleeper = nil
            }
        }
    }

    func stop() {
        loop?.cancel()
        sleeper?.cancel()
    }

    private var fast: Bool { model.expanded || model.snap.busy > 0 }

    /// Read now (a chat event or the panel opened).
    func nudge() {
        dirty = true
        sleeper?.cancel()
    }

    func setAsleep(_ value: Bool) {
        asleep = value
        if !value { nudge() }
    }

    func tick(urgent: Bool) async {
        let now = Date()
        // First, because the thread list can wait for the engine, and Record has to answer at once.
        if urgent || now.timeIntervalSince(captureAt) >= (capture?.active == true ? 6 : 10) {
            captureAt = now
            capture = await daemon.captureStatus()
            if capture?.active != true, capture?.phase != "idle" { model.offers?.captureChanged(capture) }
            if capture?.active == true { lastCaptureAt = now }
            show(now)
        }
        // Meetings first: the thread list can wait for the engine, and a finished meeting must not.
        // While a recording just ended or notes are being written, the list is read every 4 s so
        // "회의록 정리 중" and the send popup follow the real state; otherwise every 30 s.
        // Not while a recording runs (the notch has other things to do) and not when the offer is off.
        let settling = model.snap.notesWorking != nil || now.timeIntervalSince(lastCaptureAt) < 180
        let interval = meetingPollInterval(settling: settling, offerEnabled: model.offers?.enabled ?? false, recording: model.capture != nil)
        if urgent || now.timeIntervalSince(recentAt) >= interval {
            recentAt = now
            if let data = await daemon.get("/v3/meetings/recent"), let rows = try? JSONDecoder().decode([MeetingRow].self, from: data) {
                model.recent = rows
            }
            // The share state is read only when it can matter: not while a recording runs and not when
            // the offer is switched off (the "notes ready" badge then waits for the next calm moment).
            let offerOn = model.offers?.enabled == true && capture?.phase == "idle"
            if offerOn, model.capture == nil, let candidate = notesCandidate(model.recent, now: now), now.timeIntervalSince(shareMissingAt) > 600 {
                let result = await daemon.call("GET", "/v3/meetings/\(candidate.id)/share")
                if result?.status == 404 { shareMissingAt = now }
                let state = result.flatMap { $0.status == 200 ? try? JSONDecoder().decode(ShareState.self, from: $0.data) : nil }
                share = (candidate.id, state, now)
            }
            if !asleep, offerOn, model.capture == nil, !model.offer.visible,
               let data = await daemon.get("/v3/meetings/recent?offers=true"),
               let rows = try? JSONDecoder().decode([MeetingRow].self, from: data) {
                await model.offers?.considerNext(rows, now: now)
            }
            show(now)
        }
        if let data = await daemon.get("/v3/chat/threads"), let rows = decodeThreads(data) { threads = rows }
        // A run's approval or question only shows in its detail. Read the details of running threads
        // on the first tick and after a chat event; afterwards only of the ones already asking.
        let running = Set(threads.filter { $0.threadStatus?.busy == true }.map(\.id))
        asking = asking.filter { running.contains($0.key) }
        for id in (urgent || !checkedDetails ? Array(running.prefix(8)) : Array(asking.keys)) {
            guard let path = segment(id),
                  let data = await daemon.get("/v3/chat/threads/\(path)") else { continue }
            asking[id] = (try? JSONDecoder().decode(ThreadWaits.self, from: data))?.status
        }
        checkedDetails = true
        if model.expanded, urgent || now.timeIntervalSince(todosAt) >= 20 {
            todosAt = now
            if let data = await daemon.get("/v3/chat/asks"), let rows = try? JSONDecoder().decode([AskRow].self, from: data) { asks = rows }
            if let data = await daemon.get("/v3/memory") { promises = try? JSONDecoder().decode(PromiseIndex.self, from: data) }
            // Forget a check once the daemon no longer lists the row.
            let listed = Set(asks.map { "ask:\($0.id)" } + (promises?.promises.map { "promise:\($0.id)" } ?? []))
            done = done.filter { listed.contains($0) || checks[$0] != nil }
        }
        showTodos(now)
        show(now)
    }

    private func show(_ now: Date) {
        let candidate = notesCandidate(model.recent, now: now)
        let shareState = capture?.phase == "idle" && candidate != nil && share?.id == candidate?.id ? share?.state : nil
        model.apply(snapshot(threads: threads, asking: asking, mainId: mainId, capture: capture, notes: candidate, share: shareState,
                             working: notesWorking(model.recent, now: now), now: now))
    }

    private func showTodos(_ now: Date) {
        let next = todos(asks: asks, index: promises, done: done, now: now)
        if next != model.todos { model.todos = next }
    }

    /// Checks a to-do off after a short beat in which a second click takes it back.
    func toggleCheck(_ item: TodoItem) {
        if let pending = checks.removeValue(forKey: item.key) {
            pending.cancel()
            model.checking.remove(item.key)
            return
        }
        model.checking.insert(item.key)
        checks[item.key] = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1.6))
            guard let self, !Task.isCancelled else { return }
            let ok = await self.complete(item)
            self.checks[item.key] = nil
            if ok { self.done.insert(item.key) }
            self.model.checking.remove(item.key)
            self.showTodos(Date())
            self.nudge()
        }
    }

    private func complete(_ item: TodoItem) async -> Bool {
        let body = Data(#"{"action":"done"}"#.utf8)
        guard let id = segment(item.id) else { return false }
        let path: String
        switch item.kind {
        case .ask:
            guard let thread = item.threadId.flatMap(segment) else { return false }
            path = "/v3/chat/threads/\(thread)/asks/\(id)"
        case .promise:
            path = "/v3/brain/promises/\(id)/state"
        }
        return await daemon.call("POST", path, body: body).map { (200..<300).contains($0.status) } ?? false
    }

    /// One line to the main chat, as its composer would send it.
    func sendToMain(_ text: String) async -> Bool {
        guard let id = mainId, let path = segment(id),
              let body = mainMessageBody(text: text, messageId: UUID().uuidString.lowercased(), busy: model.snap.main?.status?.busy == true)
        else { return false }
        let ok = await daemon.sendMessage("/v3/chat/threads/\(path)/messages", body: body)
        nudge()
        return ok
    }
}
