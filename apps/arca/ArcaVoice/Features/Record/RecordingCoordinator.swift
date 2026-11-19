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
    func prepareInertRecordingPreview() {
        guard phase == .idle, !isStarting else { return }
        isInertPreview = true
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
        startedAt = nil
        micLevel = 0
        finalizedSegments = []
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

    private var captureSession: ContinuousCapture?
    /// Whether a "recording paused" notice is scheduled for the current gap.
    private var pausedNoticeScheduled = false
    private var routerTask: Task<Void, Never>?
    private var healthTask: Task<Void, Never>?
    private var transcriberTasks: [Task<Void, Never>] = []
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
    /// Pushes the transcript so far to the relay's `live/` every minute.
    private var liveRelayTask: Task<Void, Never>?
    private var liveRelaySha: String?
    private static let liveRelayInterval = Duration.seconds(60)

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
    #if os(iOS)
    private let liveActivity = RecordingActivityController.shared
    #endif
    #if os(macOS)
    private let rosterWatcher = MeetingRosterWatcher()
    #endif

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

        let dirName = UUID().uuidString
        let directory = SessionPaths.directory(for: dirName)

        do {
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
                #if os(iOS)
                await liveActivity.end()
                #endif
                return
            }
            if let stale = captureSession {
                // Never drop a live capture on the floor: an unreferenced one
                // keeps the mic open with nothing left that can stop it.
                DebugTrace.log("record: a capture was still open at start — closing it")
                Task.detached { _ = try? await stale.stop() }
            }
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
            record.state = .recording
            record.meetingApp = meetingApp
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

            attachLivePipeline(session, channels: channels, locale: locale)
            startLiveRelay()

            #if os(iOS)
            liveActivity.start(title: L("회의를 녹음하는 중이에요", "Recording meeting"), startedAt: startedAt ?? .now)
            #endif
            #if os(macOS)
            // A call is on screen — start reading participant names off it so
            // the transcript can carry real names instead of "Speaker 1".
            if channels.contains(.systemAudio) {
                rosterWatcher.start()
                // Only an unambiguous invitation may supply suggested participants.
                if plannedParticipants.isEmpty {
                    Task { [weak self] in
                        let prep = ParticipantPrep()
                        await prep.pullFromCalendar(ownerName: Self.ownerName, meetingApp: meetingApp,
                                                    at: record.createdAt)
                        self?.applyCalendarParticipants(prep.participants, for: dirName)
                    }
                }
            }
            #endif
            DebugTrace.log("record started, channels: \(channels.map(\.rawValue).sorted())")
            #if os(macOS)
            if includeSystemAudio && MeetingCaptureEngine.lastStartDroppedSystemAudio {
                AppServices.shared.notch.showNotice(
                    L("상대방 소리는 못 듣고 내 목소리만 녹음하고 있어요. 설정 › 개인정보 보호 › 화면 및 시스템 오디오 녹음을 확인해주세요",
                      "Recording your mic only. To include the other side, check Settings › Privacy & Security › Screen & System Audio Recording"),
                    seconds: 10)
            }
            #endif
        } catch {
            // CaptureError speaks Korean; anything else is a raw framework
            // string ("Session activation failed") that must not reach the alert.
            errorMessage = (error as? CaptureError)?.errorDescription
                ?? L("녹음을 시작하지 못했어요. 잠시 후 다시 눌러주세요.", "Couldn't start recording. Try again in a moment.")
            phase = .idle
            DebugTrace.log("record start failed: \(error)")
            #if os(macOS)
            AppServices.shared.notch.showNotice(
                L("녹음을 시작하지 못했어요. \(error.localizedDescription)",
                  "Couldn't start recording. \(error.localizedDescription)"),
                seconds: 10)
            #endif
        }
    }

    /// Health watch, channel routing, and live transcription for a capture —
    /// shared by a fresh start and a resume after a kill.
    private func attachLivePipeline(_ session: ContinuousCapture, channels: Set<CaptureChannel>,
                                    locale: Locale) {
        healthTask?.cancel()
        routerTask?.cancel()
        for task in transcriberTasks { task.cancel() }
        transcriberTasks = []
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
        let transcriber = AutoLanguageTranscriber(
            candidates: TranscriptionPrefs.liveCandidates, make: make,
            decided: { locale in
                TranscriptionPrefs.rememberDetected(locale)
                DebugTrace.log("record: spoken language → \(locale.identifier)")
            })
        for (channel, stream) in streams {
            let task = Task { [weak self] in
                do {
                    for try await segment in transcriber.transcribe(stream, channel: channel, locale: locale) {
                        self?.ingest(segment)
                    }
                } catch {
                    self?.errorMessage = error.localizedDescription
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
        attachLivePipeline(session, channels: channels, locale: locale)
        startLiveRelay()
        #if os(iOS)
        liveActivity.start(title: L("회의를 녹음하는 중이에요", "Recording meeting"), startedAt: record.createdAt)
        #endif
        Task { await session.resume() }
    }

    #if os(macOS)
    private func applyCalendarParticipants(_ participants: [MeetingParticipant], for recordingDirectory: String) {
        guard phase == .recording, directoryName == recordingDirectory,
              plannedParticipants.isEmpty, !participants.isEmpty else { return }
        plannedParticipants = participants
        DebugTrace.log("participants from calendar: \(participants.count)")
    }

    #if DEBUG
    /// Exercises delayed lookup results without capture, accounts, or persistence.
    static func assertCalendarLookupLifetime() {
        let coordinator = RecordingCoordinator()
        let calendar = [MeetingParticipant(name: "Rowan Kim", email: "rowan@example.com", origin: .calendar)]
        let typed = [MeetingParticipant(name: "Juniper Lee", origin: .typed)]
        coordinator.directoryName = "recording-A"
        coordinator.phase = .recording
        coordinator.applyCalendarParticipants(calendar, for: "recording-A")
        precondition(coordinator.plannedParticipants == calendar)
        coordinator.plannedParticipants = []
        coordinator.phase = .stopping
        coordinator.applyCalendarParticipants(calendar, for: "recording-A")
        precondition(coordinator.plannedParticipants.isEmpty)
        coordinator.phase = .idle
        coordinator.applyCalendarParticipants(calendar, for: "recording-A")
        precondition(coordinator.plannedParticipants.isEmpty)
        coordinator.directoryName = "recording-B"
        coordinator.phase = .recording
        coordinator.applyCalendarParticipants(calendar, for: "recording-A")
        precondition(coordinator.plannedParticipants.isEmpty)
        coordinator.plannedParticipants = typed
        coordinator.applyCalendarParticipants(calendar, for: "recording-B")
        precondition(coordinator.plannedParticipants == typed)
    }
    #endif
    #endif

    private func ingest(_ segment: LiveSegment) {
        var segment = segment
        segment.start += segmentOffset
        segment.end += segmentOffset
        if segment.isVolatile {
            volatileSegments[segment.channel] = segment
        } else {
            volatileSegments[segment.channel] = nil
            finalizedSegments.append(segment)
            scheduleSegmentFlush()
            #if os(iOS)
            liveActivity.update(startedAt: startedAt ?? .now, segmentCount: finalizedSegments.count)
            #endif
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
            #if os(iOS)
            liveActivity.update(startedAt: startedAt ?? .now, segmentCount: finalizedSegments.count)
            #endif
        case .interrupted(let reason), .stopped(let reason):
            // `.stopped` no longer reaches here (ContinuousCapture turns a
            // dead part into a restart), and either way the recording goes on:
            // only the user's stop ends it.
            DebugTrace.log("record: capture interrupted — \(reason)")
            // Anything transcribed so far is worth committing now: an
            // interruption is often the last event before a kill.
            flushLiveState()
            #if os(iOS)
            liveActivity.update(startedAt: startedAt ?? .now, segmentCount: finalizedSegments.count,
                                isPaused: true)
            #endif
            #if os(macOS)
            AppServices.shared.notch.showNotice("녹음이 잠시 멈췄어요. \(reason)", seconds: 8)
            #endif
            // A route change heals in under a second; only a gap that lasts
            // gets a notification.
            guard !pausedNoticeScheduled else { return }
            pausedNoticeScheduled = true
            SummaryNotifier.recordingPaused(after: 8)
        }
    }

    // MARK: - Live relay

    private func startLiveRelay() {
        liveRelayTask?.cancel()
        liveRelaySha = nil
        liveRelayTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: Self.liveRelayInterval)
                guard let self, !Task.isCancelled, self.phase == .recording,
                      let record = self.liveRecord else { return }
                self.flushLiveState()
                self.liveRelaySha = await RelaySync.shared.pushLive(record, sha: self.liveRelaySha)
            }
        }
    }

    /// One last live push with everything the on-device pass heard, so the
    /// transcript is on the relay the moment the user stops — the final pass
    /// and the `sessions/` sync can take minutes after that.
    private func stopLiveRelay(finalPushOf record: RecordingSession?) {
        liveRelayTask?.cancel()
        liveRelayTask = nil
        let sha = liveRelaySha
        liveRelaySha = nil
        guard let record, !record.segments.isEmpty else { return }
        Task { @MainActor in _ = await RelaySync.shared.pushLive(record, sha: sha) }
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

        #if os(iOS)
        // In parallel with the capture stop: the Lock Screen must not keep a
        // counting timer while the files are folded and saved.
        Task { await liveActivity.end() }
        #endif
        #if os(macOS)
        // A calendar invite is not an observed or asserted attendee.
        let plannedRosterNames = plannedParticipants.speakerCandidates(excluding: ownerName)
        #else
        let plannedRosterNames = plannedParticipants.map(\.name)
        #endif
        var rosterSnapshots: [RosterSnapshot] = []
        if !plannedRosterNames.isEmpty {
            rosterSnapshots.append(RosterSnapshot(
                capturedAt: startedAtSnapshot,
                roster: MeetingRoster(participants: plannedRosterNames, activeSpeaker: nil)))
        }
        #if os(macOS)
        rosterSnapshots.append(contentsOf: rosterWatcher.stop())
        #endif

        do {
            // Generous: a recording that restarted capture folds its parts back
            // into one file here, which for hours of audio takes a while.
            let artifacts = try await withTimeout(seconds: 60) { try await session.stop() }
            // The watchdog may have force-reset while stop was in flight; that
            // path already queued the row. Carrying on would build a second row
            // on the same audio directory.
            guard phase == .stopping else { return nil }
            healthTask?.cancel()
            healthTask = nil
            routerTask?.cancel()
            micLevel = 0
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
            #if os(macOS)
            plannedParticipants = []
            #endif
            phase = .idle
            startedAt = nil
            recordingStartedAt = nil
            // The user stopped: no capture may outlive that, owned or not.
            sweepOrphanCaptures()
            RelaySync.shared.uploadCaptureTrace(directoryName: directoryName, since: startedAtSnapshot)
            stopLiveRelay(finalPushOf: record)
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
        #if os(macOS)
        _ = rosterWatcher.stop()
        #endif
        healthTask?.cancel()
        healthTask = nil
        routerTask?.cancel()
        micLevel = 0
        for task in transcriberTasks { task.cancel() }
        transcriberTasks = []
        flushLiveState()
        let record = liveRecord
        stopLiveRelay(finalPushOf: record)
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
        #if os(iOS)
        Task { await liveActivity.end() }
        #endif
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
