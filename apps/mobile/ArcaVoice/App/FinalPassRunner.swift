import AVFoundation
import Foundation
import Observation
import SwiftData
import ArcaVoiceKit
import Synchronization
import UIKit

/// Runs the background quality pass for a stored session (used by both live
/// recordings and Watch transfers), then optionally auto-sends the summary email.
/// Where each recording's final pass is right now, for the detail screen.
///
/// The pass is held in memory; the session row only says `.ready` +
/// `qualityPassPending`. Without this the screen showed "받아쓰기가 아직
/// 없어요 … 인터넷이 연결되면 다시 시도해요" over a pass that was uploading at
/// that moment, and the retry button silently did nothing.
@MainActor @Observable
final class FinalPassStatus {
    static let shared = FinalPassStatus()

    enum Phase: Equatable {
        /// Waiting for another recording's pass to finish.
        case queued
        /// Converting the audio before upload.
        case preparing
        /// `done` of `total` five-minute chunks back (0/0 until the count is known).
        case transcribing(done: Int, total: Int)
        /// The transcript is saved; speaker names and notes are being written.
        case summarizing
    }

    private(set) var phases: [String: Phase] = [:]

    func phase(_ directoryName: String) -> Phase? { phases[directoryName] }

    func set(_ directoryName: String, _ phase: Phase?) {
        // Progress only moves forward while the same pass runs.
        if case .summarizing? = phases[directoryName], case .transcribing? = phase { return }
        if case .transcribing(let done, let total)? = phase,
           case .transcribing(let oldDone, let oldTotal)? = phases[directoryName],
           total == oldTotal, done < oldDone { return }
        phases[directoryName] = phase
    }

    /// What the library row says about a recording without notes. Nothing for
    /// one that has them, or that owes nothing.
    static func libraryLabel(for record: RecordingSession) -> String? {
        switch shared.phase(record.directoryName) {
        case .queued: return L("받아쓰기 대기 중", "Waiting its turn")
        case .preparing: return L("받아쓸 준비 중", "Getting ready")
        case .transcribing(let done, let total) where total > 0:
            return L("받아 적는 중 \(done)/\(total)", "Transcribing \(done)/\(total)")
        case .transcribing: return L("받아 적는 중", "Transcribing")
        case .summarizing: return L("회의록 쓰는 중", "Writing notes")
        case nil:
            if record.state == .processing { return L("정리하는 중이에요", "Writing it up") }
            guard record.state == .ready, record.qualityPassPending,
                  (record.note?.summaryMarkdown ?? "").isEmpty else { return nil }
            return record.processingError == nil ? L("받아쓰기 대기 중", "Waiting its turn")
                : L("다시 시도할 예정", "Will try again")
        }
    }

    /// The line under the spinner.
    static func line(for phase: Phase) -> String {
        switch phase {
        case .queued:
            return L("다른 녹음을 먼저 받아 적고 있어요. 곧 시작해요.",
                     "Transcribing another recording first. This one is next.")
        case .preparing:
            return L("받아쓸 준비를 하고 있어요.", "Getting the audio ready.")
        case .transcribing(let done, let total) where total > 0:
            return L("받아 적는 중이에요 (\(done)/\(total)). 앱을 열어두면 더 빨라요.",
                     "Transcribing (\(done)/\(total)). Keeping Arca open makes it faster.")
        case .transcribing:
            return L("받아 적는 중이에요. 앱을 열어두면 더 빨라요.",
                     "Transcribing. Keeping Arca open makes it faster.")
        case .summarizing:
            return L("회의록을 정리하는 중이에요.", "Writing up the notes.")
        }
    }
}

@MainActor
enum FinalPassRunner {
    /// Sessions whose pass is running right now, keyed by directory name, with
    /// the token of the pass that owns the claim.
    ///
    /// The retry sweep runs at launch, on every `didBecomeActive`, and on
    /// network changes — without this, coming back to the app during a long
    /// pass would start a second one over the same audio, bill for it twice,
    /// and race to rewrite the transcript. The token is what lets a stalled
    /// pass be replaced: the old one's cleanup must not release the new one's
    /// claim.
    private static var inFlight: [String: UUID] = [:]
    private static var passTasks: [String: Task<Void, Never>] = [:]
    private static let queue = FinalPassQueue()
    private static let unfinished = UnfinishedPasses()
    /// When each running pass last moved (started, or finished a chunk).
    private static var lastProgress: [String: Date] = [:]
    /// Seconds each running pass has gone without a sign of life, counted only
    /// while the app runs.
    private static var quiet: [String: Int] = [:]
    /// Passes written off since launch. Once is normal, because iOS holds
    /// uploads back while the app is away. Twice, the cloud is out of reach.
    private static var writtenOff: [String: Int] = [:]
    /// Chunk progress per audio file, summed per session for the status line.
    private static var fileProgress: [String: [URL: (done: Int, total: Int)]] = [:]

    /// No chunk finished for this long while uploading means the pass is
    /// stuck, not slow. A five-minute chunk takes 10–30 s; the slowest seen
    /// was 132 s on cellular with nine uploads at once. The usual cause is the
    /// app having been in the background: iOS treats uploads started there as
    /// discretionary and holds them until Wi-Fi (one tester's chunks reached
    /// the server 30 and 80 minutes after the app last ran).
    static let stallAfter: TimeInterval = 300
    /// The same for every other stage. Far longer than any of them takes; it
    /// is here for the ones nobody expects to hang. The notes get more, since
    /// one long summary may be asked for three times over.
    static let audioQuietLimit = 600
    static let notesQuietLimit = 1_800

    /// Recordings that are being written down while they run.
    private static var early: [String: [EarlyTranscriber]] = [:]

    /// Starts on a recording before it is over. Every five minutes are sent as
    /// soon as they are there, and the final pass goes on where this ends.
    /// - Parameter names: who is expected in the recording, asked when the
    ///   first part is ready.
    static func listenEarly(to dir: String, channels: Set<CaptureChannel>, names: @escaping @MainActor () -> [String]) {
        guard early[dir] == nil else { return }
        installProgressSink()
        let accountId = ArcaVoiceApp.activeAccountId
        let directory = SessionPaths.directory(for: dir)
        early[dir] = channels.map { channel in
            let transcriber = EarlyTranscriber(
                directory: directory, channel: channel,
                sources: { RecordingParts.files(in: directory, channel: channel) },
                log: { DebugTrace.log($0) },
                heard: { part in
                    guard channel == .microphone, let diarizer = EngineFactory.voiceDiarizer else { return }
                    await ProcessingPipeline.hearVoices(of: part, in: RecordingParts.files(in: directory, channel: channel),
                                                        directory: directory, with: diarizer)
                },
                engine: {
                    await MainActor.run {
                        guard AccountStore.currentAccountId() == accountId,
                              let engine = EngineFactory.earlyTranscriber(accountId: accountId) else { return nil }
                        return (engine, hints(in: directory, languages: TranscriptionPrefs.languageHints, names: names))
                    }
                })
            Task { await transcriber.start() }
            return transcriber
        }
    }

    /// The recording is about to stop: no new part is begun.
    static func endListening(to dir: String) async {
        for transcriber in early[dir] ?? [] { await transcriber.end() }
    }

    /// The names and terms sent with every part of a recording. They are part
    /// of what a finished part is kept under, so the first answer stands.
    private static func hints(in directory: URL, languages: [String], names: () -> [String]) -> TranscriptHints {
        var owed = OwedPass.load(from: directory)
        if var hints = owed.hints {
            // The user may have picked another language since the first part.
            hints.languageCodes = languages
            return hints
        }
        let hints = TranscriptHints(vocabulary: names(), languageCodes: languages,
                                    keyterms: BrainClient.cachedContext?.glossary ?? [])
        owed.hints = hints
        owed.save(to: directory)
        return hints
    }

    static func run(
        record: RecordingSession,
        files: [CaptureChannel: URL],
        userNotes: String?,
        ownerName: String,
        languageHints: [String],
        rosterSnapshots: [RosterSnapshot] = [],
        recordingStartedAt: Date? = nil,
        engine: TranscriptionEngine? = nil,
        announceFailure: Bool = false,
        urgent: Bool = false
    ) {
        let accountId = ArcaVoiceApp.activeAccountId
        // A selection change does not reopen the recording store until relaunch.
        guard AccountStore.currentAccountId() == accountId else { return }
        let dir = record.directoryName
        guard inFlight[dir] == nil else {
            DebugTrace.log("final pass: already running for \(dir), skipping")
            return
        }
        // Claimed up front, not on failure: if the app is quit or crashes while
        // the pass is running, this is the only thing left saying the
        // recording is still owed a transcript.
        record.qualityPassPending = true
        try? record.modelContext?.save()
        let token = UUID()
        inFlight[dir] = token
        lastProgress[dir] = .now
        installProgressSink()
        FinalPassStatus.shared.set(dir, .queued)
        // The recording just stopped, or the user tapped retry: ahead of the
        // background sweep's backlog.
        let priority: FinalPassQueue.Priority = urgent || announceFailure ? .now
            : unfinished.isSuspect(dir) ? .suspect(record.createdAt) : .backlog(record.createdAt)
        let notesOnly = engine == nil && owesOnlyNotes(record)
        let userWaits = urgent || announceFailure
        // One that ran on while the app was updated counts as old. The user has
        // just stopped it, so a retry must not wait for the yes to the old ones.
        if userWaits, isHeld(record) { BacklogHold().allow(dir) }
        // Now, not when its turn comes: iOS says yes only while the app is in front.
        if userWaits, !notesOnly, runsHere(record, engine: engine) { BackgroundPass.shared.begin(token) }
        passTasks[dir] = Task { @MainActor in
            // Every exit below releases the retry slot: success, empty result,
            // failure and cancellation alike. Leaking one would freeze that
            // recording out of all future retries.
            defer {
                if inFlight[dir] == token {
                    if !record.qualityPassPending {
                        // Nothing is owed: what was kept for the next attempt can go.
                        // The user may still ask the cloud for one recorded "on
                        // this device", which must not cost them their edits.
                        if !staysOnDevice(record) { OwedPass.settle(in: SessionPaths.directory(for: dir)) }
                        CloudStandIn.clear(in: SessionPaths.directory(for: dir))
                        HeardParts.remove(from: SessionPaths.directory(for: dir))
                        MeetingSpeakerPass.forgetVoices(in: SessionPaths.directory(for: dir))
                        UploadResultCache.shared.removeAll(recording: dir)
                    }
                    forget(dir)
                }
                // The session only crosses the relay once it is `.ready`; don't
                // wait for the next foreground for that to happen.
                RelaySync.shared.scheduleSync(after: 3)
            }
            // One pass at a time. The sweep used to start every owed recording
            // at once — eleven five-minute uploads in parallel from one phone
            // on cellular — so each took 30–130 s, past the request timeout,
            // and the retries piled on more.
            guard await queue.acquire(dir, token: token, lane: notesOnly ? .notes : .audio,
                                      priority: priority) else { return }
            defer { queue.finish(token) }
            guard !Task.isCancelled, inFlight[dir] == token,
                  AccountStore.currentAccountId() == accountId else { return }
            // Asked again: the month's minutes can run out while it stands in line.
            guard urgent || isWorthRetrying(record, engine: engine) else { return }
            // Uploads that start in the background wait for iOS, which ends the
            // app before they are done. That says nothing about the recording.
            if notesOnly || UIApplication.shared.applicationState != .background { unfinished.began(dir) }
            let watchdog = watch(record, token: token)
            defer {
                watchdog.cancel()
                // A pass that was written off lost its place already, and
                // coming back after all doesn't make it finished.
                if queue.isRunning(token) { unfinished.clear(dir) }
            }
            lastProgress[dir] = .now
            FinalPassStatus.shared.set(dir, .preparing)
            // The uploads themselves run on a background URLSession, which
            // `nsurlsessiond` finishes out of process — that is what actually
            // survives suspension. This assertion covers the in-process work
            // around them (compaction, chunk export, summarization) for the few
            // seconds iOS still grants after the app leaves the foreground.
            let grace = BackgroundGrace()
            defer { grace.end() }
            StoredSpeakers.keepNames(on: record, ownerName: ownerName, keptIn: SessionPaths.directory(for: dir))
            if notesOnly {
                FinalPassStatus.shared.set(dir, .summarizing)
                await summarizeStoredTranscript(record: record, ownerName: ownerName)
                return
            }
            let listeners = early.removeValue(forKey: dir) ?? []
            let lastPart = Task { for listener in listeners { await listener.finish() } }
            let files = await compactRecordingFiles(record: record, files: files)
            await lastPart.value
            let offline = await PassRetryScheduler.isOffline()
            guard !Task.isCancelled, inFlight[dir] == token,
                  AccountStore.currentAccountId() == accountId else { return }
            if userWaits, runsHere(record, engine: engine, offline: offline) { BackgroundPass.shared.begin(token) }
            // Audio that can't even be opened (a recording killed mid-write
            // months ago, before crash-safe capture) never transcribes, and
            // retrying it on every launch is what filled the lock screen with
            // "처리에 실패했어요". Say so once, keep whatever transcript exists.
            guard files.values.contains(where: { (try? AVAudioFile(forReading: $0)) != nil }) else {
                markUnreadable(record)
                return
            }
            quiet[dir] = 0
            FinalPassStatus.shared.set(dir, .transcribing(done: 0, total: 0))
            await process(record: record, files: files, userNotes: userNotes,
                          ownerName: ownerName, languageHints: languageHints,
                          rosterSnapshots: rosterSnapshots,
                          recordingStartedAt: recordingStartedAt, engine: engine, offline: offline,
                          announceFailure: announceFailure, token: token, accountId: accountId)
        }
    }

    /// Before a recording is deleted. Its pass would go on writing to a row that
    /// is gone, and the answers kept for it hold what was said.
    static func cancel(deleting directoryName: String) {
        if let token = inFlight[directoryName] { queue.finish(token) }
        passTasks[directoryName]?.cancel()
        for transcriber in early.removeValue(forKey: directoryName) ?? [] { Task { await transcriber.cancel() } }
        forget(directoryName)
        unfinished.clear(directoryName)
        attempts[directoryName] = nil
        writtenOff[directoryName] = nil
        BackgroundUploader.shared.cancelUploads(recording: directoryName)
        UploadResultCache.shared.forget(recording: directoryName)
    }

    private static func forget(_ dir: String) {
        if let token = inFlight[dir] { BackgroundPass.shared.end(token) }
        inFlight[dir] = nil
        passTasks[dir] = nil
        lastProgress[dir] = nil
        quiet[dir] = nil
        fileProgress[dir] = nil
        FinalPassStatus.shared.set(dir, nil)
    }

    // MARK: - Progress and stalls

    /// Ends a pass that has gone quiet, whatever stage it is in. Only uploads
    /// used to be watched, as "the only stage that can hang"; then on-device
    /// recognition hung on an empty file and held up every other recording.
    private static func watch(_ record: RecordingSession, token: UUID) -> Task<Void, Never> {
        let dir = record.directoryName
        return Task { @MainActor in
            while inFlight[dir] == token {
                do { try await Task.sleep(for: .seconds(5)) } catch { return }
                guard inFlight[dir] == token else { return }
                // iOS holds uploads back while the app is away. Giving up would
                // take them back as well; `isStalled` judges them on return.
                if slotHolder(dir), UIApplication.shared.applicationState != .active { continue }
                quiet[dir, default: 0] += 5
                switch FinalPassStatus.shared.phase(dir) {
                case .preparing, .summarizing: BackgroundPass.shared.alive(token)
                default: break
                }
                let limit = FinalPassStatus.shared.phase(dir) == .summarizing ? notesQuietLimit : audioQuietLimit
                if quiet[dir, default: 0] >= limit {
                    abandon(record, "showed no sign of life for \(limit)s")
                }
            }
        }
    }

    private static var progressSinkInstalled = false

    /// Chunk progress from the transcriber, mapped back to the session that
    /// owns the file.
    private static func installProgressSink() {
        guard !progressSinkInstalled else { return }
        progressSinkInstalled = true
        TranscriptionProgress.sink = { file, done, total in
            Task { @MainActor in FinalPassRunner.recordProgress(file: file, done: done, total: total) }
        }
        TranscriptionProgress.listening = { file, part in
            Task { @MainActor in
                guard let dir = directoryName(of: file), let token = inFlight[dir] else { return }
                BackgroundPass.shared.heard(part, by: token)
            }
        }
        TranscriptionProgress.answers = { file, answer in
            Task { @MainActor in FinalPassRunner.recordAnswer(answer, file: file) }
        }
    }

    /// The session a file belongs to. Session directories hold the channel
    /// files; `part-N/` holds resumed parts. Either way the session is the
    /// first directory under the root.
    private static func directoryName(of file: URL) -> String? {
        let root = SessionPaths.sessionsRoot.standardizedFileURL.path
        let path = file.standardizedFileURL.path
        guard path.hasPrefix(root) else { return nil }
        return path.dropFirst(root.count).split(separator: "/").first.map(String.init)
    }

    private static func recordAnswer(_ answer: TranscriptionProgress.Answer, file: URL) {
        guard AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId else { return }
        switch answer {
        // The next attempt starts further along.
        case .words: if let dir = directoryName(of: file) { unfinished.clear(dir) }
        case .monthlyLimit(let asked): CloudMonthlyLimit().reached(asked: asked)
        }
    }

    private static func recordProgress(file: URL, done: Int, total: Int) {
        // A pass that was replaced still reports its end.
        guard let dir = directoryName(of: file), let token = inFlight[dir], queue.isRunning(token) else { return }
        lastProgress[dir] = .now
        quiet[dir] = 0
        // Nothing to count, just still working.
        guard total != 0 else { return }
        // Negative = this file's uploads ended in an error (a fallback may run).
        fileProgress[dir, default: [:]][file] = total < 0 ? nil : (done, total)
        let parts = fileProgress[dir]!.values
        FinalPassStatus.shared.set(dir, .transcribing(done: parts.reduce(0) { $0 + $1.done },
                                                      total: parts.reduce(0) { $0 + $1.total }))
    }

    /// The audio is dealt with and only the notes are left. The next recording's
    /// upload can overlap them, and they get their own time limit.
    private static func audioIsDone(_ dir: String, token: UUID) {
        guard inFlight[dir] == token else { return }
        quiet[dir] = 0
        FinalPassStatus.shared.set(dir, .summarizing)
        queue.transcribed(token)
    }

    /// Whether this recording's pass is running and has stopped moving: a
    /// pass suspended mid-upload whose transfers the system is holding.
    static func isStalled(_ directoryName: String) -> Bool {
        guard inFlight[directoryName] != nil, slotHolder(directoryName),
              let last = lastProgress[directoryName] else { return false }
        return Date.now.timeIntervalSince(last) > stallAfter
    }

    /// Uploading chunks, the one stage the system holds back while the app is
    /// away, so the one stage judged by the clock. `watch` covers the others.
    private static func slotHolder(_ directoryName: String) -> Bool {
        guard case .transcribing = FinalPassStatus.shared.phase(directoryName) else { return false }
        return (fileProgress[directoryName] ?? [:]).values.contains { $0.total > 0 && $0.done < $0.total }
    }

    /// Writes a pass off so the next one can start. It is cancelled but not
    /// waited for: never coming back is what got it here. The recording stays
    /// owed, and finished chunks are in `UploadResultCache`, so another attempt
    /// only sends the rest.
    private static func abandon(_ record: RecordingSession, _ why: String) {
        let dir = record.directoryName
        DebugTrace.log("final pass: \(dir) \(why) — giving up its place")
        writtenOff[dir, default: 0] += 1
        if let token = inFlight[dir] { queue.finish(token) }
        passTasks[dir]?.cancel()
        forget(dir)
        record.state = .ready
        if !owesOnlyNotes(record) {
            record.processingError = L("받아쓰기가 중간에 멈췄어요. 자동으로 다시 시도해요.",
                                       "Transcription got stuck. I'll retry automatically.")
        }
        try? record.modelContext?.save()
    }

    /// The engine for a recording's pass. The choice it was recorded with wins
    /// over today's setting, so audio recorded "on this device" is uploaded
    /// only when the user asks for exactly that.
    private static func plan(for record: RecordingSession, asked: TranscriptionEngine? = nil)
        -> (engine: TranscriptionEngine, local: CohereSelection?) {
        let local = CohereSelection.saved(in: SessionPaths.directory(for: record.directoryName),
                                          recording: record.onDeviceTranscriptionRaw)
        return (asked ?? (local == nil ? EngineFactory.transcriptionEngine : .localFree), local)
    }

    /// An installed model that can read this recording while the cloud can't.
    /// Only over captions: a finished transcript isn't traded for the device's.
    private static func standIn(for record: RecordingSession, asked: TranscriptionEngine? = nil,
                                offline: Bool = false) -> CloudStandIn? {
        let plan = Self.plan(for: record, asked: asked)
        guard plan.engine == .cloudDiarized, plan.local == nil, EngineFactory.hasFinalPassKey else { return nil }
        let cloud: CloudStandIn.Cloud
        if asked == nil, EngineFactory.minutesAreUsedUp {
            cloud = .usedUp
        } else if offline {
            cloud = .outOfReach(.notConnectedToInternet)
        } else if writtenOff[record.directoryName, default: 0] >= 2 {
            cloud = .outOfReach(.timedOut)
        } else {
            cloud = .ask
        }
        // The lines come last: most people have no model, and `retry` asks every minute.
        guard let standIn = EngineFactory.cloudStandIn(in: SessionPaths.directory(for: record.directoryName), cloud: cloud),
              !record.segments.contains(where: \.isFinal) else { return nil }
        return standIn
    }

    /// Whether this device does the listening, as far as anyone can tell now.
    private static func runsHere(_ record: RecordingSession, engine: TranscriptionEngine?, offline: Bool = false) -> Bool {
        if plan(for: record, asked: engine).engine == .localFree { return true }
        guard let standIn = standIn(for: record, asked: engine, offline: offline) else { return false }
        if case .ask = standIn.cloud { return false }
        return true
    }

    /// The words on file are this device's, from a pass the cloud still owes.
    private static func holdsStandIn(_ record: RecordingSession) -> Bool {
        CloudStandIn.hasRun(in: SessionPaths.directory(for: record.directoryName))
            && record.segments.contains(where: \.isFinal)
    }

    /// What the detail screen says over those words, once they have their
    /// notes. The reason matters: a dead key never fixes itself.
    private static func standInMessage(_ reason: String? = nil) -> String {
        if EngineFactory.minutesAreUsedUp {
            return L("이번 달 클라우드 받아쓰기 시간을 다 써서 이 기기에서 받아 적었어요. 다음 달 1일부터 클라우드로 다시 시도해요.",
                     "This month's cloud transcription time is used up, so this device transcribed the recording. I'll try the cloud again from the 1st.")
        }
        let lead = L("클라우드로 아직 받아 적지 못해서 이 기기에서 먼저 받아 적었어요. 자동으로 다시 시도해요.",
                     "The cloud hasn't transcribed this yet, so this device did for now. I'll retry automatically.")
        // None when the cloud answered but heard nothing.
        guard let reason, !reason.isEmpty else { return lead }
        return "\(lead)\n\(L("이유", "Reason")): \(reason)"
    }

    /// The pass itself, once the audio is in its final format.
    private static func process(
        record: RecordingSession,
        files: [CaptureChannel: URL],
        userNotes: String?,
        ownerName: String,
        languageHints: [String],
        rosterSnapshots: [RosterSnapshot],
        recordingStartedAt: Date?,
        engine: TranscriptionEngine?,
        offline: Bool,
        announceFailure: Bool,
        token: UUID,
        accountId: String
    ) async {
        let dir = record.directoryName
        let directory = SessionPaths.directory(for: dir)
        // Nothing to transcribe if nothing was captured. A meeting recorded off
        // a virtual input (BlackHole, a Zoom/Teams audio device) is exact
        // zeros end to end; sending an hour of that to the cloud costs money
        // and comes back as hallucinated captions. Say what happened instead.
        if SessionRecovery.isDigitallySilent(files.values.map { measured($0, recording: record.duration) }) {
            record.state = .ready
            record.qualityPassPending = false
            record.processingError = Self.storedSilentRecordingMessage
            try? record.modelContext?.save()
            DebugTrace.log("final pass: \(dir) is digital silence (\(Int(record.duration))s) — not transcribing")
            return
        }

        // The live pass already ran Apple's on-device recognizer over this audio
        // in real time and its output is in the store. If it covers the
        // recording, decoding the file to run the same model again is pure
        // duplicated work — promote the stored segments instead. Sessions with no
        // live transcript at all (a Watch memo, an import, a session recovered
        // after a kill) are exactly the ones that need the on-device file pass.
        let plan = Self.plan(for: record, asked: engine)
        let liveFallback = SessionResummarizer.transcript(from: record), liveMarks = record.speakerMarks
        let notesBefore = record.notesMark
        let standIn = Self.standIn(for: record, asked: engine, offline: offline)
        // Apple's recognizer must not replace a better model's words. While the
        // month is used up it doesn't go first either: that model leaves
        // finished words alone, and may only be waiting for the app to open.
        let hasUsableLive = hasUsableLiveTranscript(record) || holdsStandIn(record) || standIn?.cloud == .usedUp
        // A pass that stays pending runs again; the user hears about the
        // summary once, not on every retry.
        let alreadyNotified = hasNotes(record)
        let owed = OwedPass.load(from: directory)
        // This device has listened to the file already, for want of the cloud.
        // It would only hear the same again.
        let deviceIsDone = owed.awaitsCloud == true
        // The cloud was chosen, but there is no access yet, or it fails now.
        // What this device writes down instead is for the meantime.
        let cloudIsMissing = Atomic(plan.engine == .cloudDiarized && !EngineFactory.hasFinalPassKey)

        guard let pipeline = EngineFactory.processingPipeline(
            engine: plan.engine, localSelection: plan.local,
            includeOnDeviceFallback: !hasUsableLive && !deviceIsDone, deviceHasRead: deviceIsDone,
            standIn: standIn, onDeviceTakeover: { cloudIsMissing.store(true, ordering: .relaxed) },
            writesNotes: !owed.wereEdited(record.note), accountId: accountId) else {
            audioIsDone(dir, token: token)
            await summarizeLiveTranscriptOnly(record: record, ownerName: ownerName, engine: plan.engine)
            return
        }

        // A retry has no meeting screen to read, only the names typed before.
        let roster = rosterSnapshots.isEmpty
            ? [RosterSnapshot(capturedAt: record.createdAt,
                              roster: MeetingRoster(participants: record.participants.map(\.name)))]
            : rosterSnapshots
        let names = RosterNameMapper.participantNames(in: roster, ownerName: ownerName)
        let hints = hints(in: directory, languages: languageHints) { names }

        do {
            nonisolated(unsafe) let pending = record
            let output = try await pipeline.process(
                files: files,
                ownerName: ownerName,
                hints: hints,
                // Somebody can have been added after the first part was sent.
                speakerParticipants: names,
                userNotes: (userNotes?.isEmpty == false) ? userNotes : nil,
                recordedAt: record.createdAt,
                liveFallback: liveFallback.turns.isEmpty ? nil : liveFallback,
                liveFallbackHasNotes: alreadyNotified,
                onTranscribed: { transcript in
                    await MainActor.run {
                        guard inFlight[dir] == token,
                              AccountStore.currentAccountId() == accountId else { return }
                        let awaitsCloud = cloudIsMissing.load(ordering: .relaxed)
                        setAwaitsCloud(awaitsCloud, in: directory)
                        saveEarlyTranscript(transcript, to: pending, ownerName: ownerName)
                        // The cloud's own words: only the notes are owed now.
                        if !awaitsCloud, standIn?.cloudError == nil, !Task.isCancelled {
                            CloudStandIn.clear(in: directory)
                        }
                        // The words are safe, and won't be paid for twice.
                        unfinished.clear(dir)
                        audioIsDone(dir, token: token)
                    }
                },
                onLiveFallback: { await MainActor.run { audioIsDone(dir, token: token) } })
            // Replaced by a fresh pass while this one was waiting: whatever it
            // got back is from a torn-down upload and must not be written.
            try Task.checkCancellation()
            guard AccountStore.currentAccountId() == accountId else { return }
            // In an empty file there is nothing for the cloud to hear either.
            let awaitsCloud = cloudIsMissing.load(ordering: .relaxed) && output.emptyReason != .noAudioCaptured
            if awaitsCloud, output.channelErrors.isEmpty { setAwaitsCloud(true, in: directory) }
            let cloudError = standIn?.cloudError

            // The on-device transcript is the only copy of what was said.
            // Replace it ONLY once the cloud pass has actually produced
            // turns — a pass that legitimately finds nothing (silence, a
            // dead tap, a service that returns zero segments) used to reach
            // `removeAll()` and leave the session "ready" and blank, which
            // is how a recorded conversation disappeared with no error.
            guard !output.transcript.turns.isEmpty else {
                record.state = .ready
                record.qualityPassPending = awaitsCloud
                record.processingError = awaitsCloud ? nothingHeardMessage : Self.emptyPassNotice(
                    reason: output.emptyReason,
                    keptOnDeviceTranscript: !record.segments.isEmpty)
                try record.modelContext?.save()
                DebugTrace.log("final pass: empty transcript for \(dir), live segments kept")
                return
            }

            // The final pass replaces live segments wholesale — unless the
            // transcript IS those live segments, promoted because nothing
            // could transcribe the audio. Rewriting them from themselves
            // would only relabel them as final, which they are not.
            if let wordCheck = output.wordCheck { DebugTrace.log("words: \(wordCheck)") }
            if let attributionError = output.attributionError {
                DebugTrace.log("speakers: \(attributionError) (named from the conversation: \(output.speakersAttributed))")
            }
            StoredSpeakers.keepNames(on: record, ownerName: ownerName, keptIn: directory)
            let given = givenNames(in: directory)
            let isLive = output.transcriptSource == .liveSegments
            if isLive, output.speakersAttributed {
                applySpeakerNames(output.transcript.turns.map(\.speakerKey), to: record)
            }
            // Only the channels that came back are replaced. A channel
            // that failed keeps its on-device text until a retry lands.
            let produced = Set(output.transcript.turns.map { $0.channel.rawValue })
            // A complete pass stored these words minutes ago, without names.
            // A name typed here since is put back below. Where another device
            // has named a speaker, that stands.
            let namedSince = output.channelErrors.isEmpty && record.segments.contains {
                $0.isFinal && produced.contains($0.channelRaw) && !StoredSpeakers.areUnnamed([$0], apartFrom: given)
            }
            let writesRows = output.transcriptSource == .finalPass && !namedSince
            if writesRows {
                record.segments.removeAll { produced.contains($0.channelRaw) }
                for turn in output.transcript.turns {
                    record.segments.append(StoredSegment(
                        text: turn.text, start: turn.start, end: turn.end,
                        channel: turn.channel,
                        speakerKey: output.transcript.speakerNames[turn.speakerKey] ?? turn.speakerKey,
                        isFinal: true))
                }
            }

            // The notes were written from these speakers.
            let marks = isLive && !output.speakersAttributed ? liveMarks : record.speakerMarks

            // Meet/Zoom roster → transcript names: rename diarized remote
            // speakers to the names seen on their tiles.
            if writesRows, let startedAt = recordingStartedAt, !rosterSnapshots.isEmpty {
                let remote = record.segments.filter {
                    $0.channelRaw != CaptureChannel.microphone.rawValue
                }
                let turns = remote.map {
                    RosterNameMapper.TurnRef(key: $0.speakerKey ?? "Other",
                                             start: $0.start, end: $0.end)
                }
                let renames = RosterNameMapper.renames(
                    snapshots: rosterSnapshots, startedAt: startedAt,
                    remoteTurns: turns, ownerName: ownerName)
                if !renames.isEmpty {
                    for segment in remote {
                        if let name = renames[segment.speakerKey ?? "Other"] {
                            segment.speakerKey = name
                        }
                    }
                    DebugTrace.log("roster renames applied: \(renames)")
                }
            }
            if writesRows || isLive && output.speakersAttributed { StoredSpeakers.give(given, to: record) }
            // Somebody has worked on the notes from the draft, maybe while this
            // ran. The transcript gets better; the notes stay as they left them.
            if record.notesChanged(since: notesBefore) { OwedPass.notesWereEdited(in: directory) }
            let keepsNotes = OwedPass.load(from: directory).wereEdited(record.note)
            let newNotes = keepsNotes ? nil : output.notes
            if let notes = newNotes {
                let note = record.note ?? SessionNote(roughMarkdown: userNotes ?? "")
                note.summaryMarkdown = notes.summaryMarkdown
                note.enhancedMarkdown = notes.enhancedNotesMarkdown
                note.decisionsJSON = try? JSONEncoder().encode(notes.decisions)
                // Notes from the draft may already have tasks linked to them.
                note.actionItemsJSON = try? JSONEncoder().encode(
                    SessionResummarizer.relinked(notes.actionItems, to: note.actionItemsJSON))
                record.note = note
                applyTitle(notes.title, to: record)
                record.renameNotes(since: marks)
            }
            if namedSince { StoredSpeakers.nameByChannel(record, ownerName: ownerName) }
            record.state = .ready
            // A channel that threw while another carried the pass leaves the
            // meeting half-transcribed. Say so rather than presenting it as
            // complete, and keep the pass pending so the next launch redoes it.
            switch (output.transcriptSource, output.channelErrors.isEmpty) {
            case (.finalPass, true):
                record.qualityPassPending = awaitsCloud
                record.processingError = awaitsCloud ? awaitsCloudMessage : nil
            case (.finalPass, false):
                record.qualityPassPending = true
                record.processingError = L(
                    "한쪽 채널을 정확하게 받아 적지 못했어요 (\(output.channelErrors.joined(separator: " · "))). 일부 내용이 빠졌을 수 있어요.",
                    "One channel couldn't be transcribed accurately (\(output.channelErrors.joined(separator: " · "))). Some of this meeting may be missing.")
                DebugTrace.log("final pass: partial channel failure — \(output.channelErrors.joined(separator: " | "))")
            case (.liveSegments, true):
                // No error: it listened to all of it and heard nobody. From the
                // cloud that is the answer, and asking again would only send
                // the audio again.
                record.qualityPassPending = awaitsCloud
                record.processingError = awaitsCloud ? awaitsCloudMessage
                    : emptyPassNotice(reason: .noSpeechFound, keptOnDeviceTranscript: true)
            case (.liveSegments, false):
                // Notes were still written, off the live transcript. The
                // pass stays pending so a working network heals it later.
                record.qualityPassPending = true
                let reason = output.channelErrors.joined(separator: " · ")
                record.processingError = holdsStandIn(record) ? standInMessage(reason)
                    : deviceIsDone ? awaitsCloudMessage
                    : draftNotice(monthlyLimit: output.monthlyLimitReached, reason: reason,
                                  hasNotes: newNotes != nil || alreadyNotified)
                DebugTrace.log("final pass: fell back to stored live transcript for \(dir)")
            }
            if !keepsNotes, !hasNotes(record), record.processingError == nil,
               EngineFactory.summarizer(for: plan.engine) == nil {
                record.processingError = EngineFactory.noWriterMessage(for: plan.engine)
            }
            if let summaryError = output.summaryError, !keepsNotes {
                record.qualityPassPending = true
                if output.transcriptSource == .finalPass, output.channelErrors.isEmpty {
                    record.processingError = summaryPendingMessage(summaryError)
                }
                DebugTrace.log("final pass: transcript kept, summary owed — \(summaryError)")
            }
            if let cloudError {
                record.qualityPassPending = true
                if output.summaryError == nil || keepsNotes {
                    record.processingError = standInMessage(detail(of: cloudError))
                }
            }
            // Relay merge is last-writer-wins on `updatedAt`, and the pass
            // just rewrote the transcript and the notes. Without this bump
            // the improved version loses the comparison against the other
            // device's older copy and silently never propagates — the
            // recording looks fine here and stays rough over there. A retry
            // that changed nothing must not win over an edit made there.
            if output.transcriptSource == .finalPass || newNotes != nil { record.touch() }
            try record.modelContext?.save()
            BrainClient.track("transcript_ready")

            if let notes = newNotes {
                rememberNotes(of: record)
                CompanionProgress.shared.award(.meetingSummarized)
                if !alreadyNotified {
                    SummaryNotifier.summaryReady(record: record, notes: notes)
                }
                MeetingDelegation.plan(record: record, engine: plan.engine, again: alreadyNotified)
                sendToWatchIfWatchMemo(record: record, notes: notes)
                // No automatic mail: notes leave only through the approve card
                // (MeetingShare), on whichever device the user taps it.
                autoExportToObsidianIfEnabled(record: record)
                // Last: one more model call, and nothing the user is waiting on.
                await rememberFromMeeting(record: record, notes: notes, engine: plan.engine)
            }
        } catch where Task.isCancelled || error is CancellationError {
            // A replaced pass must not publish state changes over its
            // replacement, and a deleted recording has no row to write to.
            guard inFlight[dir] == token else { return }
            record.state = .ready
            record.qualityPassPending = true
            try? record.modelContext?.save()
        } catch {
            // Cutting the audio into upload chunks failed. If the file itself
            // can't be decoded end to end, no retry will ever fix it; any other
            // cause (a temp file, a hiccup) keeps its retries. Judged by
            // reading the audio, not by the wording of the error.
            if error.localizedDescription.contains("Could not split the recording"),
               !files.values.contains(where: AudioFinalizer.isFullyReadable) {
                markUnreadable(record)
                return
            }
            // The live transcript stays put — it's already in `segments` and
            // nothing above this point touched it. Only the cloud half is
            // missing, so mark the session for retry rather than final.
            record.state = .ready
            record.qualityPassPending = true
            if case PipelineError.allChannelsFailed(_, monthlyLimitReached: true) = error {
                record.processingError = L(
                    "이번 달 클라우드 받아쓰기 시간을 다 썼어요. 오디오는 이 기기에 그대로 있고, 다음 달 1일부터 다시 시도해요.",
                    "This month's cloud transcription time is used up. The audio is still on this device. I'll retry from the 1st.")
            } else {
                record.processingError = failureMessage(error, hasLiveTranscript: !record.segments.isEmpty)
            }
            try? record.modelContext?.save()
            DebugTrace.log("final pass: \(dir) failed — \(error.localizedDescription)")
            BrainClient.trackFailure("transcript_ready", failure: .transcriptionFailed)
            // Once, for the recording the user just finished. Retries run on
            // every launch and foreground; announcing each one is what filled
            // the lock screen. The library row still shows the error.
            if announceFailure {
                SummaryNotifier.processingFailed(record: record, message: error.localizedDescription)
            }
        }
    }

    /// Writes the final transcript as soon as it exists, ahead of attribution
    /// and notes, marked "summary owed" so a pass killed after this point
    /// resumes with `summarizeStoredTranscript` instead of transcribing again.
    /// The rows carry no speaker, apart from names somebody has typed: nobody
    /// knows yet.
    private static func saveEarlyTranscript(_ transcript: AttributedTranscript, to record: RecordingSession,
                                            ownerName: String) {
        guard !Task.isCancelled, !transcript.turns.isEmpty else { return }
        let directory = SessionPaths.directory(for: record.directoryName)
        StoredSpeakers.keepNames(on: record, ownerName: ownerName, keptIn: directory)
        let produced = Set(transcript.turns.map { $0.channel.rawValue })
        record.segments.removeAll { produced.contains($0.channelRaw) }
        for turn in transcript.turns {
            record.segments.append(StoredSegment(
                text: turn.text, start: turn.start, end: turn.end, channel: turn.channel, isFinal: true))
        }
        // The names typed so far, line by line until the voices are told apart.
        StoredSpeakers.give(givenNames(in: directory).map {
            GivenName($0.name, to: $0.spans, reach: .lines)
        }, to: record)
        record.state = .ready
        record.qualityPassPending = true
        record.processingError = summaryPendingMessage(L(writingNotes[0], writingNotes[1]))
        record.touch()
        try? record.modelContext?.save()
        FinalPassStatus.shared.set(record.directoryName, .summarizing)
        DebugTrace.log("final pass: \(record.directoryName) transcript saved (\(transcript.turns.count) turns), notes next")
    }

    #if DEBUG && targetEnvironment(simulator)
    static func finishWarningFixtureRebuild(_ record: RecordingSession) {
        let turn = SpeakerTurn(speakerKey: "fixture", text: "Synthetic rebuilt transcript", start: 0, end: 1, channel: .microphone)
        saveEarlyTranscript(AttributedTranscript(turns: [turn]), to: record, ownerName: "")
    }
    #endif

    private static var awaitsCloudMessage: String {
        L("이 iPhone이 먼저 받아 적었어요. 설정의 '회의록 엔진'에서 ElevenLabs 키를 넣거나 Arca Cloud를 연결하면 더 정확하게 다시 받아 적어요.",
          "This iPhone transcribed it for now. Add an ElevenLabs key under Note engine in Settings, or connect Arca Cloud, and I'll redo it more accurately.")
    }

    private static var nothingHeardMessage: String {
        L("이 기기에서는 말소리를 찾지 못했어요. Arca 클라우드를 쓸 수 있게 되면 한 번 더 들어 볼게요.",
          "This device found no speech. I'll listen once more when Arca Cloud is available.")
    }

    private static func setAwaitsCloud(_ awaitsCloud: Bool, in directory: URL) {
        var owed = OwedPass.load(from: directory)
        owed.awaitsCloud = awaitsCloud
        owed.save(to: directory)
    }

    /// What the detail screen says while a transcript made during the recording
    /// stands in for the accurate one.
    private static func draftNotice(monthlyLimit: Bool, reason: String, hasNotes: Bool) -> String {
        switch (monthlyLimit, hasNotes) {
        case (true, true):
            return L("이번 달 클라우드 받아쓰기 시간을 다 썼어요. 녹음 중에 만든 받아쓰기로 먼저 정리했고, 다음 달 1일부터 다시 시도해요.",
                     "This month's cloud transcription time is used up. The notes are from the transcript made while recording. I'll retry from the 1st.")
        case (true, false):
            return L("이번 달 클라우드 받아쓰기 시간을 다 썼어요. 녹음 중에 만든 받아쓰기는 그대로 있어요. 회의록은 곧 다시 쓰고, 정확한 받아쓰기는 다음 달 1일부터 다시 시도해요.",
                     "This month's cloud transcription time is used up. The transcript made while recording is safe. I'll retry the notes soon, and the accurate transcript from the 1st.")
        case (false, true):
            return L("정확한 전사를 아직 못 했어요 (\(reason)). 실시간 전사로 먼저 요약했어요. 앱을 다시 열면 다시 시도해요.",
                     "The accurate transcript isn't ready yet (\(reason)). I summarized the live transcript for now. I'll retry next time you open the app.")
        case (false, false):
            return L("정확한 전사를 아직 못 했어요 (\(reason)). 녹음 중에 만든 받아쓰기는 그대로 있어요. 앱을 다시 열면 다시 시도해요.",
                     "The accurate transcript isn't ready yet (\(reason)). The transcript made while recording is safe. I'll retry next time you open the app.")
        }
    }

    /// What the detail screen says when the pass failed: what went wrong in
    /// plain words, then the actual error, so a screenshot is enough to debug.
    static func failureMessage(_ error: Error, hasLiveTranscript: Bool) -> String {
        let head = hasLiveTranscript
            ? L("정확한 받아쓰기를 아직 못 했어요. 녹음 중에 만든 받아쓰기는 그대로 있어요.",
                "The accurate transcript isn't ready yet. The transcript made while recording is safe.")
            : L("받아쓰기를 못 했어요. 오디오는 이 기기에 그대로 있어요.",
                "Transcription failed. The audio is still on this device.")
        let tail = L("자동으로 다시 시도해요.", "I'll retry automatically.")
        return "\(head) \(tail)\n\(L("이유", "Reason")): \(detail(of: error))"
    }

    private static func detail(of error: Error) -> String {
        let raw = error.localizedDescription
        let plain = UserFacingError.message(for: (error as? OpenAITranscriptionError).flatMap {
            if case .transport(let inner) = $0 { return inner } else { return nil }
        } ?? error)
        return String((plain == raw ? raw : "\(plain) (\(raw))").prefix(300))
    }

    private static func markUnreadable(_ record: RecordingSession) {
        record.state = .ready
        record.qualityPassPending = false
        record.processingError = record.segments.isEmpty
            ? L("녹음 파일이 손상돼서 받아 적을 수 없어요.", "The audio is damaged, so it can't be transcribed.")
            : L("오디오 파일이 손상됐어요. 녹음 중에 받아 적은 내용은 남아 있어요.", "The audio is damaged. The live transcript is still here.")
        try? record.modelContext?.save()
        DebugTrace.log("final pass: \(record.directoryName) audio unreadable — stopped retrying")
    }

    // MARK: - Audio compaction

    /// Re-encodes crash-safe CAF recordings into m4a before anything reads them.
    ///
    /// The order is what makes this safe: the m4a is verified by
    /// `AudioFinalizer`, the row is pointed at it and saved, and only then is
    /// the CAF deleted. A kill at any step leaves the CAF referenced or on disk,
    /// and the next pass simply does it again. A failure keeps the CAF — every
    /// transcriber reads it fine; it's only bigger.
    private static func compactRecordingFiles(record: RecordingSession,
                                              files: [CaptureChannel: URL]) async -> [CaptureChannel: URL] {
        var result = files
        for (channel, caf) in files where AudioFinalizer.isRecordingFile(caf) {
            let compacted: URL
            do {
                compacted = try await Task.detached(priority: .userInitiated) {
                    try TranscriptionProgress.$recording.withValue(caf) { try AudioFinalizer.compact(caf) }
                }.value
            } catch {
                DebugTrace.log("final pass: kept \(caf.lastPathComponent) uncompacted — \(error.localizedDescription)")
                continue
            }
            guard !Task.isCancelled, let context = record.modelContext else { continue }
            let seconds = AudioFinalizer.duration(of: compacted)
            let newPath = "\(record.directoryName)/\(compacted.lastPathComponent)"
            let asset = record.audioAssets.first { $0.channel == channel }
            let previousPath = asset?.relativePath
            let previousAssetDuration = asset?.duration
            let previousDuration = record.duration
            if let asset {
                asset.relativePath = newPath
                asset.duration = seconds
            } else {
                record.audioAssets.append(AudioAsset(channel: channel, relativePath: newPath, duration: seconds))
            }
            // A recording recovered after a kill has no duration of its own yet.
            if seconds > record.duration { record.duration = seconds }
            do {
                try context.save()
            } catch {
                record.duration = previousDuration
                if let asset, let previousPath, let previousAssetDuration {
                    asset.relativePath = previousPath
                    asset.duration = previousAssetDuration
                } else {
                    record.audioAssets.removeAll { $0.relativePath == newPath }
                }
                DebugTrace.log("final pass: couldn't record the compacted file — keeping the CAF (\(error))")
                continue
            }
            try? FileManager.default.removeItem(at: caf)
            result[channel] = compacted
        }
        return result
    }

    /// Finishes compaction for recordings that aren't owed a pass but still
    /// hold a CAF — a compaction that failed once, or a kill between saving the
    /// m4a and deleting the CAF. Runs with the launch sweep.
    static func compactLeftoverRecordings(context: ModelContext) {
        let sessions = (try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []
        for record in sessions where record.state != .recording && record.state != .processing
            && !record.qualityPassPending && inFlight[record.directoryName] == nil {
            let directory = SessionPaths.directory(for: record.directoryName)
            let cafs = ((try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)) ?? [])
                .filter(AudioFinalizer.isRecordingFile)
            guard !cafs.isEmpty else { continue }
            var toCompact: [CaptureChannel: URL] = [:]
            for caf in cafs {
                let cafPath = "\(record.directoryName)/\(caf.lastPathComponent)"
                let m4aPath = "\(record.directoryName)/\(AudioFinalizer.compactedURL(for: caf).lastPathComponent)"
                if record.audioAssets.contains(where: { $0.relativePath == cafPath }) {
                    let channel = CaptureChannel(rawValue: caf.deletingPathExtension().lastPathComponent) ?? .mixed
                    toCompact[channel] = caf
                } else if record.audioAssets.contains(where: { $0.relativePath == m4aPath }),
                          !FileManager.default.fileExists(atPath: SessionPaths.resolve(relativePath: m4aPath).path) {
                    // Restore a missing compacted copy from the surviving CAF.
                    // When both exist, keep the backup: existence alone can't
                    // prove the m4a is intact or equivalent to the original.
                    let channel = CaptureChannel(rawValue: caf.deletingPathExtension().lastPathComponent) ?? .mixed
                    toCompact[channel] = caf
                }
            }
            guard !toCompact.isEmpty else { continue }
            let token = UUID()
            inFlight[record.directoryName] = token
            Task { @MainActor in
                defer { if inFlight[record.directoryName] == token { inFlight[record.directoryName] = nil } }
                _ = await compactRecordingFiles(record: record, files: toCompact)
            }
        }
    }

    // MARK: - Notes

    /// Both languages: the error was written in whichever one was active then.
    private static let summaryPendingLeads = ["받아쓰기는 끝났고 요약만 아직이에요", "The transcript is done; only the summary"]

    /// The reason that stands while the notes are being written. Finding it on
    /// a pass that isn't running means the app went away in the middle.
    private static let writingNotes = ["회의록을 쓰는 중", "writing the notes"]

    static func owesOnlyNotes(_ record: RecordingSession) -> Bool {
        record.segments.contains(where: \.isFinal)
            && summaryPendingLeads.contains { record.processingError?.hasPrefix($0) == true }
    }

    private static func summaryPendingMessage(_ reason: String) -> String {
        L("받아쓰기는 끝났고 요약만 아직이에요 (\(reason)). 곧 다시 시도해요.",
          "The transcript is done; only the summary is still pending (\(reason)). I'll retry soon.")
    }

    private static func hasNotes(_ record: RecordingSession) -> Bool {
        !(record.note?.summaryMarkdown ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Whether the accurate transcript is still owed, or can be asked for. The
    /// pass that brings it writes new notes.
    private static func notesAreForNow(_ record: RecordingSession) -> Bool {
        record.qualityPassPending || staysOnDevice(record)
    }

    /// The notes are the app's own as of now. That pass can tell by this whether
    /// somebody has worked on them since.
    static func rememberNotes(of record: RecordingSession) {
        guard notesAreForNow(record), let note = record.note else { return }
        let directory = SessionPaths.directory(for: record.directoryName)
        var owed = OwedPass.load(from: directory)
        owed.notes = OwedPass.digest(of: note)
        owed.save(to: directory)
    }

    /// New notes in place of the ones there now, or at `before`. Nil when somebody
    /// has corrected those meanwhile: their words stay, for the next attempt too.
    private static func writeNotes(for record: RecordingSession, with summarizer: any Summarizer,
                                   replacing before: NotesMark? = nil) async throws -> MeetingNotes? {
        do {
            // No watchdog looks after what the user asked for.
            return try await withDeadline(seconds: notesQuietLimit) { @MainActor in
                try await SessionResummarizer.resummarize(record, using: summarizer, replacing: before)
            }
        } catch ResummarizeError.notesChanged {
            if notesAreForNow(record) {
                OwedPass.notesWereEdited(in: SessionPaths.directory(for: record.directoryName))
            }
            return nil
        }
    }

    /// Finishes a recording whose words are already stored: who said them, then
    /// the notes.
    private static func summarizeStoredTranscript(record: RecordingSession, ownerName: String) async {
        let dir = record.directoryName
        record.state = .ready
        let owed = OwedPass.load(from: SessionPaths.directory(for: dir))
        // Somebody has worked on the notes from the draft, so those stay.
        let keepsNotes = owed.wereEdited(record.note)
        // They can also do it while this runs.
        let notesBefore = record.notesMark
        let hadNotes = hasNotes(record)
        let engine = plan(for: record).engine
        let summarizer = EngineFactory.summarizer(for: engine)
        // The best engine's notes wait for a key. A phone that can't write its
        // own never will, so the free engine is done with the transcript.
        guard keepsNotes || summarizer != nil || engine == .localFree else {
            try? record.modelContext?.save()
            return
        }
        // The app went away after the words were stored, before anyone knew
        // who said them. Not a third time, though: if it went away during this
        // step twice, the step may be why.
        if writingNotes.contains(where: { record.processingError?.contains("(\($0))") == true }),
           !unfinished.isSuspect(dir) {
            await tellVoicesApart(in: record, ownerName: ownerName)
        }
        guard !Task.isCancelled else { return }
        await attributeStoredSpeakers(record, ownerName: ownerName)
        guard !Task.isCancelled else { return }
        do {
            var written: MeetingNotes?
            if !keepsNotes, let summarizer {
                written = try await writeNotes(for: record, with: summarizer, replacing: notesBefore)
                if let written { applyTitle(written.title, to: record) }
            }
            StoredSpeakers.nameByChannel(record, ownerName: ownerName)
            // Words this device wrote for the cloud still owe the cloud's pass.
            let standsIn = holdsStandIn(record), awaitsCloud = owed.awaitsCloud == true
            record.qualityPassPending = standsIn || awaitsCloud
            record.processingError = standsIn ? standInMessage() : awaitsCloud ? awaitsCloudMessage
                : keepsNotes || summarizer != nil ? nil : EngineFactory.noWriterMessage(for: engine)
            record.touch()
            try? record.modelContext?.save()
            BrainClient.track("transcript_ready")
            guard let notes = written else { return }
            rememberNotes(of: record)
            CompanionProgress.shared.award(.meetingSummarized)
            if !hadNotes { SummaryNotifier.summaryReady(record: record, notes: notes) }
            MeetingDelegation.plan(record: record, engine: engine, again: hadNotes)
            sendToWatchIfWatchMemo(record: record, notes: notes)
            await rememberFromMeeting(record: record, notes: notes, engine: engine)
        } catch {
            guard !Task.isCancelled else { return }
            record.qualityPassPending = true
            record.processingError = summaryPendingMessage(error.localizedDescription)
            try? record.modelContext?.save()
        }
    }

    // MARK: - Speakers

    struct ResplitOutcome: Equatable {
        var droppedCopies: Int
        var speakers: Int
        var ownerMatched: Bool
    }

    enum ResplitError: LocalizedError {
        case noAudio, busy, changed, failed(String)
        var errorDescription: String? {
            switch self {
            case .noAudio: return L("이 기기에 녹음 오디오가 없어서 다시 나눌 수 없어요.",
                                    "The recording's audio isn't on this device, so speakers can't be redone.")
            case .busy: return L("이 녹음은 지금 처리 중이에요. 끝나면 다시 눌러주세요.",
                                 "This recording is still processing. Try again when it's done.")
            case .changed: return L("화자를 나누는 동안 받아쓰기가 바뀌었어요. 다시 눌러주세요.",
                                    "The transcript changed while I was telling the voices apart. Please try again.")
            case .failed(let detail): return L("목소리로 화자를 나누지 못했어요: \(detail)",
                                               "Couldn't tell the voices apart: \(detail)")
            }
        }
    }

    /// "화자 다시 나누기": reruns channel dedup and voice separation over the
    /// stored transcript and the audio on disk. Nothing is transcribed or
    /// uploaded again — the words stay; only who said them, and copies the
    /// other channel already had, change.
    static func resplitSpeakers(_ record: RecordingSession, ownerName: String) async throws -> ResplitOutcome {
        try await inPlaceOfAPass(on: record) {
            let notesBefore = record.notesMark
            let outcome = try await splitStoredVoices(record, ownerName: ownerName, oneVoiceIsOwner: true,
                                                      timeLimit: 3_600)
            // Who said what decides whose to-dos are whose: rewrite the notes.
            if let summarizer = EngineFactory.summarizer(for: plan(for: record).engine),
               SessionResummarizer.canResummarize(record),
               let notes = try? await writeNotes(for: record, with: summarizer, replacing: notesBefore) {
                applyTitle(notes.title, to: record)
                rememberNotes(of: record)
                try? record.modelContext?.save()
            }
            return outcome
        }
    }

    /// "리포트 다시 만들기", "다시 요약하기": new notes from the stored words.
    static func rewriteNotes(of record: RecordingSession) async throws {
        let summarizer = try writer(for: record)
        try await inPlaceOfAPass(on: record) {
            FinalPassStatus.shared.set(record.directoryName, .summarizing)
            guard try await writeNotes(for: record, with: summarizer) != nil else { throw ResummarizeError.notesChanged }
            // The app's own words: a better transcript may replace them.
            rememberNotes(of: record)
        }
    }

    /// Runs what the user asked for as if it were the recording's pass. None can
    /// start on the same rows in the meantime, and leave the notes of the older
    /// transcript on the better one. Deleting the recording ends this too.
    private static func inPlaceOfAPass<T: Sendable>(on record: RecordingSession,
                                                    _ work: @escaping @MainActor () async throws -> T) async throws -> T {
        let dir = record.directoryName
        guard inFlight[dir] == nil else { throw ResplitError.busy }
        let token = UUID()
        inFlight[dir] = token
        defer { if inFlight[dir] == token { forget(dir) } }
        let running = Task { @MainActor in try await work() }
        passTasks[dir] = Task {
            await withTaskCancellationHandler { _ = await running.result } onCancel: { running.cancel() }
        }
        return try await running.value
    }

    /// Tells the voices of a stored transcript apart, if nobody has yet.
    private static func tellVoicesApart(in record: RecordingSession, ownerName: String) async {
        let dir = record.directoryName
        guard StoredSpeakers.areUnnamed(record.segments, apartFrom: givenNames(in: SessionPaths.directory(for: dir)))
        else { return }
        do {
            // One voice says nothing yet: the conversation may tell more.
            _ = try await splitStoredVoices(record, ownerName: ownerName, oneVoiceIsOwner: false)
        } catch {
            DebugTrace.log("speakers: \(dir) left as one voice — \(error.localizedDescription)")
        }
        quiet[dir] = 0
    }

    /// The names somebody typed for the voices of this recording.
    private static func givenNames(in directory: URL) -> [GivenName] { OwedPass.load(from: directory).names ?? [] }

    private static func splitStoredVoices(_ record: RecordingSession, ownerName: String, oneVoiceIsOwner: Bool,
                                          timeLimit: Int = 300) async throws -> ResplitOutcome {
        let dir = record.directoryName
        let mic = record.audioAssets.first { $0.channel == .microphone }
            .map { SessionPaths.resolve(relativePath: $0.relativePath) }
        guard let mic, FileManager.default.fileExists(atPath: mic.path) else { throw ResplitError.noAudio }
        StoredSpeakers.keepNames(on: record, ownerName: ownerName, keptIn: SessionPaths.directory(for: dir))
        let split: StoredSpeakers.Split
        do {
            split = try await StoredSpeakers.splitVoices(
                of: record, micFile: mic, ownerName: ownerName,
                with: EngineFactory.speakerPass(for: plan(for: record).engine, timeLimit: timeLimit),
                oneVoiceIsOwner: oneVoiceIsOwner, given: { givenNames(in: SessionPaths.directory(for: dir)) })
        } catch StoredSpeakers.SplitError.voices(let detail) {
            throw ResplitError.failed(detail)
        } catch StoredSpeakers.SplitError.changedMeanwhile {
            throw ResplitError.changed
        }
        record.touch()
        try? record.modelContext?.save()
        if let readingError = split.readingError { DebugTrace.log("speakers: not read for \(dir) — \(readingError)") }
        DebugTrace.log("speakers: resplit \(dir) — dropped \(split.droppedCopies) copies, mic voices \(split.micVoices), owner matched \(split.ownerMatched)")
        return ResplitOutcome(droppedCopies: split.droppedCopies,
                              speakers: Set(record.segments.compactMap(\.speakerKey)).count,
                              ownerMatched: split.ownerMatched)
    }

    /// Writes one speaker name per stored segment, in transcript order.
    private static func applySpeakerNames(_ names: [String], to record: RecordingSession) {
        let segments = SessionResummarizer.orderedSegments(record)
        guard names.count == segments.count else {
            DebugTrace.log("speakers: \(names.count) names for \(segments.count) segments — not applied")
            return
        }
        for (segment, name) in zip(segments, names) { segment.speakerKey = name }
        record.touch()
        try? record.modelContext?.save()
    }

    /// Names the speakers of a stored transcript that has none yet, so the
    /// summary and the "대신 처리할까요?" plan know whose action items are whose.
    private static func attributeStoredSpeakers(_ record: RecordingSession, ownerName: String) async {
        guard let attributor = EngineFactory.speakerAttributor(for: plan(for: record).engine) else { return }
        let dir = record.directoryName
        do {
            guard try await StoredSpeakers.attribute(
                record, ownerName: ownerName, with: attributor,
                given: { givenNames(in: SessionPaths.directory(for: dir)) }) else { return }
            record.touch()
            try? record.modelContext?.save()
        } catch {
            DebugTrace.log("speakers: attribution skipped for \(dir) — \(error.localizedDescription)")
        }
    }

    /// What to tell the user when the pass ran fine and still found nothing.
    ///
    /// Worded so the two cases can't be confused: an empty capture is a fact
    /// about the audio, whereas "no speech found" with an on-device transcript
    /// on file means their words are safe and only the cloud polish is missing.
    private static func emptyPassNotice(reason: ProcessingPipeline.EmptyReason?,
                                       keptOnDeviceTranscript: Bool) -> String? {
        switch reason {
        case .noAudioCaptured:
            return L("녹음된 소리가 없어요. 오디오 파일이 비어 있어요.",
                     "No sound was recorded. The audio file is empty.")
        case .noSpeechFound, .none:
            if keptOnDeviceTranscript {
                return L("정확한 받아쓰기에서 말소리를 찾지 못했어요. 이 기기에서 만든 받아쓰기를 아래에 남겨뒀어요.",
                         "The accurate pass found no speech. The transcript made on this device is kept below.")
            }
            return L("녹음에서 말소리를 찾지 못했어요.",
                     "No speech was found in this recording.")
        }
    }

    /// Whether the stored live transcript is complete enough to stand in for a
    /// failed final pass.
    private static func hasUsableLiveTranscript(_ record: RecordingSession) -> Bool {
        let texted = record.segments.filter {
            !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
        return SessionRecovery.liveTranscriptCovers(
            duration: record.duration,
            lastSegmentEnd: texted.map(\.end).max() ?? 0,
            hasText: !texted.isEmpty)
    }

    /// No transcription engine is available for this session, so summarize what
    /// the live pass already wrote instead of leaving a bare transcript.
    ///
    /// An install with an Anthropic key but no OpenAI key used to get a
    /// transcript and nothing else — the message told the user to add a key and
    /// stopped there, even though the notes only ever needed the transcript.
    /// An empty or inaudible recording comes back titled "<UNKNOWN>" — keep
    /// the dated default instead.
    private static func applyTitle(_ raw: String, to record: RecordingSession) {
        guard !SessionTitle.isPlaceholder(raw) else { return }
        record.title = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func summarizeLiveTranscriptOnly(record: RecordingSession, ownerName: String,
                                                    engine: TranscriptionEngine) async {
        let notesBefore = record.notesMark
        // The free engine's normal path where no model is installed: the live
        // pass already is the transcript, and its notes are the whole job.
        if engine == .localFree {
            record.state = .ready
            // Owed until the notes are there. The app can go away before that.
            record.qualityPassPending = !hasNotes(record) && SessionResummarizer.canResummarize(record)
            // Without words, this device has listened already and heard nobody.
            record.processingError = record.segments.isEmpty
                ? emptyPassNotice(reason: .noSpeechFound, keptOnDeviceTranscript: false) : nil
            try? record.modelContext?.save()
            guard record.qualityPassPending else { return }
            await tellVoicesApart(in: record, ownerName: ownerName)
            guard !Task.isCancelled else { return }
            StoredSpeakers.nameByChannel(record, ownerName: ownerName)
            guard let summarizer = EngineFactory.summarizer(for: engine) else {
                record.qualityPassPending = false
                record.processingError = EngineFactory.noWriterMessage(for: engine)
                try? record.modelContext?.save()
                return
            }
            do {
                let notes = try await writeNotes(for: record, with: summarizer, replacing: notesBefore)
                if let notes { applyTitle(notes.title, to: record) }
                record.qualityPassPending = false
                record.touch()
                try? record.modelContext?.save()
                BrainClient.track("transcript_ready")
                guard let notes else { return }
                rememberNotes(of: record)
                CompanionProgress.shared.award(.meetingSummarized)
                SummaryNotifier.summaryReady(record: record, notes: notes)
                MeetingDelegation.plan(record: record, engine: engine)
            } catch {
                guard !Task.isCancelled else { return }
                // Keep it owed: the model may only have been waiting for the app.
                record.qualityPassPending = true
                record.processingError = summaryPendingMessage(error.localizedDescription)
                try? record.modelContext?.save()
                DebugTrace.log("final pass: live-transcript summary failed — \(error)")
            }
            return
        }
        record.state = .ready
        // Pending on purpose: coming online (or adding a key) later heals the
        // session on the next sweep.
        record.qualityPassPending = true
        let deviceIsDone = OwedPass.load(from: SessionPaths.directory(for: record.directoryName)).awaitsCloud == true
        record.processingError = deviceIsDone ? (record.segments.isEmpty ? nothingHeardMessage : awaitsCloudMessage) : L(
            "클라우드 전사에 연결하지 못했어요. 인터넷이 연결되면 다시 시도해요. 설정에서 회의록 엔진을 '무료'로 바꾸면 이 iPhone이 다 해요.",
            "Couldn't reach cloud transcription. I'll retry once you're online. With the note engine set to \"Free\" in Settings, this iPhone does everything.")
        try? record.modelContext?.save()
        guard !hasNotes(record), SessionResummarizer.canResummarize(record),
              let summarizer = EngineFactory.summarizer(for: engine) else { return }
        await tellVoicesApart(in: record, ownerName: ownerName)
        guard !Task.isCancelled else { return }
        await attributeStoredSpeakers(record, ownerName: ownerName)
        guard !Task.isCancelled else { return }
        do {
            guard let notes = try await writeNotes(for: record, with: summarizer, replacing: notesBefore) else { return }
            applyTitle(notes.title, to: record)
            record.processingError = L(
                "실시간 전사로 먼저 요약했어요. 인터넷이 연결되면 더 정확하게 다시 요약해요.",
                "I summarized the live transcript for now. I'll redo it more accurately once you're online.")
            rememberNotes(of: record)
            try? record.modelContext?.save()
            BrainClient.track("transcript_ready")
            SummaryNotifier.summaryReady(record: record, notes: notes)
            MeetingDelegation.plan(record: record, engine: engine)
        } catch {
            DebugTrace.log("final pass: live-transcript summary failed — \(error)")
        }
    }

    /// Re-runs the quality pass for every recording that never got one — a
    /// missing key, no network, a quit mid-pass, an old bug.
    ///
    /// Driven by `qualityPassPending` rather than by matching words inside
    /// `processingError`, because a recording's second chance must not depend on
    /// the phrasing of an error message.
    /// - Parameter resetStuckPasses: pass `true` only at launch. A session left
    ///   in `.processing` means the app went away mid-upload; in a brand-new
    ///   process no pass can still be running, so those are safe to reclaim.
    ///   Mid-session (e.g. on a network change) a `.processing` session really
    ///   is in flight and must be left alone.
    static func retryPending(context: ModelContext, ownerName: String,
                             languageHints: [String],
                             resetStuckPasses: Bool = false) {
        let sessions = (try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []
        if resetStuckPasses {
            for record in sessions where record.state == .processing {
                record.state = .ready
                record.qualityPassPending = true
            }
        }
        for record in sessions where record.qualityPassPending {
            // Notes from a version that kept nothing to compare them with. An edit
            // made from now on is seen, however long the pass has to wait.
            if resetStuckPasses, hasNotes(record),
               OwedPass.load(from: SessionPaths.directory(for: record.directoryName)).notes == nil {
                rememberNotes(of: record)
            }
            retry(record: record, ownerName: ownerName, languageHints: languageHints)
        }
    }

    /// Re-runs the quality pass for sessions whose last attempt failed (dead
    /// key, network, an old bug) or never finished at all — audio is still on
    /// disk, so a working key on the next launch heals the library.
    ///
    /// Complements `retryPending`: that one trusts the `qualityPassPending`
    /// flag, this one recognizes the sessions that predate the flag or were
    /// killed before anything could be written — a session killed mid-pass has
    /// no error text and sat in `.processing` forever. See
    /// `SessionRecovery.needsFinalPass`.
    static func retryFailed(context: ModelContext, ownerName: String,
                            languageHints: [String]) {
        let owed = owedRecordings(context: context)
        // Here, because this runs right after orphan recovery at launch: hours
        // of audio it has just adopted count too.
        let hold = BacklogHold()
        if !hold.isDecided, AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId {
            // Whether the cloud is in use is asked later, for each recording. A
            // key that can't be read at this launch would make it look unused.
            let seconds = billableAudioSeconds(owed.filter { !staysOnDevice($0) })
            hold.decide(owedSeconds: seconds)
            DebugTrace.log("backlog: \(owed.count) owed, \(Int(seconds))s, \(hold.isHolding ? "held until the user says yes" : "goes on")")
            NotificationCenter.default.post(name: backlogHoldChanged, object: nil)
        }
        for record in owed {
            retry(record: record, ownerName: ownerName, languageHints: languageHints)
        }
    }

    private static func owedRecordings(context: ModelContext) -> [RecordingSession] {
        ((try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []).filter { record in
            // `qualityPassPending` too: it's what orphan recovery sets on a
            // recording revived after a kill, and the retry runs right after
            // that recovery at launch. Without it the revived recording waited
            // for the next network change before anything transcribed it.
            record.qualityPassPending || SessionRecovery.needsFinalPass(
                state: record.state,
                processingError: record.processingError,
                hasAudio: !record.audioAssets.isEmpty)
        }
    }

    // MARK: - Old recordings that wait for a yes

    static let backlogHoldChanged = Notification.Name("arcaBacklogHoldChanged")

    static func isHeld(_ record: RecordingSession) -> Bool {
        usesCloud(record) && BacklogHold().holds(record.directoryName, createdAt: record.createdAt)
    }

    /// Recordings from before this version that no automatic pass uploads.
    static func heldBacklog(context: ModelContext) -> (count: Int, seconds: Double) {
        guard BacklogHold().isHolding else { return (0, 0) }
        let held = owedRecordings(context: context).filter {
            isHeld($0) && inFlight[$0.directoryName] == nil && hasRecoverableAudio($0)
        }
        return (held.count, billableAudioSeconds(held))
    }

    /// The user said yes to uploading them.
    static func releaseBacklog(context: ModelContext, ownerName: String, languageHints: [String]) {
        BacklogHold().release()
        CloudMonthlyLimit().lift()
        NotificationCenter.default.post(name: backlogHoldChanged, object: nil)
        retryFailed(context: context, ownerName: ownerName, languageHints: languageHints)
    }

    /// Re-runs the pass for one recording. Returns false when there's nothing to
    /// work with (already running, no audio left on this device), so a button
    /// can stay honest about whether it did anything.
    /// Automatic attempts per session this launch, and when the last began.
    /// Sweeps fire on every foreground; a recording that keeps failing must
    /// not re-upload the whole meeting each time the user opens the app.
    private static var attempts: [String: (count: Int, last: Date)] = [:]

    /// 1, 2, 4 … minutes between automatic retries, capped at an hour.
    static func retryDelay(afterAttempts count: Int) -> TimeInterval {
        count == 0 ? 0 : min(3600, 60 * pow(2, Double(count - 1)))
    }

    @discardableResult
    static func retry(record: RecordingSession, ownerName: String,
                      languageHints: [String],
                      engine: TranscriptionEngine? = nil,
                      userInitiated: Bool = false) -> Bool {
        guard AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId,
              record.state != .recording,
              record.directoryName != AppServices.shared.coordinator.activeDirectoryName else { return false }
        // Running, unless it has stopped moving: a pass suspended mid-upload
        // never resumes on its own, and it used to hold the slot forever, so
        // neither the sweep nor the button could start a fresh one until the
        // app was force-quit.
        let stalled = isStalled(record.directoryName)
        if inFlight[record.directoryName] != nil, !stalled {
            if userInitiated { queue.promote(record.directoryName) }
            return false
        }
        guard record.state != .processing || stalled else { return false }
        if userInitiated {
            BacklogHold().allow(record.directoryName)
        } else if engine != .localFree, isHeld(record) {
            return false
        }
        let previous = attempts[record.directoryName]
        if !userInitiated, !stalled, engine == nil, let previous,
           Date.now.timeIntervalSince(previous.last) < retryDelay(afterAttempts: previous.count) {
            return false
        }
        // The user may know that the month has minutes again, after a bigger
        // plan for one. If it doesn't, the next refusal says so. A recording
        // that stays on this device says nothing about them.
        if userInitiated {
            if usesCloud(record, engine) { CloudMonthlyLimit().lift() }
        } else if !isWorthRetrying(record, engine: engine) {
            return false
        }
        var files: [CaptureChannel: URL] = [:]
        for asset in record.audioAssets {
            files[asset.channel] = SessionPaths.resolve(relativePath: asset.relativePath)
        }
        guard (engine == nil && owesOnlyNotes(record))
                || files.values.contains(where: { FileManager.default.fileExists(atPath: $0.path) }) else { return false }
        if stalled {
            abandon(record, "finished no upload for \(Int(stallAfter))s")
            // The system held the transfer back; the recording did nothing wrong.
            unfinished.clear(record.directoryName)
        }
        attempts[record.directoryName] = ((previous?.count ?? 0) + 1, .now)
        run(record: record, files: files,
            userNotes: record.note?.roughMarkdown,
            ownerName: ownerName, languageHints: languageHints,
            engine: engine, urgent: userInitiated)
        return true
    }

    /// Who writes this recording's notes, or why nobody can. The engine it was
    /// made with decides.
    static func writer(for record: RecordingSession) throws -> any Summarizer {
        let engine = plan(for: record).engine
        guard let summarizer = EngineFactory.summarizer(for: engine) else {
            throw NoWriter(errorDescription: EngineFactory.noWriterMessage(for: engine))
        }
        return summarizer
    }

    private struct NoWriter: LocalizedError { var errorDescription: String? }

    static func usesCloud(_ record: RecordingSession, _ asked: TranscriptionEngine? = nil) -> Bool {
        plan(for: record, asked: asked).engine == .cloudDiarized
    }

    /// Whether an automatic pass could make this recording any better now.
    private static func isWorthRetrying(_ record: RecordingSession, engine: TranscriptionEngine?) -> Bool {
        // Without words there will be no notes, so those can't tell that this
        // device has done its part.
        let heardNothing = record.segments.isEmpty
            && OwedPass.load(from: SessionPaths.directory(for: record.directoryName)).awaitsCloud == true
        return SessionRecovery.isWorthRetrying(
            hasNotes: hasNotes(record) || heardNothing, owesOnlyNotes: engine == nil && owesOnlyNotes(record),
            usesCloud: usesCloud(record, engine), cloudIsUsable: EngineFactory.cloudIsUsable)
            // Without an upload: iOS runs a model only while the app is in front.
            || (UIApplication.shared.applicationState == .active && standIn(for: record, asked: engine) != nil)
    }

    /// Whether the user can ask for the accurate transcript of a recording that
    /// has one from this device. Automatic retries wait for the month to turn;
    /// a bigger plan doesn't have to. Neither does somebody who recorded "on
    /// this device" and has moved to the cloud since.
    static func canTranscribeAgain(_ record: RecordingSession) -> Bool {
        record.state == .ready && (record.qualityPassPending || staysOnDevice(record)) && !record.segments.isEmpty
            && !owesOnlyNotes(record) && inFlight[record.directoryName] == nil
            && EngineFactory.transcriptionEngine == .cloudDiarized && EngineFactory.hasFinalPassKey
            && hasRecoverableAudio(record)
    }

    /// Recorded "on this device": nothing uploads it unless the user asks for that.
    static func staysOnDevice(_ record: RecordingSession) -> Bool { plan(for: record).local != nil }

    /// Asks the cloud for a recording that has words from this device. One
    /// recorded "on this device" is a cloud recording from then on, with words
    /// that stand in. Otherwise a retry after a failed upload would go back to
    /// the device.
    static func transcribeAgain(_ record: RecordingSession, ownerName: String, languageHints: [String]) {
        if staysOnDevice(record) {
            let directory = SessionPaths.directory(for: record.directoryName)
            if record.segments.contains(where: \.isFinal) { CloudStandIn.mark(in: directory) }
            CohereSelection.forget(in: directory)
            record.onDeviceTranscriptionRaw = nil
        }
        retry(record: record, ownerName: ownerName, languageHints: languageHints, userInitiated: true)
    }

    // MARK: - Recovery

    nonisolated private static let minimumAudioBytes = 4_096

    /// Whether this recording still has real audio on this device.
    ///
    /// The rules match the pipeline's: a file with nothing in it is a capture
    /// that never happened, and offering to "recover" it would be a false
    /// promise.
    static func hasRecoverableAudio(_ record: RecordingSession) -> Bool {
        let assets = record.audioAssets.map { (SessionPaths.resolve(relativePath: $0.relativePath), $0.duration) }
        return assets.contains { holdsAudio($0.0, duration: $0.1) }
            && !SessionRecovery.isDigitallySilent(assets.map {
                measured($0.0, stored: $0.1, recording: record.duration)
            })
    }

    /// Size alone can't tell: an empty m4a is 12 KB. A known length settles
    /// it, so only the few files without one are opened.
    nonisolated private static func holdsAudio(_ url: URL, duration: TimeInterval) -> Bool {
        fileSize(url) > minimumAudioBytes && (duration > 0 || !AudioFinalizer.isEmpty(url))
    }

    // iPhone recognizes stored copies by their opening words in SessionRecovery.isStoredSilentRecordingError.
    // Keep those words when rewording, or extend the matcher and its table test.
    private static let storedSilentRecordingMessage = L(
        "녹음에 소리가 들어오지 않았어요. 이 녹음은 복구할 수 없어요. 시스템 설정 › 사운드 › 입력에서 BlackHole이나 Zoom/Teams 같은 가상 장치가 골라져 있는지 확인해주세요.",
        "No sound reached this recording, and it can't be recovered. In System Settings › Sound › Input, check whether a virtual device like BlackHole or Zoom/Teams audio is selected.")

    static var silentRecordingMessage: String {
        L("녹음에 소리가 들어오지 않았어요. 이 녹음은 복구할 수 없어요. 이어폰이나 블루투스 기기가 연결되어 있으면 연결을 끊고, 내장 마이크로 짧게 시험 녹음을 해 보세요.",
          "No sound reached this recording, and it can't be recovered. If earphones or a Bluetooth device is connected, disconnect it and make a short test recording with the built-in microphone.")
    }

    /// What `SessionRecovery.isDigitallySilent` goes by. The recording's own
    /// length only stands in for a file that holds nothing.
    nonisolated private static func measured(_ file: URL, stored: TimeInterval = 0,
                                             recording: TimeInterval) -> SessionRecovery.CapturedFile {
        let seconds = stored > 0 ? stored : AudioFinalizer.duration(of: file)
        return .init(bytes: fileSize(file), seconds: seconds > 0 ? seconds : recording,
                     largestPacket: { AudioFinalizer.largestPacket(of: file) })
    }

    struct LibraryWarnings: Sendable {
        var recoverableCount = 0
        var silentCount = 0
        /// Audio that goes to the cloud while that is the setting.
        var billableSeconds: Double = 0
        /// Recorded "on this device", which is where a rebuild keeps them.
        var onDeviceCount = 0
        var onDeviceSeconds: Double = 0
    }

    nonisolated static func libraryWarnings(in container: ModelContainer, audioRoot: URL) throws -> LibraryWarnings {
        let context = ModelContext(container)
        var warnings = LibraryWarnings()
        let request = FetchDescriptor<RecordingSession>(predicate: #Predicate {
            $0.stateRaw != "recording" && $0.stateRaw != "processing" && !$0.audioAssets.isEmpty
        })
        try context.enumerate(request, batchSize: 64) { record in
            try Task.checkCancellation()
            let segmentCount = record.segments.count
            guard segmentCount <= 4 else { return }
            let assets = record.audioAssets.filter {
                holdsAudio(audioRoot.appendingPathComponent($0.relativePath), duration: $0.duration)
            }
            guard !assets.isEmpty else { return }
            if SessionRecovery.isDigitallySilent(assets.map {
                measured(audioRoot.appendingPathComponent($0.relativePath), stored: $0.duration, recording: record.duration)
            }) {
                warnings.silentCount += 1
            } else if segmentCount == 0 {
                warnings.recoverableCount += 1
                let seconds = assets.reduce(0) { $0 + max($1.duration, 0) }
                if CohereSelection.saved(in: audioRoot.appendingPathComponent(record.directoryName),
                                         recording: record.onDeviceTranscriptionRaw) == nil {
                    warnings.billableSeconds += seconds
                } else {
                    warnings.onDeviceCount += 1
                    warnings.onDeviceSeconds += seconds
                }
            }
        }
        return warnings
    }

    /// A finished session whose audio is digital silence (and whose live pass,
    /// at most, hallucinated a few captions over it).
    static func isDigitallySilent(_ record: RecordingSession) -> Bool {
        guard record.state != .recording, record.state != .processing,
              record.segments.count <= 4 else { return false }
        let files = record.audioAssets.map {
            measured(SessionPaths.resolve(relativePath: $0.relativePath), stored: $0.duration, recording: record.duration)
        }
        return files.contains { $0.bytes > minimumAudioBytes } && SessionRecovery.isDigitallySilent(files)
    }

    /// Relabels sessions recorded before the silence check existed, so their
    /// detail view says "nothing was captured" instead of "no speech found".
    /// Cheap (file attributes only for sessions with ≤4 segments); rides the
    /// Mac heartbeat.
    static func markSilentRecordings(context: ModelContext) {
        let sessions = (try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []
        var changed = false
        for record in sessions where isDigitallySilent(record) && record.processingError != storedSilentRecordingMessage {
            record.processingError = storedSilentRecordingMessage
            record.qualityPassPending = false
            changed = true
        }
        if changed { try? context.save() }
    }

    nonisolated private static func fileSize(_ url: URL) -> Int {
        (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int) ?? 0
    }

    /// Recordings whose transcript is missing but whose audio is still here, so
    /// the text can be rebuilt from scratch.
    ///
    /// This is the repair path for sessions damaged before the destructive
    /// replace was fixed: the audio was never touched, only the transcript rows
    /// were dropped, so every one of these is fully recoverable.
    ///
    /// Deliberately `segments.isEmpty` and not "has no *final* segments": a
    /// recording that still holds its on-device transcript is readable, so
    /// re-running it is a quality upgrade, not a recovery. Bundling those into a
    /// "rebuild all" would spend money on text the user already has.
    static func recoverable(context: ModelContext) -> [RecordingSession] {
        let sessions = (try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []
        return sessions
            .filter { $0.state != .recording && $0.state != .processing }
            .filter { $0.segments.isEmpty }
            .filter(hasRecoverableAudio)
            .sorted { $0.createdAt > $1.createdAt }
    }

    /// Audio seconds a recovery would send for transcription — summed per
    /// channel, because that is what actually gets billed. A two-channel
    /// one-hour meeting is two hours of audio, and quoting the meeting's
    /// wall-clock length would understate the bill by half.
    static func billableAudioSeconds(_ records: [RecordingSession]) -> Double {
        records.reduce(0) { total, record in
            total + record.audioAssets.reduce(0) { channelTotal, asset in
                let url = SessionPaths.resolve(relativePath: asset.relativePath)
                let size = (try? FileManager.default
                    .attributesOfItem(atPath: url.path)[.size] as? Int) ?? 0
                guard size > minimumAudioBytes else { return channelTotal }
                return channelTotal + max(asset.duration, 0)
            }
        }
    }

    /// Rebuilds transcripts for every recoverable recording, each with the
    /// engine it was recorded for unless `engine` names one. "All" is not a
    /// decision to upload the ones made "on this device".
    /// Returns how many were started.
    @discardableResult
    static func recoverAll(context: ModelContext, ownerName: String,
                           languageHints: [String],
                           engine: TranscriptionEngine? = nil) -> Int {
        var started = 0
        let records = recoverable(context: context)
        if records.contains(where: { usesCloud($0, engine) }) { CloudMonthlyLimit().lift() }
        for record in records {
            record.qualityPassPending = true
            // Asked for, so no waiting out a backoff. But thirty of them don't
            // go ahead of the meeting that ends in the meantime.
            attempts[record.directoryName] = nil
            BacklogHold().allow(record.directoryName)
            if retry(record: record, ownerName: ownerName,
                     languageHints: languageHints, engine: engine) {
                started += 1
            }
        }
        try? context.save()
        return started
    }

    /// Holds an iOS background-task assertion for as long as one final pass is
    /// running. One instance per pass, so concurrent retries don't cancel each
    /// other's assertion. Roughly 30 seconds of runtime — enough for the local
    /// work, never enough for the uploads, which is why they moved to
    /// `BackgroundUploader`.
    @MainActor
    final class BackgroundGrace {
        private var id: UIBackgroundTaskIdentifier = .invalid

        init(name: String = "ARCA final pass", onExpiration: @escaping @MainActor () -> Void = {}) {
            id = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in
                Task { @MainActor in
                    guard let self, self.id != .invalid else { return }
                    self.end()
                    onExpiration()
                }
            }
        }

        /// Idempotent — the expiration handler and the caller both call it.
        func end() {
            guard id != .invalid else { return }
            UIApplication.shared.endBackgroundTask(id)
            id = .invalid
        }
    }

    /// iOS only — a recording that came from the Watch reports its summary
    /// back to the Watch, closing the wrist loop.
    private static func sendToWatchIfWatchMemo(record: RecordingSession, notes: MeetingNotes) {
        guard record.source == .watchMemo else { return }
        let actions = notes.actionItems.prefix(5).map { item in
            item.assigneeName.map { "\(item.text) — \($0)" } ?? item.text
        }
        PhoneWatchSync.shared.sendSummary(
            uid: record.directoryName,
            title: record.title,
            summaryMarkdown: notes.summaryMarkdown,
            actionItems: Array(actions))
    }

    /// macOS only — writes the completed meeting note to the ARCA vault.
    /// Prefers attaching to whatever note the user was taking during the
    /// meeting (matched by time window, no model call) over creating a
    /// separate ARCA-only file, so the two records of one meeting end up in
    /// one place.
    private static func autoExportToObsidianIfEnabled(record: RecordingSession) {
    }

    /// Meetings are where most of what ARCA should remember is said, yet until
    /// now only chats fed long-term memory. Distills the finished summary into
    /// a few durable facts, keeps them locally, and sends them to ARCA Brain.
    /// Best-effort: no key or a failed call just means no memories this time.
    /// A recording of the free engine is told to nobody.
    private static func rememberFromMeeting(record: RecordingSession, notes: MeetingNotes,
                                            engine: TranscriptionEngine) async {
        guard engine == .cloudDiarized else { return }
        // A partial-channel failure or a live-transcript fallback keeps the pass
        // pending, so this session runs again on the next launch — without this
        // guard, the same meeting's memories get re-extracted (and re-inserted,
        // dedup being best-effort model judgment) every retry.
        guard record.note?.memoryExtractedAt == nil else { return }
        guard let key = ArcaCloud.anthropicKey, !key.isEmpty,
              let context = record.modelContext else { return }
        let dir = record.directoryName
        // Built from the note, not the raw transcript — already compact, so
        // this never hits MemoryExtractor's 6000-character truncation the way
        // a two-hour transcript would.
        var text = "Meeting: \(notes.title)\n\(notes.summaryMarkdown)"
        if !notes.decisions.isEmpty {
            text += "\nDecisions:\n- " + notes.decisions.joined(separator: "\n- ")
        }
        if !notes.actionItems.isEmpty {
            text += "\nAction items:\n- " + notes.actionItems.map(\.text).joined(separator: "\n- ")
        }
        let known = MemoryPrompt.knownFactsForDedup(
            (try? context.fetch(FetchDescriptor<MemoryFact>())) ?? [])
        let model = UserDefaults.standard.string(forKey: "chatModel") ?? "claude-sonnet-5"
        // A thrown error (bad key, network down) leaves memoryExtractedAt unset
        // so a later retry tries again; a successful call — even one that
        // extracted nothing new — marks it done so a retryable processing
        // error doesn't re-call the API on every relaunch forever.
        guard let extracted = try? await MemoryExtractor(apiKey: key, model: model)
            .extract(fromConversation: text, knownFacts: known), !Task.isCancelled else { return }
        record.note?.memoryExtractedAt = .now
        guard !extracted.isEmpty else {
            try? context.save()
            return
        }
        for memory in extracted {
            context.insert(MemoryFact(text: memory.text, kind: memory.kind, source: "meeting"))
        }
        try? context.save()
        // docs/ARCA-PEOPLE.md §6 step 4: a fact that names a speaker the user
        // identified (name + email) is filed under that person. The server
        // drops it if that person said no to being remembered.
        let speakerNames = Set(record.segments.compactMap(\.speakerKey))
        let named = ((try? context.fetch(FetchDescriptor<SpeakerRecord>())) ?? [])
            .filter { speakerNames.contains($0.name) }
            .compactMap { r in r.email.map { NamedSpeaker(name: r.name, email: $0) } }
        await BrainClient.remember(extracted.map {
            BrainEntry(text: $0.text, kind: $0.kind, source: "meeting",
                       sourceRef: dir, createdAt: record.createdAt,
                       people: PeopleClient.refs(forFact: $0.text, speakers: named))
        })
        BrainClient.track("meeting_captured")
        DebugTrace.log("meeting memories: \(extracted.count) from \(dir)")
        var done = Set(UserDefaults.standard.stringArray(forKey: extractedKey) ?? [])
        done.insert(dir)
        UserDefaults.standard.set(Array(done), forKey: extractedKey)
    }

    private static var extractedKey: String { "meetingMemoryExtracted.\(AccountStore.currentAccountId())" }

    /// Meetings that predate meeting→memory extraction, or that arrived over
    /// the relay (which carries no memories), are distilled a few per
    /// heartbeat until every summarized meeting has been read once. This is
    /// why a fresh account with 160 synced sessions showed "기억 0개".
    static func backfillMemoriesIfNeeded(context: ModelContext, batch: Int = 4) async {
        guard ArcaCloud.anthropicKey?.isEmpty == false else { return }
        var done = Set(UserDefaults.standard.stringArray(forKey: extractedKey) ?? [])
        let descriptor = FetchDescriptor<RecordingSession>(sortBy: [SortDescriptor(\.createdAt, order: .reverse)])
        let pending = ((try? context.fetch(descriptor)) ?? []).filter {
            !done.contains($0.directoryName) && $0.note?.summaryMarkdown?.isEmpty == false
        }
        guard !pending.isEmpty else { return }
        for record in pending.prefix(batch) {
            guard let note = record.note, let summary = note.summaryMarkdown else { continue }
            let notes = MeetingNotes(
                title: record.title, summaryMarkdown: summary,
                decisions: MeetingNoteMarkdown.decodeDecisions(from: note.decisionsJSON),
                actionItems: MeetingNoteMarkdown.decodeActionItems(from: note.actionItemsJSON)
                    .map { MeetingNotes.ActionItem(text: $0) })
            await rememberFromMeeting(record: record, notes: notes, engine: plan(for: record).engine)
            done.insert(record.directoryName)
            UserDefaults.standard.set(Array(done), forKey: extractedKey)
        }
        DebugTrace.log("memory backfill: \(min(batch, pending.count)) meetings, \(max(0, pending.count - batch)) left")
    }
}
