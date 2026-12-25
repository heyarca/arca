import Foundation
import ArcaVoiceCore
#if os(iOS)
import AVFoundation
import UIKit
#endif

/// One recording, from the user's start to the user's stop — nothing else ends
/// it.
///
/// `MicCapture` heals everything it can in place, but when it gives up
/// (`.stopped`) the old code closed the whole recording: a meeting the user
/// left running simply ended. Here that only ends the current *part*: what was
/// written is closed and kept, and a fresh capture is opened into the next
/// `part-N` directory of the same session, retried forever with backoff (capped
/// at 30 s) and immediately whenever the app comes forward, an interruption
/// ends, or the audio route changes. `stop()` — the user — is the only exit,
/// and it folds the parts back into one file per channel.
public actor ContinuousCapture: CaptureSession {
    public nonisolated let buffers: AsyncStream<CapturedBuffer>
    public nonisolated let health: AsyncStream<CaptureHealth>
    private nonisolated let bufferContinuation: AsyncStream<CapturedBuffer>.Continuation
    private nonisolated let healthContinuation: AsyncStream<CaptureHealth>.Continuation

    private let engine: any AudioCaptureEngine
    private let config: CaptureConfig
    private let sleep: @Sendable (TimeInterval) async throws -> Void

    private var current: (any CaptureSession)?
    /// Bumped per part so a late event from a part already replaced is ignored.
    private var partID = 0
    private var restartTask: Task<Void, Never>?
    private var stopped = false
    /// True while a part is opening or closing. Actor calls interleave at every
    /// await, and a retry trigger landing then must not open a second part.
    private var busy = false
    /// Seconds in parts already closed (plus, on a resume after a kill, what
    /// the killed run left on disk). Keeps buffer timestamps running across
    /// parts so the transcript doesn't restart at 0:00.
    private var elapsedBase: TimeInterval
    /// What was on disk before this capture began; 0 for a fresh recording.
    public nonisolated let resumedOffset: TimeInterval
    private var observers: [NSObjectProtocol] = []

    // MARK: - Every live capture, so none can be orphaned

    /// Captures between `start()`/`resume()` and `stop()`. Held strongly on
    /// purpose: a capture nobody references any more still owns the mic, and
    /// this is the only handle left to close it. 11-05: two overlapping taps
    /// each opened one, the app kept the second, and the first recorded on
    /// after the user's stop with the orange dot on.
    private nonisolated(unsafe) static var registry: [ObjectIdentifier: ContinuousCapture] = [:]
    private static let registryLock = NSLock()

    private nonisolated static func register(_ capture: ContinuousCapture) {
        registryLock.withLock { registry[ObjectIdentifier(capture)] = capture }
    }

    private nonisolated static func unregister(_ capture: ContinuousCapture) {
        _ = registryLock.withLock { registry.removeValue(forKey: ObjectIdentifier(capture)) }
    }

    /// How many captures are open in this process right now.
    public nonisolated static var liveCount: Int { registryLock.withLock { registry.count } }

    /// The open captures right now, other than `keeping`. Synchronous so a
    /// caller can take the snapshot in the same breath as checking that
    /// nothing is starting — a capture registered later is never in it.
    public nonisolated static func openCaptures(except keeping: ContinuousCapture? = nil) -> [ContinuousCapture] {
        registryLock.withLock { registry.values.filter { $0 !== keeping } }
    }

    /// Closes every open capture except `keeping`. Returns how many it closed.
    @discardableResult
    public static func stopOthers(keeping: ContinuousCapture?) async -> Int {
        await stopAll(openCaptures(except: keeping))
    }

    /// Closes exactly these captures (a snapshot from `openCaptures`).
    @discardableResult
    public static func stopAll(_ doomed: [ContinuousCapture]) async -> Int {
        for capture in doomed {
            CaptureTrace.log("continuous: closing a capture nothing owns any more")
            _ = try? await capture.stop()
        }
        return doomed.count
    }

    static let maxRetryDelay: TimeInterval = 30
    static let restartReason = L(
        "녹음이 잠깐 멈췄어요 — 다시 붙이는 중이에요. 지금까지 녹음은 저장돼 있어요.",
        "Recording paused for a moment — reconnecting. Everything so far is saved.")

    public init(engine: any AudioCaptureEngine, config: CaptureConfig,
                sleep: @escaping @Sendable (TimeInterval) async throws -> Void = {
                    try await Task.sleep(for: .seconds($0))
                }) {
        self.engine = engine
        self.config = config
        self.sleep = sleep
        let onDisk = RecordingParts.recordedDuration(in: config.outputDirectory)
        self.elapsedBase = onDisk
        self.resumedOffset = onDisk
        (buffers, bufferContinuation) = AsyncStream.makeStream(bufferingPolicy: .bufferingNewest(256))
        // Unbounded: every health transition matters to the surface.
        (health, healthContinuation) = AsyncStream.makeStream(bufferingPolicy: .unbounded)
    }

    /// A user's fresh start: the first part must open, or the start fails the
    /// way it always did (permission denied, no input).
    public func start() async throws {
        Self.register(self)
        do {
            try await startPart()
        } catch {
            Self.unregister(self)
            throw error
        }
        guard !stopped else { return }
        registerTriggers()
    }

    /// Picks a recording back up after a kill. Never throws — the mic may not
    /// be available yet (launched in the background), so it keeps trying like
    /// any other restart until it is.
    public func resume() {
        guard !stopped else { return }
        Self.register(self)
        registerTriggers()
        healthContinuation.yield(.interrupted(reason: Self.restartReason))
        scheduleRestart()
    }

    /// Skip the backoff and try now. No-op while a part is running.
    public func retryNow() {
        guard !stopped, !busy, current == nil else { return }
        CaptureTrace.log("continuous: immediate retry")
        scheduleRestart()
    }

    /// Safe to call more than once and from several places at once (the
    /// user's stop, a reset, the orphan sweep): every caller waits for the
    /// same single teardown, so a file is never folded while still open.
    public func stop() async throws -> CaptureArtifacts {
        if let stopTask { return try await stopTask.value }
        let task = Task { try await self.performStop() }
        stopTask = task
        return try await task.value
    }

    private var stopTask: Task<CaptureArtifacts, Error>?

    private func performStop() async throws -> CaptureArtifacts {
        stopped = true
        defer { Self.unregister(self) }
        restartTask?.cancel()
        restartTask = nil
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
        observers = []
        // A restart mid-open would otherwise land its part after the merge.
        for _ in 0..<250 where busy { try? await Task.sleep(for: .milliseconds(20)) }
        await closeCurrentPart()
        bufferContinuation.finish()
        healthContinuation.finish()
        let files = RecordingParts.consolidate(directory: config.outputDirectory)
        guard !files.isEmpty else { throw CaptureError.formatUnavailable }
        CaptureTrace.log("continuous: stopped by user — \(Int(elapsedBase))s, \(files.count) channel(s)")
        return CaptureArtifacts(files: files, duration: elapsedBase)
    }

    // MARK: - Parts

    private func startPart() async throws {
        busy = true
        defer { busy = false }
        let directory = RecordingParts.nextPartDirectory(in: config.outputDirectory)
        var partConfig = config
        partConfig.outputDirectory = directory
        let session: any CaptureSession
        do {
            session = try await engine.start(config: partConfig)
        } catch {
            // A failed attempt leaves an empty part behind; retrying every 30 s
            // for an hour must not leave 120 of them.
            if directory != config.outputDirectory {
                try? FileManager.default.removeItem(at: directory)
            }
            throw error
        }
        guard !stopped else {
            _ = try? await session.stop()
            return
        }
        partID += 1
        let id = partID
        current = session
        CaptureTrace.log("continuous: part \(id) capturing into \(directory.lastPathComponent)")

        let base = elapsedBase
        let out = bufferContinuation
        Task.detached(priority: .userInitiated) {
            for await buffer in session.buffers {
                out.yield(CapturedBuffer(channel: buffer.channel, buffer: buffer.buffer,
                                         elapsed: base + buffer.elapsed))
            }
        }
        Task { [weak self] in
            for await health in session.health {
                await self?.handle(health, partID: id)
            }
        }
    }

    private func closeCurrentPart() async {
        guard let session = current else { return }
        busy = true
        defer { busy = false }
        current = nil
        if let artifacts = try? await session.stop() {
            elapsedBase += artifacts.duration
        }
    }

    private func handle(_ health: CaptureHealth, partID id: Int) async {
        guard id == partID, !stopped else { return }
        switch health {
        case .capturing, .interrupted:
            healthContinuation.yield(health)
        case .stopped(let reason):
            // The part is dead, the recording is not.
            CaptureTrace.log("continuous: part \(id) lost (\(reason)) — closing it, restarting")
            healthContinuation.yield(.interrupted(reason: Self.restartReason))
            await closeCurrentPart()
            scheduleRestart()
        }
    }

    private func scheduleRestart() {
        guard !stopped, !busy, current == nil else { return }
        restartTask?.cancel()
        restartTask = Task { await self.restartLoop() }
    }

    private func restartLoop() async {
        var attempt = 0
        while !Task.isCancelled, !stopped, current == nil {
            do {
                try await startPart()
                // Not "capturing" yet: the part says so when its sound arrives.
                if current != nil {
                    CaptureTrace.log("continuous: reattached after \(attempt) failed attempt(s)")
                }
                return
            } catch {
                attempt += 1
                CaptureTrace.log("continuous: restart attempt \(attempt) failed — \(error)")
            }
            do { try await sleep(Self.retryDelay(afterAttempt: attempt)) } catch { return }
        }
    }

    /// 0.5 s, 1, 2, 4 … capped at 30 s — forever.
    static func retryDelay(afterAttempt attempt: Int) -> TimeInterval {
        min(maxRetryDelay, 0.5 * pow(2, Double(max(0, attempt - 1))))
    }

    // MARK: - Immediate-retry triggers

    private func registerTriggers() {
        #if os(iOS)
        guard observers.isEmpty else { return }
        let center = NotificationCenter.default
        let names: [Notification.Name] = [
            UIApplication.didBecomeActiveNotification,
            AVAudioSession.interruptionNotification,
            AVAudioSession.routeChangeNotification,
            AVAudioSession.mediaServicesWereResetNotification,
        ]
        for name in names {
            observers.append(center.addObserver(forName: name, object: nil, queue: nil) { [weak self] note in
                // An interruption *beginning* is not a moment the mic is free.
                if note.name == AVAudioSession.interruptionNotification,
                   let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                   AVAudioSession.InterruptionType(rawValue: raw) == .began { return }
                Task { await self?.retryNow() }
            })
        }
        #endif
    }
}
