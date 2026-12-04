import Foundation
import NotchCore

/// Reads the local Arca daemon on 127.0.0.1 with the bearer the shell handed over on stdin.
/// Nothing is cached on disk (ephemeral session) and nothing is written.
final class Daemon: @unchecked Sendable {
    private let base: String
    private let bearer: String
    private let session: URLSession

    init(port: Int, bearer: String) {
        base = "http://127.0.0.1:\(port)"
        self.bearer = bearer
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 5
        config.httpMaximumConnectionsPerHost = 2
        config.urlCache = nil
        config.connectionProxyDictionary = [:]
        session = URLSession(configuration: config)
    }

    /// nil when the daemon is unreachable; otherwise the HTTP status and body.
    func call(_ method: String, _ path: String, body: Data? = nil) async -> (status: Int, data: Data)? {
        guard let url = URL(string: base + path) else { return nil }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let body {
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        guard let (data, response) = try? await session.data(for: request),
              let http = response as? HTTPURLResponse else { return nil }
        return (http.statusCode, data)
    }

    func get(_ path: String) async -> Data? {
        guard let result = await call("GET", path), result.status == 200 else { return nil }
        return result.data
    }
}

/// Polls the daemon only as often as the notch can show a difference. The thread list (a cached
/// file read on the daemon side that never wakes the engine) every 5 s, every 2 s while a run works
/// or the panel is open, and right away when the shell forwards a chat event. The recording state
/// every 10 s (6 s while one runs; the timer ticks locally), recent meetings every 30 s.
/// Asleep displays stop the reads.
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
    private var share: (id: String, state: ShareState?, at: Date)?
    /// The approve-to-send route ships with the share feature; an older daemon answers 404.
    private var shareMissingAt = Date.distantPast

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

    private func tick(urgent: Bool) async {
        let now = Date()
        if let data = await daemon.get("/v3/chat/threads"), let rows = decodeThreads(data) { threads = rows }
        // A run's approval or question only shows in its detail. Read the details of running threads
        // on the first tick and after a chat event; afterwards only of the ones already asking.
        let running = Set(threads.filter { $0.threadStatus?.busy == true }.map(\.id))
        asking = asking.filter { running.contains($0.key) }
        for id in (urgent || !checkedDetails ? Array(running.prefix(8)) : Array(asking.keys)) {
            guard let path = id.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_:"))),
                  let data = await daemon.get("/v3/chat/threads/\(path)") else { continue }
            asking[id] = (try? JSONDecoder().decode(ThreadWaits.self, from: data))?.status
        }
        checkedDetails = true
        if urgent || now.timeIntervalSince(captureAt) >= (capture?.recording == true ? 6 : 10) {
            captureAt = now
            let result = await daemon.call("POST", "/v3/meetings/capture/status", body: Data("{}".utf8))
            capture = result.flatMap { $0.status == 200 ? try? JSONDecoder().decode(Capture.self, from: $0.data) : nil }
        }
        if urgent || now.timeIntervalSince(recentAt) >= 30 {
            recentAt = now
            if let data = await daemon.get("/v3/meetings/recent"), let rows = try? JSONDecoder().decode([MeetingRow].self, from: data) {
                model.recent = rows
            }
            if let candidate = notesCandidate(model.recent, now: now), now.timeIntervalSince(shareMissingAt) > 600 {
                let result = await daemon.call("GET", "/v3/meetings/\(candidate.id)/share")
                if result?.status == 404 { shareMissingAt = now }
                let state = result.flatMap { $0.status == 200 ? try? JSONDecoder().decode(ShareState.self, from: $0.data) : nil }
                share = (candidate.id, state, now)
            }
            if model.expanded, let data = await daemon.get("/v3/meetings"),
               let index = try? JSONDecoder().decode(MeetingIndex.self, from: data) {
                model.index = index
            }
        }
        let candidate = notesCandidate(model.recent, now: now)
        let shareState = candidate != nil && share?.id == candidate?.id ? share?.state : nil
        model.apply(snapshot(threads: threads, asking: asking, capture: capture, notes: candidate, share: shareState, now: now))
    }
}
