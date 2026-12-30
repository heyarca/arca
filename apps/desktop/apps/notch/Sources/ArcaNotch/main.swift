import AppKit
import Combine
import NotchCore

// arca-notch: launched by the Arca shell, never by hand. The first stdin line is the config with
// the daemon's port and bearer; the helper exits when stdin closes, so it never outlives the app.

setvbuf(stdout, nil, _IOLBF, 0)

func send(_ message: Outbound) {
    FileHandle.standardOutput.write(Data((message.line + "\n").utf8))
}

/// The built-in notched display if there is one, else the screen with the menu bar.
@MainActor func notchScreen() -> NSScreen? {
    NSScreen.screens.first { $0.safeAreaInsets.top > 0 } ?? NSScreen.screens.first
}

@MainActor func geometry(of screen: NSScreen) -> NotchGeometry {
    // Dev only: draw the notched layout on a display without a notch ("185x32").
    if let size = ProcessInfo.processInfo.environment["ARCA_NOTCH_SIMULATE"]?.split(separator: "x").compactMap({ Double($0) }), size.count == 2 {
        let side = (Double(screen.frame.width) - size[0]) / 2
        return NotchGeometry(screenWidth: screen.frame.width, safeTop: size[1], leftWidth: side, rightWidth: side)
    }
    return NotchGeometry(screenWidth: screen.frame.width, safeTop: screen.safeAreaInsets.top,
                  leftWidth: screen.auxiliaryTopLeftArea.map { Double($0.width) }, rightWidth: screen.auxiliaryTopRightArea.map { Double($0.width) })
}

@MainActor final class Helper {
    private var panel: NotchPanel?
    private var poller: Poller?
    private var config: LaunchConfig?
    private var korean = false
    private var color: String?
    private var mainId: String?
    private var talk: TalkOverlay?
    private var art: NSImage?
    private var meeting: MeetingAgent?
    private var askMeetings = true
    private var offerSend = true
    private var offers: OfferAgent?
    private var session: OfferSession = {
        var state = OfferSession()
        let info = CGSessionCopyCurrentDictionary() as? [String: Any]
        state.locked = info?["CGSSessionScreenIsLocked"] as? Bool ?? false
        state.inactive = info?["kCGSSessionOnConsoleKey"] as? Bool == false
        return state
    }()
    private let hotKey = SnapshotHotKey()
    private var recordingWatch: AnyCancellable?

    func handle(_ message: Inbound) {
        switch message {
        case .config(let config) where self.config == nil:
            self.config = config
            korean = config.korean
            color = config.color
            askMeetings = config.askMeetings
            offerSend = config.offerSend
            build()
            send(.ready)
        case .config:
            break
        case .refresh:
            poller?.nudge()
        case .language(let korean):
            self.korean = korean
            panel?.model.copy = Copy(korean: korean)
            talk?.model.copy = Copy(korean: korean)
        case .character(let color):
            self.color = color
            panel?.model.color = color
            art = panel?.model.art ?? art
        case .main(let id):
            mainId = id
            poller?.mainId = id
        case .talk(let phase):
            talk?.phase(phase)
        case .recordAnswered(let failure):
            panel?.model.recordAnswered(failure)
        case .askMeetings(let on):
            askMeetings = on
            meeting?.asking = on
            if !on { panel?.model.meetingPrompt = nil }
        case .offerSend(let on):
            offerSend = on
            offers?.enabled = on
            if !on { offers?.cancel(); offers?.dismiss() }
        #if DEBUG
        case .press(let id):
            // Dev only, for the Studio proof: a control pressed by id, through the call its button makes.
            // Not compiled into release builds, so no message can press a button there.
            if ProcessInfo.processInfo.environment["ARCA_NOTCH_PROOF"] != nil { offers?.press(id) }
        #endif
        case .snapshot(let path, _, true):
            if talk == nil { toggleTalk() }
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) { [weak self] in
                MainActor.assumeIsolated { if self?.talk?.snapshot(to: path) == true { send(.snapshotSaved(path)) } }
            }
        case .snapshot(let path, let expanded, false):
            guard let panel else { return }
            panel.setExpanded(expanded)
            poller?.nudge()
            // Let the read land and the spring settle before drawing.
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) {
                MainActor.assumeIsolated { if panel.snapshot(to: path) { send(.snapshotSaved(path)) } }
            }
        }
    }

    /// (Re)builds the panel for the current notch screen; the geometry is fixed per panel.
    private func build() {
        guard let config, let screen = notchScreen() else { return }
        session.asleep = notchDisplayAsleep(screen.deviceDescription) { CGDisplayIsAsleep($0) != 0 }
        let model = NotchModel(geometry: geometry(of: screen)) { [weak self] message in
            switch message {
            case .startTalk, .stopTalk:
                self?.panel?.collapse()
                self?.toggleTalk()
                return
            case .attach, .record: break
            default: self?.panel?.collapse()
            }
            send(message)
        }
        model.copy = Copy(korean: korean)
        model.color = color
        model.rawArt = NSImage(contentsOfFile: (config.art as NSString).appendingPathComponent("arca-character-body.png"))
        art = model.art
        model.talking = talk != nil
        if let old = panel { model.snap = old.model.snap; model.recent = old.model.recent; old.close() }
        panel = nil
        let next = NotchPanel(model: model, screen: screen)
        let daemon = Daemon(port: config.port, bearer: config.bearer)
        let poller = Poller(daemon: daemon, model: model)
        meeting?.stop()
        let agent = MeetingAgent(daemon: daemon, model: model)
        agent.asking = askMeetings
        model.meeting = agent
        meeting = agent
        agent.start()
        offers?.stop()
        let offering = OfferAgent(daemon: daemon, model: model)
        offering.pending = offers?.pending ?? []
        offering.interrupted = offers?.interrupted
        offering.enabled = offerSend
        offering.visible = { [weak next] in next?.offerVisible == true }
        offering.updateSession(session)
        poller.setAsleep(!session.available)
        offering.inCall = { [weak agent] in agent?.inCall ?? false }
        model.offers = offering
        offers = offering
        hotKey.onPress = { [weak agent] in agent?.snapshotNow() }
        recordingWatch = model.$snap.map { $0.capture?.phase == "recording" }.removeDuplicates()
            .sink { [weak self] on in self?.hotKey.set(on) }
        next.onExpand = { [weak poller] open in if open { poller?.nudge() } }
        model.poller = poller
        poller.mainId = mainId
        self.poller?.stop()
        self.poller = poller
        panel = next
        poller.start()
    }

    /// Opens the Talk overlay (the window starts its voice session) or sends it back into the notch.
    func toggleTalk() {
        if let talk { talk.dismiss(); return }
        guard let screen = notchScreen() else { return }
        let overlay = TalkOverlay(art: art, copy: Copy(korean: korean), screen: screen)
        overlay.onClosed = { [weak self, weak overlay] in
            guard let self, let overlay, self.talk === overlay else { return }
            self.talk = nil
            self.panel?.model.talking = false
            send(.stopTalk)
        }
        talk = overlay
        panel?.model.talking = true
        overlay.show()
        send(.startTalk)
    }

    func screensChanged() {
        if config != nil { build() }
    }

    func update(_ key: WritableKeyPath<OfferSession, Bool>, _ value: Bool) {
        session[keyPath: key] = value
        offers?.updateSession(session)
        poller?.setAsleep(!session.available)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let helper = MainActor.assumeIsolated { Helper() }

let center = NotificationCenter.default
center.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { _ in
    MainActor.assumeIsolated { helper.screensChanged() }
}
let workspace = NSWorkspace.shared.notificationCenter
workspace.addObserver(forName: NSWorkspace.screensDidSleepNotification, object: nil, queue: .main) { _ in
    MainActor.assumeIsolated { helper.update(\.asleep, true) }
}
workspace.addObserver(forName: NSWorkspace.screensDidWakeNotification, object: nil, queue: .main) { _ in
    MainActor.assumeIsolated { helper.update(\.asleep, false) }
}

// A locked screen or a switched-out session is not a place where a send may count down.
DistributedNotificationCenter.default().addObserver(forName: NSNotification.Name("com.apple.screenIsLocked"), object: nil, queue: .main) { _ in
    MainActor.assumeIsolated { helper.update(\.locked, true) }
}
workspace.addObserver(forName: NSWorkspace.sessionDidResignActiveNotification, object: nil, queue: .main) { _ in
    MainActor.assumeIsolated { helper.update(\.inactive, true) }
}

DistributedNotificationCenter.default().addObserver(forName: NSNotification.Name("com.apple.screenIsUnlocked"), object: nil, queue: .main) { _ in
    MainActor.assumeIsolated { helper.update(\.locked, false) }
}
workspace.addObserver(forName: NSWorkspace.sessionDidBecomeActiveNotification, object: nil, queue: .main) { _ in
    MainActor.assumeIsolated { helper.update(\.inactive, false) }
}

Thread.detachNewThread {
    while let line = readLine(strippingNewline: true) {
        guard let message = readInbound(line) else { continue }
        DispatchQueue.main.async { MainActor.assumeIsolated { helper.handle(message) } }
    }
    // The shell closed the pipe (quit, crash, or the setting turned off).
    DispatchQueue.main.async { exit(0) }
}

app.run()
