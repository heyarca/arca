import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// Process-wide services. The recording coordinator lives here (not in a view)
/// because on macOS the notch agent must drive recordings with no window open.
@MainActor
@Observable
final class AppServices {
    static let shared = AppServices()

    let coordinator = RecordingCoordinator()
    private(set) var container: ModelContainer?
    /// Set by ambient surfaces (notch/island) to ask the main UI to open a session.
    var sessionToOpen: RecordingSession?
    /// Deep-link/App-Intent routing: "talk" | "record" | "chat" — consumed by RootView.
    var pendingRoute: String?
    /// A voice turn asked for before the Chat tab exists (hold on the home
    /// face, Action Button). The tab consumes it when it appears — a
    /// notification posted into a tab that hasn't mounted yet is just lost.
    var voiceTurnRequested = false
    /// Startup/config warning shown once by RootView instead of crashing.
    var startupNotice: String?

    #if os(macOS)
    let meetingDetector = MeetingDetector()
    let notch = NotchAgent()
    let zone = ZoneEngine()
    let dayLog = DayLogEngine()
    @ObservationIgnored private var notchWindow: NotchWindowController?
    @ObservationIgnored private var floating: FloatingCompanionController?
    @ObservationIgnored private var screenshotWatcher: ScreenshotWatcher?
    @ObservationIgnored private let hotkeyMonitor = HotkeyMonitor()
    @ObservationIgnored private var zoneReportWindow: NSWindow?
    @ObservationIgnored private var participantPrepWindow: NSWindow?
    #endif
    /// Shared by the pre-recording sheet on both platforms.
    let participantPrep = ParticipantPrep()

    var mainContext: ModelContext? { container?.mainContext }

    var ownerName: String {
        AccountDefaults.string("ownerName") ?? UserDefaults.standard.string(forKey: "ownerName") ?? "Me"
    }

    /// The name ARCA addresses the user by. Lives here rather than in a
    /// Mac-only view model so both apps greet them identically.
    /// "민성님" when a name is set; empty when it isn't — greetings then drop
    /// the name rather than address a stranger by a placeholder.
    var ownerDisplayName: String {
        let trimmed = ownerName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !["Me", "나", "You"].contains(trimmed) else { return "" }
        return trimmed.hasSuffix("님") ? trimmed : "\(trimmed)님"
    }

    func configure(container: ModelContainer) {
        self.container = container
        Analytics.start()
        // Was only wired under `#if os(macOS)` below, so every CaptureTrace.log
        // call in the recording/mic path (permission, format, interruption,
        // recovery — the exact detail needed to diagnose a start failure) was a
        // silent no-op on iOS. Wire it here, unconditionally, before anything
        // can record.
        DebugTrace.install()
        CaptureTrace.sink = { message in DebugTrace.log("capture: \(message)") }
        RelaySync.shared.configure(container: container)
        TaskEngine.shared.configureDesk(context: container.mainContext)
        // Passive launch restores existing credentials. Device proof and
        // Cloud enrollment are obtained only from an explicit setup action.
        Task {
            Analytics.identify()
            BrainClient.track("app_open")
            ArcaCloudAccount.publishStoredTokenForConnect()
            await PeopleClient.flushPendingSpeakerLinks()
            #if DEBUG
            MeetingDelegation.seedIfRequested(context: container.mainContext)
            ActionPlanRunner.seedIfRequested(context: container.mainContext)
            // `-arcaVoiceAsk "<text>"`: run the Arca에게 말하기 shortcut's own
            // function end to end and write what it would say to
            // Documents/voice-ask.txt (simulator checks against the real backend).
            if let text = UserDefaults.standard.string(forKey: "arcaVoiceAsk"), !text.isEmpty {
                let started = Date()
                let reply = await ChatSession.askByVoice(text)
                let line = String(format: "%.1fs\t%@\n", Date().timeIntervalSince(started), reply)
                let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
                    .appendingPathComponent("voice-ask.txt")
                let old = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
                try? (old + line).write(to: url, atomically: true, encoding: .utf8)
            }
            #endif
        }
        // Body + focus tracking. Starts read-only and battery-free: on iOS it
        // queries what the Watch already wrote to Apple Health, on macOS it only
        // profiles the app-switch timeline. It never prompts for Health access
        // on its own — that's asked for in Settings, or during onboarding.
        if !ArcaEdition.isBeta { VitalsEngine.shared.configure() }
        // Opt-in and off by default, so this only ever re-arms an alarm the user
        // asked for. It also self-disables if the notification prompt is denied.
        Task { await MorningNotifier.reschedule() }
        // Both platforms: a recording whose cloud pass didn't land keeps its
        // on-device transcript and gets retried when the network returns. This
        // used to be a Mac-only, launch-only sweep, so a phone recording that
        // failed to upload stayed un-summarized until the app was force-quit.
        PassRetryScheduler.shared.start(
            container: container,
            ownerName: { [weak self] in self?.ownerName ?? "Me" },
            languageHints: { TranscriptionPrefs.languageHints })

        #if os(iOS)
        // Island buttons: LiveActivityIntents run in this process, and the
        // intent awaits the whole stop so iOS keeps us alive until the mic is
        // released and the Live Activity is gone. A stop button only stops.
        RecordingIntentBridge.handler = { [weak self] command in
            guard let self else { return true }
            return await self.handleIntent(command)
        }
        NotificationCenter.default.addObserver(
            forName: .arcaRecordingCommand, object: nil, queue: .main
        ) { [weak self] note in
            let stop = (note.userInfo?["command"] as? String) == "stop"
            Task { @MainActor in
                if stop { self?.stopRecording() } else { self?.startRecording() }
            }
        }

        // Healing a failed quality pass used to be macOS-only, so on iPhone a
        // pass that died (dead key, network drop, backgrounded upload) stayed
        // dead forever while the audio sat on disk. Retry at launch and again
        // whenever the app comes forward — the phone is rarely relaunched, and
        // returning to it is the natural moment to finish what was interrupted.
        Task { @MainActor in
            self.recoverOrphanedRecordings()
            // After the resume above: a recording face left by a previous run
            // (killed, crashed, or ended by iOS but still on the Lock Screen)
            // goes now, unless that recording really resumed.
            RecordingActivityController.shared.reconcile()
            self.retryFailedFinalPasses()
        }
        NotificationCenter.default.addObserver(
            forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                guard let self else { return }
                self.retryFailedFinalPasses()
                PassRetryScheduler.shared.appBecameActive()
            }
        }
        Task { @MainActor in await self.backfillDetailedSummaries() }
        #endif
        #if os(macOS)
        zone.configure(container: container)
        dayLog.configure(container: container)
        #endif

        #if os(macOS)
        // Window + watchers after the run loop is up (NSApp must be ready).
        Task { @MainActor in
            if ProcessInfo.processInfo.environment["ARCA_NO_NOTCH"] == nil {
                self.notchWindow = NotchWindowController(
                    agent: self.notch, coordinator: self.coordinator, container: container)
            }
            // The free-floating ARCA: on by default, hideable from its menu or Settings.
            if UserDefaults.standard.object(forKey: FloatingCompanionController.enabledKey) as? Bool ?? true {
                self.floating = FloatingCompanionController(services: self)
            }
            self.watchZoneReport()
            TaskEngine.shared.retryFailedClassifications(context: container.mainContext)
            self.recoverOrphanedRecordings()
            self.retryFailedFinalPasses()
            Task { @MainActor in await self.backfillDetailedSummaries() }

            self.meetingDetector.onDetect = { [weak self] meeting in
                self?.notch.offerMeeting(label: meeting.label)
            }
            self.meetingDetector.start { [weak self] in
                (self?.coordinator.phase ?? .idle) != .idle
            }

            self.screenshotWatcher = ScreenshotWatcher { [weak self] url in
                self?.notch.offerScreenshot(url)
            }
            self.screenshotWatcher?.start()

            // Global hotkey (default: right-⌘ double-tap) → capture screen + chat.
            self.hotkeyMonitor.onTrigger = { [weak self] in
                self?.notch.captureAndChat()
            }
            self.hotkeyMonitor.start()

            if let startupNotice = self.startupNotice {
                self.notch.showNotice(startupNotice, seconds: 10)
            } else if !EngineFactory.hasSummarizerKey {
                self.notch.showNotice("Add an Anthropic or OpenAI key in Settings to get summaries and tasks.", seconds: 8)
            }

            // Bring-up hook: ARCA_SELFTEST_IMAGE=<path> runs the screenshot→plan
            // flow once at launch, no click needed. Deterministic verification.
            if let path = ProcessInfo.processInfo.environment["ARCA_SELFTEST_IMAGE"] {
                self.notch.acceptScreenshot(URL(fileURLWithPath: path))
            }
            if let path = ProcessInfo.processInfo.environment["ARCA_SELFTEST_CHAT"],
               let data = try? Data(contentsOf: URL(fileURLWithPath: path)) {
                self.notch.startChat(withImage: data)
            }
            if ProcessInfo.processInfo.environment["ARCA_NETTEST"] != nil {
                Task { await Self.networkSelfTest() }
            }
            // Headless repair: ARCA_RECOVER=free|paid rebuilds every transcript
            // whose audio survived. Same code path as the library button, just
            // reachable without a click so a recovery can be run and watched
            // from a terminal.
            if let mode = ProcessInfo.processInfo.environment["ARCA_RECOVER"] {
                self.runHeadlessRecovery(mode: mode, container: container)
            }
            if ProcessInfo.processInfo.environment["ARCA_SELFTEST_DASHBOARD"] != nil {
                self.notch.hoverOpen()
            }
            if ProcessInfo.processInfo.environment["ARCA_SELFTEST_ZONEREPORT"] != nil {
                self.zone.seedDemoReport()
            }
        }
        #endif
    }

    #if os(macOS)
    // MARK: - Pre-recording participants

    /// Asks who's in the meeting, then starts recording.
    ///
    /// Its own window rather than something in the notch panel: that panel is a
    /// `.nonactivatingPanel` so it never steals focus from the meeting the user
    /// is joining — which also means a text field inside it would never get key
    /// focus, and this screen is mostly a text field.
    func presentParticipantPrep(meetingApp: String?, label: String?) {
        participantPrep.reset()
        let start: @MainActor () -> Void = { [weak self] in
            guard let self else { return }
            let planned = self.participantPrep.participants
            self.participantPrepWindow?.close()
            self.startRecording(meetingApp: meetingApp, participants: planned)
        }
        let cancel: @MainActor () -> Void = { [weak self] in
            self?.participantPrepWindow?.close()
        }

        let view = ParticipantPrepView(
            prep: participantPrep, meetingLabel: label, meetingApp: meetingApp,
            ownerName: ownerName, onStart: start, onCancel: cancel)
        let window = NSWindow(contentViewController: NSHostingController(rootView: view))
        window.title = L("참석자", "Participants")
        window.styleMask = [.titled, .closable, .fullSizeContentView]
        window.titlebarAppearsTransparent = true
        window.isReleasedWhenClosed = false
        window.level = .floating
        NotificationCenter.default.addObserver(
            forName: NSWindow.willCloseNotification, object: window, queue: .main
        ) { [weak self] _ in
            Task { @MainActor in self?.participantPrepWindow = nil }
        }
        participantPrepWindow = window
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    // MARK: - Headless recovery

    /// Rebuilds missing transcripts and reports progress to the trace log.
    ///
    /// Exists so a repair can be driven from a terminal and watched to
    /// completion — a rebuild of hours of audio is not something to start from a
    /// button and hope about, and the local engine gives no network activity to
    /// watch for.
    private func runHeadlessRecovery(mode: String, container: ModelContainer) {
        let engine: TranscriptionEngine = mode.lowercased() == "paid" ? .cloudDiarized : .localFree
        let context = container.mainContext
        let targets = FinalPassRunner.recoverable(context: context)
        let minutes = Int(FinalPassRunner.billableAudioSeconds(targets) / 60)
        DebugTrace.log("recover: engine=\(engine.rawValue) sessions=\(targets.count) audio=\(minutes)min")
        for record in targets {
            DebugTrace.log("recover: queued \(record.directoryName.prefix(8)) \(Int(record.duration))s \(record.title)")
        }
        let started = FinalPassRunner.recoverAll(
            context: context, ownerName: ownerName,
            languageHints: TranscriptionPrefs.languageHints, engine: engine)
        DebugTrace.log("recover: started \(started)")

        // Poll rather than await: each rebuild is its own detached task, and the
        // point of this hook is a log line per completion.
        Task { @MainActor in
            var remaining = started
            while remaining > 0 {
                try? await Task.sleep(for: .seconds(10))
                let left = FinalPassRunner.recoverable(context: context)
                if left.count != remaining {
                    let done = targets.filter { !left.contains($0) }
                    for record in done {
                        DebugTrace.log("recover: DONE \(record.directoryName.prefix(8)) segments=\(record.segments.count) title=\(record.title)")
                    }
                    remaining = left.count
                    DebugTrace.log("recover: remaining \(remaining)")
                }
            }
            DebugTrace.log("recover: ALL DONE")
        }
    }

    // MARK: - ZONE report window

    /// Presents/dismisses the end-of-ZONE report window off `zone.showReport`.
    /// The notch has no SwiftUI presentation context, so the report gets its
    /// own window. Re-arms itself: Observation's onChange fires only once.
    private func watchZoneReport() {
        withObservationTracking {
            _ = zone.showReport
        } onChange: { [weak self] in
            Task { @MainActor in
                guard let self else { return }
                if self.zone.showReport {
                    self.presentZoneReport()
                } else {
                    self.zoneReportWindow?.close()
                }
                self.watchZoneReport()
            }
        }
    }

    private func presentZoneReport() {
        if zoneReportWindow == nil {
            let hosting = NSHostingController(rootView: ZoneReportView(zone: zone))
            let window = NSWindow(contentViewController: hosting)
            window.title = "ZONE Report"
            window.styleMask = [.titled, .closable, .fullSizeContentView]
            window.titlebarAppearsTransparent = true
            window.isReleasedWhenClosed = false
            NotificationCenter.default.addObserver(
                forName: NSWindow.willCloseNotification, object: window, queue: .main
            ) { [weak self] _ in
                Task { @MainActor in
                    self?.zoneReportWindow = nil
                    self?.zone.showReport = false
                }
            }
            zoneReportWindow = window
        }
        zoneReportWindow?.center()
        zoneReportWindow?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    /// Isolates whether the app can do outbound network at all, GET vs large POST.
    static func networkSelfTest() async {
        func hit(_ label: String, _ request: URLRequest) async {
            DebugTrace.log("nettest \(label): start")
            do {
                let (data, response) = try await URLSession.shared.data(for: request)
                let code = (response as? HTTPURLResponse)?.statusCode ?? -1
                DebugTrace.log("nettest \(label): OK \(code), \(data.count) bytes")
            } catch {
                DebugTrace.log("nettest \(label): ERROR \(error)")
            }
        }
        await hit("GET-example", URLRequest(url: URL(string: "https://example.com")!))

        // Large POST to a neutral echo endpoint: isolates "big body" from "anthropic".
        var bigEcho = URLRequest(url: URL(string: "https://httpbin.org/post")!)
        bigEcho.httpMethod = "POST"
        bigEcho.setValue("application/json", forHTTPHeaderField: "content-type")
        let blob = String(repeating: "A", count: 150_000)
        let bigBody = try? JSONSerialization.data(withJSONObject: ["data": blob])
        DebugTrace.log("nettest POST-big-echo: body=\(bigBody?.count ?? 0)")
        await hit("POST-big-echo-httpBody", { var r = bigEcho; r.httpBody = bigBody; return r }())
        if let bigBody {
            DebugTrace.log("nettest POST-big-echo-upload: start")
            do {
                let (d, resp) = try await URLSession.shared.upload(for: bigEcho, from: bigBody)
                DebugTrace.log("nettest POST-big-echo-upload: OK \((resp as? HTTPURLResponse)?.statusCode ?? -1), \(d.count) bytes")
            } catch {
                DebugTrace.log("nettest POST-big-echo-upload: ERROR \(error)")
            }
        }
        var small = URLRequest(url: ArcaCloud.anthropicMessagesURL)
        small.httpMethod = "POST"
        small.setValue("2023-06-01", forHTTPHeaderField: "anthropic-version")
        small.setValue("application/json", forHTTPHeaderField: "content-type")
        small.setValue(ArcaCloud.anthropicKey ?? "", forHTTPHeaderField: "x-api-key")
        small.httpBody = try? JSONSerialization.data(withJSONObject: [
            "model": "claude-sonnet-5", "max_tokens": 16,
            "messages": [["role": "user", "content": "hi"]],
        ])
        await hit("POST-small-anthropic", small)
    }
    #endif

    /// Adopts recordings the app lost track of — audio on disk with no row, and
    /// rows left in `.recording` by a kill — into the processing queue, so the
    /// retry sweep below can finish them. Runs before the sweep, at launch only:
    /// mid-session there is nothing new to find.
    func recoverOrphanedRecordings() {
        guard let mainContext else { return }
        resumeKilledRecording(context: mainContext)
        let report = OrphanRecovery.run(context: mainContext,
                                        activeDirectoryName: coordinator.activeDirectoryName)
        guard !report.isEmpty else { return }
        DebugTrace.log("orphan recovery: adopted \(report.adopted), revived \(report.revived)")
        #if os(macOS)
        let total = report.adopted + report.revived
        notch.showNotice("멈춘 녹음 \(total)개를 찾아서 다시 정리하는 중이에요", seconds: 8)
        #endif
    }

    /// A recording the user started and never stopped, cut off by a kill
    /// (crash, jetsam, force-quit): pick it straight back up, same session.
    /// Runs before the orphan scan so that scan sees it as active instead of
    /// closing it out.
    // ponytail: 24h ceiling so a phone that sat dead for days doesn't start
    // listening on its own when opened; tune if real recordings run longer.
    private func resumeKilledRecording(context: ModelContext) {
        guard coordinator.phase == .idle,
              let dir = RecordingCoordinator.inProgressDirectory else { return }
        let record = (try? context.fetch(FetchDescriptor<RecordingSession>(
            predicate: #Predicate { $0.directoryName == dir })))?.first
        guard let record, record.state == .recording,
              Date.now.timeIntervalSince(record.updatedAt) < 24 * 3600 else {
            DebugTrace.log("record: not resuming \(dir) — row missing, finished, or older than 24h")
            RecordingCoordinator.inProgressDirectory = nil
            return
        }
        // Flips the coordinator to `.recording` before returning, so the
        // orphan scan right after this skips the row.
        coordinator.resume(record, locale: TranscriptionPrefs.liveLocale)
        reportRecordingState()
    }

    /// Re-runs the quality pass for sessions whose last attempt failed or never
    /// finished. Safe to call repeatedly: a pass already running holds its
    /// session in `FinalPassRunner.inFlight`, so it is not started twice.
    func retryFailedFinalPasses() {
        guard let mainContext else { return }
        FinalPassRunner.retryFailed(context: mainContext,
                                    ownerName: ownerName,
                                    languageHints: TranscriptionPrefs.languageHints)
    }

    /// Key for the one-shot sweep below. Bumping the version re-runs it once.
    private static let detailedSummaryBackfillKey = "didBackfillDetailedSummaryV1"

    /// Re-summarizes every stored meeting once, so notes written under the old
    /// shallow prompt/schema get the detailed treatment without the user having
    /// to open each meeting and ask.
    ///
    /// Runs at most once ever, and the flag is set *before* the sweep starts: a
    /// crash or a force-quit halfway through must not restart it on the next
    /// launch and re-bill the whole library. Anything it misses is still
    /// reachable from 세션 상세 → "다시 요약".
    func backfillDetailedSummaries() async {
        guard let mainContext else { return }
        let defaults = UserDefaults.standard
        guard !defaults.bool(forKey: Self.detailedSummaryBackfillKey) else { return }
        guard let summarizer = EngineFactory.summarizer() else { return }
        defaults.set(true, forKey: Self.detailedSummaryBackfillKey)

        let report = await SessionResummarizer.backfillDetailedSummaries(
            context: mainContext,
            summarizer: summarizer,
            log: { DebugTrace.log($0) })
        #if os(macOS)
        if report.regenerated > 0 {
            notch.showNotice("지난 회의 \(report.regenerated)개를 더 자세하게 다시 요약했어요", seconds: 6)
        }
        #endif
    }

    func startRecording(meetingApp: String? = nil,
                        participants: [MeetingParticipant] = []) {
        Task { @MainActor in
            await startRecordingNow(meetingApp: meetingApp, participants: participants)
        }
    }

    /// Starts a recording and returns once the microphone is open (or the
    /// start failed). False only when a start was attempted and nothing is
    /// recording — an ignored repeat tap is not a failure.
    @discardableResult
    func startRecordingNow(meetingApp: String? = nil,
                           participants: [MeetingParticipant] = []) async -> Bool {
        // One rule for every entry point (island, home face, notch, intents):
        // no second capture while one is opening, none right after a stop.
        guard RecordingControl.decide(.start, phase: coordinator.controlPhase,
                                      lastStopAt: coordinator.lastStopAt) == .start else {
            DebugTrace.log("record: start ignored (\(coordinator.controlPhase))")
            return true
        }
        guard let mainContext else {
            // Without a store the recording could not be persisted at all,
            // and an unpersisted recording is the data loss this whole path
            // exists to prevent. Say so instead of recording into the void.
            coordinator.errorMessage = L(
                "저장 공간을 열지 못해서 녹음을 시작하지 않았어요. 앱을 다시 열어 주세요.",
                "Couldn't open storage, so recording didn't start. Reopen the app.")
            return false
        }
        // Set before `start` — the live transcriber is built inside it and
        // takes the names as expected vocabulary.
        coordinator.plannedParticipants = participants
        await coordinator.start(
            modelContext: mainContext,
            locale: TranscriptionPrefs.liveLocale,
            languageHints: TranscriptionPrefs.languageHints,
            meetingApp: meetingApp)
        reportRecordingState()
        return coordinator.phase != .idle
    }

    #if os(iOS)
    /// Every App Intent lands here (island buttons, Action Button, Control,
    /// Back Tap shortcut). Returns false when the work needs the app in the
    /// foreground — iOS refused the microphone in the background — so the
    /// intent can bring the app forward and run it again there.
    func handleIntent(_ command: ArcaIntentCommand) async -> Bool {
        let foreground = UIApplication.shared.applicationState == .active
        switch command {
        case .stop:
            await stopRecordingNow()
            return true
        case .start:
            return await startRecordingNow()
        case .toggle:
            switch RecordingControl.decide(.toggle, phase: coordinator.controlPhase,
                                           lastStopAt: coordinator.lastStopAt) {
            case .stop:
                await stopRecordingNow()
                return true
            case .start:
                let started = await startRecordingNow()
                if started { RecordingActivityController.shared.announceListening() }
                // In the foreground a failure already shows its alert in the app.
                return started || foreground
            case .stopAfterStart, .cleanUpOnly, .ignore:
                return true
            }
        case .talk:
            if foreground {
                // The app is open: the full voice turn in the Chat tab.
                pendingRoute = "talk"
                return true
            }
            return await IslandTalk.run()
        }
    }
    #endif

    /// Mirrors recording state into the device heartbeat so the other device can
    /// show it. Reads the coordinator rather than assuming, because a start can
    /// fail and a heartbeat claiming "recording" would then be a lie.
    private func reportRecordingState() {
        #if os(macOS)
        let zoneStartedAt = zone.isActive ? zone.startedAt : nil
        #else
        let zoneStartedAt: Date? = nil
        #endif
        DevicePresence.reportActivity(zoneStartedAt: zoneStartedAt,
                                      isRecording: coordinator.phase != .idle)
    }

    #if os(macOS)
    func setFloatingCompanion(enabled: Bool) {
        UserDefaults.standard.set(enabled, forKey: FloatingCompanionController.enabledKey)
        if enabled {
            if floating == nil { floating = FloatingCompanionController(services: self) }
        } else {
            floating?.close()
            floating = nil
        }
    }
    #endif

    func stopRecording() {
        Task { @MainActor in _ = await stopRecordingNow() }
    }

    /// The user's stop, from any button. Returns once the microphone is
    /// released and the Live Activity has ended (bounded by the watchdog).
    @discardableResult
    func stopRecordingNow(openInLibrary: Bool = true) async -> RecordingSession? {
        switch RecordingControl.decide(.stop, phase: coordinator.controlPhase,
                                       lastStopAt: coordinator.lastStopAt) {
        case .stop:
            break
        case .stopAfterStart:
            coordinator.cancelPendingStart()
            #if os(iOS)
            await RecordingActivityController.shared.end()
            #endif
            return nil
        case .cleanUpOnly:
            // Nothing is recording — a stop here means the island is lying.
            // After a kill, the island's stop can launch us before the launch
            // scan resumes the killed recording: the user said stop, so it
            // must not come back. The orphan scan finalizes what was saved.
            if RecordingCoordinator.inProgressDirectory != nil {
                RecordingCoordinator.inProgressDirectory = nil
                DebugTrace.log("record: stop pressed for a killed recording — not resuming it")
                recoverOrphanedRecordings()
            }
            #if os(iOS)
            await RecordingActivityController.shared.end()
            #endif
            return nil
        case .ignore, .start:
            return nil
        }
        guard let mainContext else {
            // No store to save into — still never leave the UI recording.
            coordinator.forceReset()
            return nil
        }
        // Belt-and-braces: if stop somehow wedges past its own timeouts,
        // yank the coordinator back to idle so the timer can't run forever.
        let watchdog = Task { @MainActor [coordinator] in
            try? await Task.sleep(for: .seconds(90))
            if coordinator.phase != .idle { coordinator.forceReset() }
        }
        let saved = await coordinator.stop(modelContext: mainContext, ownerName: ownerName)
        if openInLibrary, let saved { sessionToOpen = saved }
        watchdog.cancel()
        reportRecordingState()
        return saved
    }
}
