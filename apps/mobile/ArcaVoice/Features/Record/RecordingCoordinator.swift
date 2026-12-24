import SwiftUI
import SwiftData
import AVFoundation
import ArcaVoiceKit

/// Orchestrates one recording: capture → per-channel live transcription →
/// persistence → background final pass (high-quality transcript + notes).
@MainActor
@Observable
final class RecordingCoordinator {
    enum Phase: Equatable {
        case idle
        case recording
        case stopping
    }

    private(set) var phase: Phase = .idle

    #if DEBUG
    private(set) var isInertPreview = false

    /// Screenshot-only state: no capture engine, audio session, persistence or network.
    func prepareInertRecordingPreview(of directoryName: String? = nil, health: CaptureHealth = .capturing) {
        guard phase == .idle, !isStarting else { return }
        isInertPreview = true
        self.directoryName = directoryName
        captureHealth = health
        startedAt = .now.addingTimeInterval(-1_122)
        micLevel = 0.35
        finalizedSegments = [
            LiveSegment(channel: .microphone,
                        text: L("통화 후 회의 요약과 수정한 자료를 보낼게요.", "I'll send the recap and revised deck after the call."),
                        start: 872, end: 878, isVolatile: false),
            LiveSegment(channel: .systemAudio,
                        text: L("계약서 초안은 금요일까지 검토할게요.", "I'll review the contract draft by Friday."),
                        start: 884, end: 890, isVolatile: false)
        ]
        phase = .recording
    }

    func resetInertRecordingPreview() {
        guard isInertPreview else { return }
        isInertPreview = false
        directoryName = nil
        startedAt = nil
        micLevel = 0
        finalizedSegments = []
        captureHealth = .capturing
        phase = .idle
    }
    #endif
    /// True while `start()` awaits the microphone. `phase` is still `.idle`
    /// then, so without this every tap in that window opened its own capture
    /// — and only the last one could ever be stopped (11-05: two captures
    /// open at once, one of them keeping the mic after the user's stop).
    private(set) var isStarting = false
    /// A stop that arrived while the mic was still opening.
    private var stopRequestedWhileStarting = false
    /// When the user last asked to stop — a tap right after is the same
    /// gesture repeating, not a new recording.
    private(set) var lastStopAt: Date?

    /// The phase including the start window, for `RecordingControl.decide`.
    var controlPhase: RecordingControl.Phase {
        if isStarting { return .starting }
        switch phase {
        case .idle: return .idle
        case .recording: return .recording
        case .stopping: return .stopping
        }
    }

    /// The user pressed stop before the mic finished opening: `start()`
    /// closes the capture as soon as it opens instead of recording.
    func cancelPendingStart() {
        guard isStarting else { return }
        stopRequestedWhileStarting = true
        lastStopAt = .now
    }
    private(set) var startedAt: Date?
    /// Whether audio is really reaching disk. The UI reads this instead of
    /// assuming that a non-nil `startedAt` means a live recording — an
    /// interruption stops capture without stopping the clock.
    private(set) var captureHealth: CaptureHealth = .capturing
    /// 0…1 microphone loudness, ~10×/s while recording — drives the ring
    /// around the pet so you can see it really hears you.
    private(set) var micLevel: Double = 0
    /// Finalized live segments, in arrival order.
    private(set) var finalizedSegments: [LiveSegment] = []
    /// The still-changing tail per channel, animated in the UI.
    private(set) var volatileSegments: [CaptureChannel: LiveSegment] = [:]
    var roughNotes: String = ""
    var includeSystemAudio = true
    /// Who the user said would be in this meeting, set before `start`.
    ///
    /// A property rather than a `start` parameter: nine call sites reach that
    /// method, most of them one-tap intents with no UI to ask from, and they all
    /// keep compiling this way.
    var plannedParticipants: [MeetingParticipant] = []

    /// Read here rather than taken from `AppServices` so the coordinator stays
    /// usable on its own; same default the rest of the app uses.
    static var ownerName: String {
        UserDefaults.standard.string(forKey: "ownerName") ?? "Me"
    }
    var errorMessage: String?
    /// Shown over the live transcript when the captions stop and the recording
    /// doesn't: a model on this device can't run while the phone is locked or
    /// too hot.
    private(set) var captionNotice: String?

    private var captureSession: ContinuousCapture?
    /// Whether a "recording paused" notice is scheduled for the current gap.
    private var pausedNoticeScheduled = false
    private var routerTask: Task<Void, Never>?
    private var healthTask: Task<Void, Never>?
    private var transcriberTasks: [Task<Void, Never>] = []
    private var preheat: Task<Void, Never>?
    private var directoryName: String?
    private var languageHints: [String] = []
    private var meetingApp: String?
    private var recordingStartedAt: Date?
    /// The row for the recording in progress, inserted at `start()`.
    private var liveRecord: RecordingSession?
    /// How many entries of `finalizedSegments` are already rows in the store.
    private var persistedSegmentCount = 0
    /// Seconds of this recording already on disk before the live transcriber
    /// started — non-zero only after resuming a killed recording, whose new
    /// transcriber counts from 0 again.
    private var segmentOffset: TimeInterval = 0
    private var segmentFlushTask: Task<Void, Never>?
    /// Utterances buffered before a write, and the deadline that flushes a
    /// partial batch. A kill then costs a few seconds of transcript instead of
    /// the whole session, without touching SwiftData on every word.
    private static let segmentFlushBatch = 6
    private static let segmentFlushDelay = Duration.seconds(5)

    /// The recording the user started and has not stopped, persisted so a kill
    /// can't end it: the next launch resumes exactly this one. Only rows named
    /// here are resumed — a stale `.recording` row from an older build is not
    /// something the user just left running.
    static var inProgressDirectory: String? {
        get { UserDefaults.standard.string(forKey: "recordingInProgressDirectory") }
        set { UserDefaults.standard.set(newValue, forKey: "recordingInProgressDirectory") }
    }

    /// Directory of the recording in progress. The launch-time recovery scan
    /// must not mistake it for the residue of a kill.
    var activeDirectoryName: String? { phase == .idle ? nil : directoryName }
    private let liveActivity = RecordingActivityController.shared

    /// Peak of the first channel mapped from -50…0 dBFS onto 0…1.
    nonisolated static func level(of buffer: AVAudioPCMBuffer) -> Double {
        guard let data = buffer.floatChannelData, buffer.frameLength > 0 else { return 0 }
        var peak: Float = 0
        for i in 0..<Int(buffer.frameLength) { peak = max(peak, abs(data[0][i])) }
        let db = 20 * log10(max(Double(peak), 1e-5))
        return min(1, max(0, (db + 50) / 50))
    }

    var displaySegments: [LiveSegment] {
        finalizedSegments + volatileSegments.values.sorted { $0.start < $1.start }
    }

    func start(modelContext: ModelContext, locale: Locale,
               languageHints: [String] = [], meetingApp: String? = nil) async {
        #if DEBUG
        guard !isInertPreview else { return }
        #endif
        guard phase == .idle, !isStarting else { return }
        isStarting = true
        stopRequestedWhileStarting = false
        defer { isStarting = false }
        errorMessage = nil
        finalizedSegments = []
        volatileSegments = [:]
        roughNotes = ""
        captureHealth = .capturing
        persistedSegmentCount = 0
        segmentOffset = 0
        liveRecord = nil
        self.languageHints = languageHints
        self.meetingApp = meetingApp

        // Idle means nothing records. A capture still open here is one the
        // app lost track of, and it would hold the mic forever.
        if await ContinuousCapture.stopOthers(keeping: nil) > 0 {
            DebugTrace.log("record: closed an orphaned capture before starting")
        }

        let engine = makeDefaultCaptureEngine()
        var channels = engine.availableChannels
        if !includeSystemAudio { channels.remove(.systemAudio) }

        let localChoice = EngineFactory.chosenLocalModel
        let dirName = UUID().uuidString
        let directory = SessionPaths.directory(for: dirName)

        do {
            #if DEBUG && targetEnvironment(simulator)
            if SidebarFixtureMode.isActive, ProcessInfo.processInfo.arguments.contains("-arcaFixtureMicrophoneDenied") {
                throw CaptureError.microphonePermissionDenied
            }
            #endif
            // Every part of this recording — including restarts after the mic
            // died — goes through one `ContinuousCapture`; only `stop()` ends it.
            let session = ContinuousCapture(
                engine: engine, config: CaptureConfig(channels: channels, outputDirectory: directory))
            try await session.start()
            if stopRequestedWhileStarting {
                // Stop won the race: release the mic now, keep nothing.
                _ = try? await session.stop()
                try? FileManager.default.removeItem(at: directory)
                DebugTrace.log("record: stop arrived while the mic was opening — closed it")
                await liveActivity.end()
                return
            }
            if let stale = captureSession {
                // Never drop a live capture on the floor: an unreferenced one
                // keeps the mic open with nothing left that can stop it.
                DebugTrace.log("record: a capture was still open at start — closing it")
                Task.detached { _ = try? await stale.stop() }
            }
            // Before the row: nothing may find this recording and not know
            // that it stays on this device.
            if let localChoice { pinLocal(localChoice, in: directory) }
            captureSession = session
            directoryName = dirName
            startedAt = .now
            recordingStartedAt = startedAt
            phase = .recording
            Self.inProgressDirectory = dirName
            BrainClient.track("recording_started")

            // Persisted before a single word is transcribed. Everything from here
            // on is recoverable: a kill leaves a row in `.recording` pointing at
            // this directory, which the launch-time scan turns into a real
            // processable session. Previously the row was only created in stop(),
            // so a kill mid-recording left audio on disk that nothing in the
            // app referenced and no screen could ever show. The audio itself is
            // a CAF (see `ChannelWriter`), readable however the process ends.
            let record = RecordingSession(
                title: Self.defaultTitle(startedAt: startedAt ?? .now),
                source: channels.contains(.systemAudio) ? .macMeeting : .voiceMemo,
                directoryName: dirName)
            record.locallyAuthoredForSharing = true
            record.onDeviceTranscriptionRaw = localChoice?.rawValue
            record.state = .recording
            record.meetingApp = meetingApp
            // A killed recording goes on with the people it began with.
            record.participants = plannedParticipants
            // Provisional assets: ChannelWriter's filenames are known up front.
            // stop() replaces them with what was actually written, and the
            // recovery scan drops any that never materialized.
            for channel in channels.sorted(by: { $0.rawValue < $1.rawValue }) {
                record.audioAssets.append(AudioAsset(
                    channel: channel,
                    relativePath: "\(dirName)/\(channel.rawValue).\(AudioFinalizer.recordingExtension)",
                    duration: 0))
            }
            record.note = SessionNote(roughMarkdown: "")
            modelContext.insert(record)
            do {
                try modelContext.save()
                liveRecord = record
            } catch {
                // Not fatal: recording continues and stop() will try again.
                DebugTrace.log("record: could not persist the session row at start — \(error)")
            }

            attachLivePipeline(session, channels: channels, locale: locale, localChoice: localChoice)
            if localChoice == nil { listenEarly(to: dirName, channels: channels) }

            liveActivity.start(title: L("회의를 녹음하는 중이에요", "Recording meeting"), startedAt: startedAt ?? .now)
            DebugTrace.log("record started, channels: \(channels.map(\.rawValue).sorted())")
        } catch {
            // CaptureError speaks Korean; anything else is a raw framework
            // string ("Session activation failed") that must not reach the alert.
            errorMessage = (error as? CaptureError)?.errorDescription
                ?? L("녹음을 시작하지 못했어요. 잠시 후 다시 눌러주세요.", "Couldn't start recording. Try again in a moment.")
            phase = .idle
            DebugTrace.log("record start failed: \(error)")
        }
    }

    private func pinLocal(_ choice: CohereSelection, in directory: URL) {
        do {
            try choice.save(in: directory)
        } catch {
            DebugTrace.log("record: could not write the on-device choice beside the audio — \(error)")
        }
    }

    /// The final pass starts now, on the parts that are finished. Only for a
    /// recording that began with the cloud: one made "on this device" keeps its
    /// audio here, whatever the setting is by then.
    private func listenEarly(to directoryName: String, channels: Set<CaptureChannel>) {
        FinalPassRunner.listenEarly(to: directoryName, channels: channels) { [weak self] in
            self?.plannedParticipants.vocabulary(excluding: Self.ownerName) ?? []
        }
    }

    /// Health watch, channel routing, and live transcription for a capture —
    /// shared by a fresh start and a resume after a kill.
    private func attachLivePipeline(_ session: ContinuousCapture, channels: Set<CaptureChannel>,
                                    locale: Locale, localChoice: CohereSelection?) {
        healthTask?.cancel()
        routerTask?.cancel()
        for task in transcriberTasks { task.cancel() }
        transcriberTasks = []
        preheat?.cancel()
        preheat = nil
        captionNotice = nil
        // Capture reports interruptions here so the surface can stop
        // claiming to record when the audio engine is down.
        healthTask = Task { @MainActor [weak self] in
            for await health in session.health {
                self?.applyHealth(health)
            }
        }

        // Split the mixed capture stream into one stream per channel.
        var streams: [CaptureChannel: AsyncStream<CapturedBuffer>] = [:]
        var continuations: [CaptureChannel: AsyncStream<CapturedBuffer>.Continuation] = [:]
        for channel in channels {
            let (stream, continuation) = AsyncStream<CapturedBuffer>.makeStream(
                bufferingPolicy: .bufferingNewest(128))
            streams[channel] = stream
            continuations[channel] = continuation
        }
        let routes = continuations
        routerTask = Task.detached(priority: .userInitiated) { [weak self, buffers = session.buffers] in
            var lastLevelAt: TimeInterval = -1
            for await buffer in buffers {
                routes[buffer.channel]?.yield(buffer)
                if buffer.channel == .microphone, buffer.elapsed - lastLevelAt >= 0.1 {
                    lastLevelAt = buffer.elapsed
                    let level = Self.level(of: buffer.buffer)
                    Task { @MainActor in if self?.phase == .recording { self?.micLevel = level } }
                }
            }
            for continuation in routes.values {
                continuation.finish()
            }
        }

        // The names go to the recognizer before the first buffer, so they
        // are spelled right in the transcript scrolling past the user —
        // this is the whole payoff of asking beforehand on an engine that
        // can't tell voices apart.
        let vocabulary = plannedParticipants.vocabulary(excluding: Self.ownerName)
        let forceLegacy = UserDefaults.standard.bool(forKey: "legacySpeech")
        let make: @Sendable (Locale) -> any LiveTranscriber = { _ in
            // `legacySpeech` (UserDefaults) forces the Sequoia path on a newer
            // Mac so the fallback can be QA'd without an old machine.
            if #available(macOS 26.0, iOS 26.0, *), !forceLegacy {
                return AppleLiveTranscriber(vocabulary: vocabulary)
            }
            // Sequoia and earlier: the older recognizer, rotated per minute.
            return LegacyLiveTranscriber(vocabulary: vocabulary)
        }
        // "auto" tries the user's languages side by side for the first
        // stretch and keeps the one it actually hears.
        TranscriptionPrefs.forgetDetected()
        let model = localChoice.flatMap { EngineFactory.localModelPlan($0).live }
        let transcriber: any LiveTranscriber
        if let model {
            // The capture is already writing to disk; loading never delays it.
            preheat = Task {
                try? await CohereDecoder.shared.prepare(model, from: model.folder) {
                    UIApplication.shared.applicationState == .active
                }
            }
            transcriber = EngineFactory.cohere(model, resumedOffset: session.resumedOffset) { [weak self] paused in
                Task { @MainActor in
                    guard let self, self.captureSession === session else { return }
                    self.captionNotice = paused
                        ? L("실시간 자막이 잠시 멈췄어요. 녹음은 계속돼요.", "Live captions paused. Still recording.") : nil
                    if paused { self.volatileSegments.removeAll() }
                }
            }
        } else {
            transcriber = AutoLanguageTranscriber(
                candidates: TranscriptionPrefs.liveCandidates, make: make,
                decided: { locale in
                    TranscriptionPrefs.rememberDetected(locale)
                    DebugTrace.log("record: spoken language → \(locale.identifier)")
                })
        }
        for (channel, stream) in streams {
            let task = Task { [weak self] in
                do {
                    for try await segment in transcriber.transcribe(stream, channel: channel, locale: locale) {
                        // Cancelled means this capture is over or replaced.
                        guard !Task.isCancelled else { return }
                        self?.ingest(segment)
                    }
                } catch {
                    guard !Task.isCancelled else { return }
                    // The saved audio still gets its full pass after the stop.
                    self?.volatileSegments[channel] = nil
                    self?.captionNotice = L("실시간 자막을 보여줄 수 없어요. 녹음은 계속돼요.",
                                            "Live captions aren't available. Still recording.")
                    DebugTrace.log("record: live captions ended on \(channel.rawValue) — \(error)")
                }
            }
            transcriberTasks.append(task)
        }
    }

    /// Picks up a recording that a kill (crash, jetsam, force-quit) cut off:
    /// same row, same directory, the clock still counting from the original
    /// start. The new audio lands in a `part-N` of that directory and the live
    /// transcript continues at the right offset. The user asked for this
    /// recording and never stopped it, so it is not ARCA's to end.
    ///
    /// Synchronous on purpose: the phase is `.recording` by the time this
    /// returns, so the orphan scan that runs right after it at launch sees the
    /// row as live instead of closing it out.
    func resume(_ record: RecordingSession, locale: Locale) {
        guard phase == .idle else { return }
        errorMessage = nil
        finalizedSegments = []
        volatileSegments = [:]
        roughNotes = record.note?.roughMarkdown ?? ""
        persistedSegmentCount = 0
        languageHints = TranscriptionPrefs.languageHints
        meetingApp = record.meetingApp
        plannedParticipants = record.participants

        let engine = makeDefaultCaptureEngine()
        var channels = engine.availableChannels
        if !record.audioAssets.contains(where: { $0.channel == .systemAudio }) { channels.remove(.systemAudio) }
        let session = ContinuousCapture(
            engine: engine,
            config: CaptureConfig(channels: channels,
                                  outputDirectory: SessionPaths.directory(for: record.directoryName)))
        captureSession = session
        segmentOffset = session.resumedOffset
        directoryName = record.directoryName
        liveRecord = record
        startedAt = record.createdAt
        recordingStartedAt = record.createdAt
        phase = .recording
        captureHealth = .interrupted(reason: L("이어서 녹음하는 중이에요", "Resuming the recording"))
        DebugTrace.log("record: resuming killed recording \(record.directoryName) — \(Int(session.resumedOffset))s already on disk")
        BrainClient.track("recording_resumed")
        let directory = SessionPaths.directory(for: record.directoryName)
        let localChoice = CohereSelection.saved(in: directory, recording: record.onDeviceTranscriptionRaw)
            ?? EngineFactory.chosenLocalModel
        if let localChoice, record.onDeviceTranscriptionRaw == nil {
            // Started by a version that didn't save the choice yet.
            pinLocal(localChoice, in: directory)
            record.onDeviceTranscriptionRaw = localChoice.rawValue
            try? record.modelContext?.save()
        }
        attachLivePipeline(session, channels: channels, locale: locale, localChoice: localChoice)
        if localChoice == nil { listenEarly(to: record.directoryName, channels: channels) }
        liveActivity.start(title: L("회의를 녹음하는 중이에요", "Recording meeting"), startedAt: record.createdAt)
        Task { await session.resume() }
    }


    private func ingest(_ segment: LiveSegment) {
        var segment = segment
        segment.start += segmentOffset
        segment.end += segmentOffset
        if segment.isVolatile {
            volatileSegments[segment.channel] = segment
        } else {
            volatileSegments[segment.channel] = nil
            // An empty final only takes its draft line back.
            guard !segment.text.isEmpty else { return }
            // Both channels heard the same voice (a room on speakerphone, the
            // speakers playing back into the mic): show the line once.
            let recent = finalizedSegments.suffix(40)
                .filter { $0.end > segment.start - 60 }
                .map { (text: $0.text, channel: $0.channel, start: $0.start, end: $0.end) }
            guard !ChannelDedup.isLiveCopy(text: segment.text, channel: segment.channel,
                                           start: segment.start, end: segment.end, recent: recent) else { return }
            finalizedSegments.append(segment)
            scheduleSegmentFlush()
            liveActivity.update(startedAt: startedAt ?? .now, segmentCount: finalizedSegments.count)
        }
    }

    private func applyHealth(_ health: CaptureHealth) {
        guard phase == .recording else { return }
        captureHealth = health
        switch health {
        case .capturing:
            DebugTrace.log("record: capture healthy")
            pausedNoticeScheduled = false
            SummaryNotifier.clearRecordingPaused()
            liveActivity.update(startedAt: startedAt ?? .now, segmentCount: finalizedSegments.count)
        case .interrupted(let reason), .stopped(let reason):
            // `.stopped` no longer reaches here (ContinuousCapture turns a
            // dead part into a restart), and either way the recording goes on:
            // only the user's stop ends it.
            DebugTrace.log("record: capture interrupted — \(reason)")
            // Anything transcribed so far is worth committing now: an
            // interruption is often the last event before a kill.
            flushLiveState()
            liveActivity.update(startedAt: startedAt ?? .now, segmentCount: finalizedSegments.count,
                                isPaused: true)
            // A route change heals in under a second; only a gap that lasts
            // gets a notification.
            guard !pausedNoticeScheduled else { return }
            pausedNoticeScheduled = true
            SummaryNotifier.recordingPaused(after: 8)
        }
    }

    // MARK: - Incremental persistence

    private func scheduleSegmentFlush() {
        if finalizedSegments.count - persistedSegmentCount >= Self.segmentFlushBatch {
            flushLiveState()
            return
        }
        guard segmentFlushTask == nil else { return }
        segmentFlushTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: Self.segmentFlushDelay)
            guard let self, !Task.isCancelled else { return }
            self.segmentFlushTask = nil
            self.flushLiveState()
        }
    }

    /// Commits newly finalized segments and the user's rough notes to the store.
    ///
    /// Segments are written in arrival order rather than sorted: every reader
    /// (`transcriptMarkdown`, `SessionResummarizer.transcript`) already sorts by
    /// `start`, and sorting here would need the whole session in hand, which is
    /// exactly what incremental writing is avoiding.
    private func flushLiveState() {
        segmentFlushTask?.cancel()
        segmentFlushTask = nil
        guard let record = liveRecord else { return }
        var changed = false
        if persistedSegmentCount < finalizedSegments.count {
            for segment in finalizedSegments[persistedSegmentCount...] {
                record.segments.append(StoredSegment(
                    text: segment.text, start: segment.start, end: segment.end,
                    channel: segment.channel, isFinal: false))
            }
            persistedSegmentCount = finalizedSegments.count
            changed = true
        }
        // Typed notes are lost to a kill the same way segments were.
        if record.note?.roughMarkdown != roughNotes {
            if let note = record.note {
                note.roughMarkdown = roughNotes
            } else {
                record.note = SessionNote(roughMarkdown: roughNotes)
            }
            changed = true
        }
        guard changed else { return }
        record.touch()
        do {
            try record.modelContext?.save()
        } catch {
            DebugTrace.log("record: incremental save failed — \(error)")
        }
    }

    /// Stops capture, persists the session, and kicks off the background
    /// final pass. Returns the stored session for navigation.
    ///
    /// This must ALWAYS reach `.idle` — a hang here leaves the recording UI
    /// (notch timer, island) running forever. Every await is bounded.
    @discardableResult
    func stop(modelContext: ModelContext, ownerName: String) async -> RecordingSession? {
        #if DEBUG
        if isInertPreview {
            phase = .idle
            startedAt = nil
            micLevel = 0
            finalizedSegments = []
            return nil
        }
        #endif
        guard phase != .stopping else { return nil }
        if isStarting {
            // The mic is still opening; `start()` closes it the moment it does.
            cancelPendingStart()
            return nil
        }
        guard phase == .recording, let session = captureSession, let directoryName else {
            // Inconsistent state (recording flag without a live session) must
            // reset rather than silently return and wedge the timer.
            forceReset()
            return nil
        }
        phase = .stopping
        lastStopAt = .now
        // The user ended it: a kill from here on must not bring it back.
        Self.inProgressDirectory = nil
        pausedNoticeScheduled = false
        SummaryNotifier.clearRecordingPaused()
        let startedAtSnapshot = recordingStartedAt ?? startedAt ?? .now
        // Freeze the UI timers the moment the user asks to stop.
        startedAt = nil

        // In parallel with the capture stop: the Lock Screen must not keep a
        // counting timer while the files are folded and saved.
        Task { await liveActivity.end() }
        let plannedRosterNames = plannedParticipants.map(\.name)
        var rosterSnapshots: [RosterSnapshot] = []
        if !plannedRosterNames.isEmpty {
            rosterSnapshots.append(RosterSnapshot(
                capturedAt: startedAtSnapshot,
                roster: MeetingRoster(participants: plannedRosterNames, activeSpeaker: nil)))
        }

        do {
            // Generous: a recording that restarted capture folds its parts back
            // into one file here, which for hours of audio takes a while.
            await FinalPassRunner.endListening(to: directoryName)
            let artifacts = try await withTimeout(seconds: 60) { try await session.stop() }
            // The watchdog may have force-reset while stop was in flight; that
            // path already queued the row. Carrying on would build a second row
            // on the same audio directory.
            guard phase == .stopping else { return nil }
            healthTask?.cancel()
            healthTask = nil
            routerTask?.cancel()
            micLevel = 0
            preheat?.cancel()
            preheat = nil
            // Let live transcribers finalize their tails — bounded, because a
            // wedged analyzer must not hold the whole app in "stopping".
            for task in transcriberTasks {
                let watchdog = Task { try? await Task.sleep(for: .seconds(8)); task.cancel() }
                await task.value
                watchdog.cancel()
            }
            transcriberTasks = []
            captureSession = nil

            // The row already exists — it was inserted at start(). Finalize it
            // rather than creating a second one. A nil `liveRecord` can only mean
            // that insert failed, so fall back to creating one now instead of
            // dropping the recording on the floor.
            let record: RecordingSession
            let dir = directoryName
            if let existing = liveRecord
                ?? (try? modelContext.fetch(FetchDescriptor<RecordingSession>(
                    predicate: #Predicate { $0.directoryName == dir })))?.first {
                // A failed save at start still left the row in the context;
                // making a second one is how two rows came to share a folder.
                record = existing
            } else {
                record = RecordingSession(
                    title: Self.defaultTitle(startedAt: startedAtSnapshot),
                    source: .voiceMemo,
                    directoryName: directoryName)
                record.locallyAuthoredForSharing = true
                record.onDeviceTranscriptionRaw = CohereSelection.saved(
                    in: SessionPaths.directory(for: directoryName))?.rawValue
                modelContext.insert(record)
                liveRecord = record
            }
            record.source = artifacts.files.keys.contains(.systemAudio) ? .macMeeting : .voiceMemo
            if record.source == .macMeeting {
                record.meetingApp = meetingApp
            }
            record.duration = artifacts.duration
            // Kept whatever the source: a voice memo can have people in it too.
            record.participants = plannedParticipants
            record.state = .processing
            record.processingError = nil
            // Replace the provisional assets with the files that really exist —
            // a dropped system-audio tap leaves a channel that never wrote.
            record.audioAssets.removeAll()
            for (channel, url) in artifacts.files {
                record.audioAssets.append(AudioAsset(
                    channel: channel,
                    relativePath: "\(directoryName)/\(url.lastPathComponent)",
                    duration: artifacts.duration))
            }
            // Commits the transcript tail and the final rough notes; everything
            // before it is already stored.
            flushLiveState()
            record.touch()
            try modelContext.save()

            liveRecord = nil
            persistedSegmentCount = 0
            phase = .idle
            startedAt = nil
            recordingStartedAt = nil
            // The user stopped: no capture may outlive that, owned or not.
            sweepOrphanCaptures()
            RelaySync.shared.uploadCaptureTrace(directoryName: directoryName, since: startedAtSnapshot)
            FinalPassRunner.run(record: record, files: artifacts.files, userNotes: roughNotes,
                                // Read now, not at start: the live pass has
                                // just heard which language this recording is in.
                                ownerName: ownerName, languageHints: TranscriptionPrefs.languageHints,
                                rosterSnapshots: rosterSnapshots,
                                recordingStartedAt: startedAtSnapshot,
                                announceFailure: true)
            return record
        } catch {
            errorMessage = error.localizedDescription
            forceReset()
            return nil
        }
    }

    /// Last-resort teardown: cancel everything and return to idle. Audio that
    /// was written so far stays on disk, and the row inserted at `start()` is
    /// queued for the retry sweep — leaving it in `.recording` would strand it,
    /// because nothing is recording any more.
    ///
    /// The row stays `.processing` (which every retry skips) until the capture
    /// has really stopped and closed its file, and only then becomes `.ready` +
    /// pending. Queuing it earlier let a sweep compact a CAF that was still
    /// being written and delete it.
    func forceReset() {
        pausedNoticeScheduled = false
        SummaryNotifier.clearRecordingPaused()
        healthTask?.cancel()
        healthTask = nil
        routerTask?.cancel()
        micLevel = 0
        for task in transcriberTasks { task.cancel() }
        transcriberTasks = []
        preheat?.cancel()
        preheat = nil
        flushLiveState()
        let record = liveRecord
        if let record {
            if record.duration == 0, let startedAt = recordingStartedAt {
                record.duration = Date.now.timeIntervalSince(startedAt)
            }
            record.state = .processing
            record.touch()
            try? record.modelContext?.save()
        }
        let queue: @MainActor () -> Void = {
            guard let record else { return }
            record.state = .ready
            record.qualityPassPending = true
            record.touch()
            try? record.modelContext?.save()
        }
        if let session = captureSession {
            captureSession = nil
            // Dropping the reference is not enough: the engine keeps running, the
            // output file stays open, and on iOS the audio-session claim is never
            // released — which would then block voice chat and playback forever.
            Task.detached {
                _ = try? await session.stop()
                await MainActor.run { queue() }
            }
        } else {
            queue()
        }
        liveRecord = nil
        persistedSegmentCount = 0
        directoryName = nil
        meetingApp = nil
        startedAt = nil
        plannedParticipants = []
        recordingStartedAt = nil
        Self.inProgressDirectory = nil
        phase = .idle
        sweepOrphanCaptures()
        Task { await liveActivity.end() }
    }

    /// Closes any capture this coordinator doesn't own. Only while idle and
    /// not starting, with the snapshot taken right here on the main actor —
    /// so a recording the user starts a moment later is never in it.
    func sweepOrphanCaptures() {
        guard phase == .idle, !isStarting else { return }
        let orphans = ContinuousCapture.openCaptures()
        guard !orphans.isEmpty else { return }
        DebugTrace.log("record: closing \(orphans.count) capture(s) nothing owns")
        Task.detached { await ContinuousCapture.stopAll(orphans) }
    }

    /// Runs an async throwing operation with a hard deadline.
    private func withTimeout<T: Sendable>(
        seconds: Double,
        _ operation: @escaping @Sendable () async throws -> T
    ) async throws -> T {
        try await withThrowingTaskGroup(of: T.self) { group in
            group.addTask { try await operation() }
            group.addTask {
                try await Task.sleep(for: .seconds(seconds))
                throw CancellationError()
            }
            guard let first = try await group.next() else { throw CancellationError() }
            group.cancelAll()
            return first
        }
    }

    private static func defaultTitle(startedAt: Date) -> String {
        SessionTitle.defaultTitle(startedAt: startedAt)
    }
}
