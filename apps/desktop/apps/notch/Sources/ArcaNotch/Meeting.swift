import AppKit
import AudioToolbox
import Carbon.HIToolbox
import NotchCore
import ScreenCaptureKit

/// Which other processes hold a live microphone input right now (Core Audio's process list, macOS 14+).
/// The same signal the native app used to notice a call starting; it needs no permission.
enum MicActivity {
    static func bundles() -> [String] {
        // Dev only (the Studio proof): the bundle ids in this file hold the microphone, one per line.
        if let file = ProcessInfo.processInfo.environment["ARCA_NOTCH_FAKE_MIC"], !file.isEmpty {
            return ((try? String(contentsOfFile: file, encoding: .utf8)) ?? "").split(separator: "\n").map(String.init)
        }
        var address = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyProcessObjectList,
                                                 mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size) == noErr else { return [] }
        var objects = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &objects) == noErr else { return [] }
        let own = ProcessInfo.processInfo.processIdentifier
        return objects.compactMap { object in
            guard read(object, kAudioProcessPropertyIsRunningInput, UInt32(0)) == 1,
                  read(object, kAudioProcessPropertyPID, pid_t(-1)) != own else { return nil }
            var address = AudioObjectPropertyAddress(mSelector: kAudioProcessPropertyBundleID,
                                                     mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
            var value: Unmanaged<CFString>?
            var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
            guard AudioObjectGetPropertyData(object, &address, 0, nil, &size, &value) == noErr,
                  let bundle = value?.takeRetainedValue() as String?, !bundle.isEmpty else { return nil }
            return bundle
        }
    }

    private static func read<T: BitwiseCopyable>(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector, _ initial: T) -> T? {
        var address = AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var value = initial
        var size = UInt32(MemoryLayout<T>.size)
        return AudioObjectGetPropertyData(object, &address, 0, nil, &size, &value) == noErr ? value : nil
    }
}

/// Asks once per call whether Arca should listen, and while the recording runs keeps snapshots of the
/// meeting's window. Every 3 s it reads who holds the microphone; every 10 s of a live recording it
/// looks at the meeting window and keeps a snapshot when `SnapshotPlan` says so.
@MainActor
final class MeetingAgent {
    private let daemon: Daemon
    private let model: NotchModel
    private var watch = MeetingWatch()
    private var plan = SnapshotPlan()
    private var loop: Task<Void, Never>?
    private var dismiss: Task<Void, Never>?
    private var session: String?
    private var lastCheck = Date.distantPast
    private var busy = false
    /// The call the person said yes to; its window is the one captured.
    private var accepted: String?
    private var calls: [String] = []
    /// A meeting app holds the microphone right now.
    var inCall: Bool { !MeetingWatch.calls(micBundles: MicActivity.bundles()).isEmpty }
    var asking = true

    init(daemon: Daemon, model: NotchModel) {
        self.daemon = daemon
        self.model = model
    }

    func start() {
        loop = Task { [weak self] in
            while !Task.isCancelled {
                await self?.tick()
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }

    func stop() {
        loop?.cancel()
        dismiss?.cancel()
    }

    private func tick() async {
        let now = Date()
        calls = MeetingWatch.calls(micBundles: MicActivity.bundles())
        let capture = model.capture
        if model.meetingPrompt != nil, capture != nil { model.meetingPrompt = nil }
        if let label = watch.scan(calls: calls, now: now, enabled: asking, recording: capture != nil) {
            offer(label)
        }
        // A new recording starts its own snapshot plan; no recording, nothing to capture.
        if capture?.sessionId != session {
            session = capture?.sessionId
            plan = SnapshotPlan()
            model.snapshotDeclined = false
            lastCheck = .distantPast
        }
        guard let capture else {
            accepted = nil
            model.snapshotWindow = false
            model.snapshotting = false
            return
        }
        // The camera mark is on only while snapshots really run: never through a pause.
        if capture.phase != "recording" { model.snapshotting = false }
        let permission = CGPreflightScreenCaptureAccess()
        model.snapshotNeedsPermission = !permission && !model.snapshotDeclined && meetingApp != nil
        if now.timeIntervalSince(lastCheck) >= SnapshotPlan.checkEvery, capture.phase == "recording" {
            lastCheck = now
            await take(manual: false)
        }
    }

    /// The meeting app whose window is captured: the call accepted, else one holding the microphone.
    private var meetingApp: MeetingApp? {
        let label = accepted.flatMap { calls.contains($0) ? $0 : nil } ?? accepted ?? calls.first
        return meetingApps.first { $0.label == label }
    }

    private func offer(_ label: String) {
        model.meetingPrompt = label
        model.pulse += 1
        dismiss?.cancel()
        // Unanswered, it folds away after 25 s: the same as "not this time".
        dismiss = Task { [weak self] in
            try? await Task.sleep(for: .seconds(25))
            guard !Task.isCancelled, self?.model.meetingPrompt == label else { return }
            self?.model.meetingPrompt = nil
        }
    }

    func answer(listen: Bool) {
        guard let label = model.meetingPrompt else { return }
        model.meetingPrompt = nil
        dismiss?.cancel()
        guard listen else { return }
        accepted = label
        // The same path as the Record button: the shell asks for the microphone, the daemon records.
        if model.capture == nil { model.toggleRecording() }
    }

    /// Asks macOS for Screen Recording (the system prompt names Arca, the app that started the helper).
    func allowSnapshots() {
        model.snapshotDeclined = true
        if !CGRequestScreenCaptureAccess() {
            NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")!)
        }
    }

    /// The 📸 button: one snapshot now, whatever the plan says.
    func snapshotNow() {
        Task { [weak self] in
            guard let self else { return }
            if !CGPreflightScreenCaptureAccess() { self.model.snapshotDeclined = false; self.model.snapshotNeedsPermission = true; return }
            let ok = await self.take(manual: true)
            self.model.flashSnapshot(ok)
        }
    }

    @discardableResult
    private func take(manual: Bool) async -> Bool {
        guard !busy, CGPreflightScreenCaptureAccess(), let app = meetingApp else {
            if !CGPreflightScreenCaptureAccess() || meetingApp == nil { model.snapshotting = false; model.snapshotWindow = false }
            return false
        }
        busy = true
        defer { busy = false }
        guard let content = try? await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true) else { return false }
        let infos = content.windows.map {
            WindowInfo(id: $0.windowID, bundle: $0.owningApplication?.bundleIdentifier ?? "", title: $0.title ?? "",
                       width: $0.frame.width, height: $0.frame.height, layer: $0.windowLayer)
        }
        guard let picked = meetingWindow(app, in: infos), let window = content.windows.first(where: { $0.windowID == picked.id }) else {
            model.snapshotWindow = false
            model.snapshotting = false
            return false
        }
        model.snapshotWindow = true
        model.snapshotting = snapshotsLive(capture: model.snap.capture, permission: true, window: true)
        let size = snapshotSize(width: window.frame.width, height: window.frame.height)
        let config = SCStreamConfiguration()
        config.width = size.width
        config.height = size.height
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        guard let image = try? await SCScreenshotManager.captureImage(contentFilter: SCContentFilter(desktopIndependentWindow: window), configuration: config)
        else { return false }
        let thumb = thumbnail(image)
        let now = Date()
        guard plan.wants(thumb: thumb, now: now, manual: manual) else { return false }
        // OCR and encoding off the main thread; the image never leaves this Mac.
        let body = await Task.detached(priority: .utility) { () -> Data? in
            guard let data = jpeg(image) else { return nil }
            return snapshotBody(jpeg: data, text: recognizeText(image))
        }.value
        guard let body, let result = await daemon.call("POST", "/v3/meetings/capture/snapshot", body: body),
              (200..<300).contains(result.status) else { return false }
        plan.took(thumb: thumb, at: now)
        return true
    }
}


/// ⌃⌥S takes a meeting snapshot. A Carbon hot key needs no Accessibility permission; it is
/// registered only while a recording runs, so the keys belong to other apps the rest of the time.
@MainActor
final class SnapshotHotKey {
    private var ref: EventHotKeyRef?
    private var handler: EventHandlerRef?
    var onPress: (() -> Void)?

    func set(_ on: Bool) {
        if on, ref == nil {
            if handler == nil {
                var spec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
                let me = Unmanaged.passUnretained(self).toOpaque()
                InstallEventHandler(GetApplicationEventTarget(), { _, _, data in
                    guard let data else { return noErr }
                    let key = Unmanaged<SnapshotHotKey>.fromOpaque(data).takeUnretainedValue()
                    DispatchQueue.main.async { MainActor.assumeIsolated { key.onPress?() } }
                    return noErr
                }, 1, &spec, me, &handler)
            }
            RegisterEventHotKey(UInt32(kVK_ANSI_S), UInt32(controlKey | optionKey), EventHotKeyID(signature: 0x4152_4341, id: 1),
                                GetApplicationEventTarget(), 0, &ref)
        } else if !on, let ref {
            UnregisterEventHotKey(ref)
            self.ref = nil
        }
    }
}
