import Accelerate
import Foundation
import AVFoundation
import ArcaVoiceCore
import Synchronization
#if os(iOS)
import UIKit
import CallKit
#endif

/// Microphone capture via AVAudioEngine — works on macOS and iOS.
///
/// Self-healing by design. A tap installed once and never touched again is not a
/// recording: a phone call, Siri, a headset unplug, a Bluetooth handoff, or a
/// media-services reset each tear the engine's graph out from under it, and the
/// callback simply stops firing while the UI keeps counting. `MicRecovery`
/// decides when to start again; this class tells it what happens, starts a new
/// engine into the *same* output file when asked, and reports through `onHealth`
/// so the recording surface can stop pretending.
final class MicCapture: @unchecked Sendable {
    private var engine = AVAudioEngine()
    /// The engine before this one. It may still be posting a notice on its own
    /// queue, and letting go of it there can deadlock (`AVAudioEngine.h`).
    private var previousEngine: AVAudioEngine?
    private var writer: ChannelWriter?
    /// What the microphone delivered, even if the disk then refused it.
    private let buffersArrived = Atomic<Int>(0)
    /// Tells the news from the engine that runs now from what a replaced one
    /// still had to say.
    private var startID = 0
    #if os(macOS)
    private var previousDefaultInput: AudioDeviceID?
    #endif

    /// Every engine/tap mutation runs here — interruption notifications arrive
    /// on whatever thread posted them, and two overlapping starts would race.
    private let queue = DispatchQueue(label: "com.thezone.arca.miccapture")
    private var observers: [NSObjectProtocol] = []
    private var onBuffer: ((CapturedBuffer) -> Void)?
    private var onHealth: ((CaptureHealth) -> Void)?
    private var lastReported: CaptureHealth?
    #if os(macOS)
    private var pinnedToBuiltIn = false
    #endif

    /// Only used on `queue`.
    private lazy var recovery = MicRecovery(
        after: { [queue] delay, work in queue.asyncAfter(deadline: .now() + delay, execute: work) },
        engineRunning: { [weak self] in self?.engine.isRunning == true },
        buffersArrived: { [weak self] in self?.buffersArrived.load(ordering: .relaxed) ?? 0 },
        startEngine: { [weak self] in try self?.startNewEngine() },
        report: { [weak self] in self?.report($0) })

    static func requestPermission() async -> Bool {
        await AVAudioApplication.requestRecordPermission()
    }

    func start(directory: URL,
               onBuffer: @escaping (CapturedBuffer) -> Void,
               onHealth: @escaping (CaptureHealth) -> Void = { _ in }) throws {
        self.onBuffer = onBuffer
        self.onHealth = onHealth
        CaptureTrace.log("mic: start — permission granted")
        #if os(iOS)
        AudioSessionArbiter.claimForRecording()
        CaptureTrace.log("mic: session claimed")
        do {
            try activateSession()
            CaptureTrace.log("mic: session activated")
        } catch {
            AudioSessionArbiter.releaseRecording()
            CaptureTrace.log("mic: session activation failed — \(error)")
            throw error
        }
        #endif

        let input = engine.inputNode
        #if os(macOS)
        // A Bluetooth speaker as default input drags the whole system into
        // 16kHz HFP call mode the moment we record (music turns to walkie-
        // talkie) and its far-away mic records garbage. A virtual device
        // (BlackHole, ZoomAudioDevice, Teams Audio) or an aggregate as default
        // input is worse: nothing feeds it, so it records exact digital
        // silence for the whole meeting. In both cases pin the engine's input
        // unit to the built-in mic (system default switch alone gets reverted
        // by macOS's BT preference), then reset so the node's format reflects
        // the real device.
        let transport = Self.defaultInputTransport()
        let inputName = Self.currentDefaultInput().map(Self.deviceName) ?? "?"
        CaptureTrace.log("mic: default input '\(inputName)' transport \(Self.transportLabel(transport))")
        if MicInputPolicy.useBuiltInAtStart(transport: Self.policyTransport(transport), name: inputName,
                                            builtInAvailable: Self.builtInInputDevice() != nil) {
            pinToBuiltIn()
        }
        #endif
        var format = input.outputFormat(forBus: 0)
        #if os(iOS)
        // Right after `setActive(true)` the route is not always settled yet —
        // the hardware format can read 0Hz for a beat, especially on a cold
        // start (first recording after granting mic permission, or right after
        // a route change). macOS's Bluetooth-pin path already knows to give
        // CoreAudio a moment (see `Thread.sleep` above); iOS needs the same
        // grace instead of failing the whole recording on a transient read.
        var settleAttempts = 0
        while format.sampleRate == 0, settleAttempts < 5 {
            settleAttempts += 1
            Thread.sleep(forTimeInterval: 0.05)
            format = input.outputFormat(forBus: 0)
        }
        if settleAttempts > 0 {
            CaptureTrace.log("mic: input format settled after \(settleAttempts) retries")
        }
        #endif
        CaptureTrace.log("mic: input format \(format.sampleRate)Hz x\(format.channelCount)")
        guard format.sampleRate > 0 else {
            CaptureTrace.log("mic: input format never settled — giving up")
            restoreDefaultInputIfNeeded()
            releaseSessionClaim()
            throw CaptureError.formatUnavailable
        }

        do {
            // Created once and reused by every later engine: the file the user is
            // recording into must survive an interruption, not restart. The writer
            // resamples whatever format the hardware comes back with into the file's
            // own format, so a route change mid-recording is not fatal.
            writer = try ChannelWriter(channel: .microphone, directory: directory, sourceFormat: format)
            // On the queue like every later start, so the first sound can't be
            // reported before anything waits for it.
            try queue.sync {
                try startEngine()
                recovery.begin()
            }
        } catch {
            CaptureTrace.log("mic: engine start failed — \(error)")
            restoreDefaultInputIfNeeded()
            releaseSessionClaim()
            throw error
        }
        registerObservers()
        CaptureTrace.log("mic: engine started, waiting for sound")
    }

    // MARK: - Engine lifecycle

    /// Installs the tap against the input's *current* format and starts the
    /// engine. Must only run on `queue`.
    private func startEngine() throws {
        guard let writer else { throw CaptureError.formatUnavailable }
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0 else { throw CaptureError.formatUnavailable }
        startID += 1
        let start = startID
        let watch = SoundWatch()
        let handler = onBuffer
        input.installTap(onBus: 0, bufferSize: 4096, format: format) { [weak self] buffer, _ in
            // A buffer nothing can be made of is as good as none.
            guard let self, let captured = writer.write(buffer) else { return }
            buffersArrived.add(1, ordering: .relaxed)
            handler?(captured)
            if let news = watch.hear(peak: Self.peak(of: buffer),
                                     seconds: Double(buffer.frameLength) / buffer.format.sampleRate,
                                     saved: writer.writeError == nil) {
                queue.async { self.pass(on: news, from: start) }
            }
        }
        engine.prepare()
        try engine.start()
    }

    /// Always a new engine: one that stopped, or that runs without delivering,
    /// has nothing worth keeping, and its input can still be set to a format the
    /// hardware no longer has. Must only run on `queue`.
    private func startNewEngine() throws {
        #if os(iOS)
        try activateSession()
        #endif
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        previousEngine = engine
        engine = AVAudioEngine()
        #if os(macOS)
        if pinnedToBuiltIn { pinToBuiltIn() }
        #endif
        try startEngine()
    }

    // MARK: - What arrives

    /// Runs on the audio thread: one scan per buffer.
    private static func peak(of buffer: AVAudioPCMBuffer) -> Float {
        // What can't be read isn't called silence.
        guard let channels = buffer.floatChannelData, buffer.frameLength > 0 else { return 1 }
        var peak: Float = 0
        for channel in 0..<Int(buffer.format.channelCount) {
            var channelPeak: Float = 0
            vDSP_maxmgv(channels[channel], 1, &channelPeak, vDSP_Length(buffer.frameLength))
            peak = max(peak, channelPeak)
        }
        return peak
    }

    /// Must only run on `queue`.
    private func pass(on news: SoundWatch.News, from start: Int) {
        guard start == startID, recovery.active else { return }
        CaptureTrace.log("mic: \(news)")
        switch news {
        case .sound:
            recovery.soundArrived(.capturing)
        case .notSaved:
            recovery.soundArrived(.interrupted(reason: L(
                "저장 공간이 부족해서 녹음이 저장되지 않고 있어요. 공간을 비우면 이어서 저장해요.",
                "Storage is full, so audio isn't being saved. Free up space to keep recording.")))
        case .zeros:
            handleDeadInput()
        }
    }

    /// First strike: switch to the built-in mic, into the same file. Second
    /// strike (already built-in, still zeros): tell the user and keep recording
    /// — it might be a hardware mute that they can lift.
    private func handleDeadInput() {
        #if os(macOS)
        if MicInputPolicy.onSilence(silentSeconds: SoundWatch.silenceGrace, grace: SoundWatch.silenceGrace,
                                    alreadyBuiltIn: pinnedToBuiltIn,
                                    builtInAvailable: Self.builtInInputDevice() != nil) == .switchToBuiltIn {
            let previousName = Self.currentDefaultInput().map(Self.deviceName) ?? "?"
            CaptureTrace.log("mic: digital silence from '\(previousName)' — switching to built-in")
            report(.interrupted(reason: L(
                "'\(previousName)'에서 소리가 안 들어와서 내장 마이크로 바꿨어요",
                "No sound came from '\(previousName)', so I switched to the built-in microphone")))
            pinnedToBuiltIn = true
            recovery.startNow()
            return
        }
        #endif
        recovery.soundArrived(Self.deadInputHealth)
    }

    static var deadInputHealth: CaptureHealth {
        #if os(iOS)
        .interrupted(reason: L(
            "마이크에서 소리가 들어오지 않아요. 이어폰이나 블루투스 기기가 연결되어 있으면 연결을 끊고, 내장 마이크를 사용해 보세요.",
            "No sound is coming from the microphone. If earphones or a Bluetooth device is connected, disconnect it to try the built-in microphone."))
        #else
        .interrupted(reason: L(
            "마이크에서 소리가 들어오지 않아요. 시스템 설정 › 사운드 › 입력을 확인해주세요.",
            "No sound is coming from the microphone. Check System Settings › Sound › Input."))
        #endif
    }

    #if os(macOS)
    /// Points the engine's input unit at the built-in microphone (and makes it
    /// the system default for the duration, restored on stop).
    private func pinToBuiltIn() {
        guard let builtin = Self.builtInInputDevice() else { return }
        if previousDefaultInput == nil {
            previousDefaultInput = Self.currentDefaultInput()
            if !Self.setDefaultInput(builtin) { previousDefaultInput = nil }
        }
        var deviceID = builtin
        if let unit = engine.inputNode.audioUnit {
            let err = AudioUnitSetProperty(
                unit, kAudioOutputUnitProperty_CurrentDevice,
                kAudioUnitScope_Global, 0,
                &deviceID, UInt32(MemoryLayout<AudioDeviceID>.size))
            CaptureTrace.log("mic: pin input unit to built-in → \(err == noErr ? "ok" : "err \(err)")")
        }
        engine.reset()
        Thread.sleep(forTimeInterval: 0.25) // let CoreAudio settle the switch
        pinnedToBuiltIn = true
    }

    private static func policyTransport(_ transport: UInt32) -> MicInputPolicy.Transport {
        switch transport {
        case kAudioDeviceTransportTypeBuiltIn: return .builtIn
        case kAudioDeviceTransportTypeUSB: return .usb
        case kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE: return .bluetooth
        case kAudioDeviceTransportTypeVirtual: return .virtual
        case kAudioDeviceTransportTypeAggregate: return .aggregate
        default: return .other
        }
    }

    private static func transportLabel(_ transport: UInt32) -> String {
        switch transport {
        case kAudioDeviceTransportTypeBuiltIn: return "built-in"
        case kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE: return "bluetooth"
        case kAudioDeviceTransportTypeVirtual: return "virtual"
        case kAudioDeviceTransportTypeAggregate: return "aggregate"
        case kAudioDeviceTransportTypeUSB: return "usb"
        default: return String(transport)
        }
    }

    private static func deviceName(_ deviceID: AudioDeviceID) -> String {
        AudioObjectID(deviceID).readName()
    }
    #endif

    #if os(iOS)
    /// Claims the shared session for recording. Build 29 failed here with a
    /// bare "Session activation failed" — iOS's description for '!pri' when a
    /// phone call (or another app) holds the mic. Leftovers from TTS / session
    /// playback (`.playback`, `.duckOthers`) are released first; a refusal gets
    /// one retry after a short pause, and only then
    /// surfaces as `CaptureError.sessionUnavailable` with a Korean message.
    private func activateSession() throws {
        let session = AVAudioSession.sharedInstance()
        // `.mixWithOthers` from the start: without it, any app that starts
        // playing audio (a video, a voice note, music) interrupts a non-mixable
        // session and the recording goes quiet until ARCA is opened again.
        // Phone calls still interrupt; the interruption-ended path resumes those.
        let options: AVAudioSession.CategoryOptions = [.defaultToSpeaker, .allowBluetoothHFP, .mixWithOthers]
        if session.category != .playAndRecord {
            // ponytail: '!act' (busy) here is harmless — setCategory below still works.
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
        }
        do {
            try session.setCategory(.playAndRecord, mode: .default, options: options)
            try session.setActive(true)
            return
        } catch {
            CaptureTrace.log("mic: activation refused — \(Self.describe(error)) category=\(session.category.rawValue) otherAudio=\(session.isOtherAudioPlaying) inCall=\(Self.inCall)")
        }
        try? session.setActive(false, options: .notifyOthersOnDeactivation)
        Thread.sleep(forTimeInterval: 0.25)
        do {
            try session.setCategory(.playAndRecord, mode: .default, options: options)
            try session.setActive(true)
            CaptureTrace.log("mic: activated on retry")
        } catch {
            let code = (error as NSError).code
            CaptureTrace.log("mic: activation retry failed — \(Self.describe(error))")
            throw CaptureError.sessionUnavailable(code: code, inCall: Self.inCall)
        }
    }

    private static var inCall: Bool {
        CXCallObserver().calls.contains { !$0.hasEnded }
    }

    /// "NSOSStatusErrorDomain 561017449 '!pri'" — the four-char code is what
    /// Apple's docs and forums index on.
    private static func describe(_ error: Error) -> String {
        let ns = error as NSError
        let bytes = withUnsafeBytes(of: UInt32(truncatingIfNeeded: ns.code).bigEndian) { Array($0) }
        let fourCC = bytes.allSatisfy { $0 >= 32 && $0 < 127 } ? " '\(String(decoding: bytes, as: UTF8.self))'" : ""
        return "\(ns.domain) \(ns.code)\(fourCC)"
    }
    #endif

    private func releaseSessionClaim() {
        #if os(iOS)
        AudioSessionArbiter.releaseRecording()
        #endif
    }

    // MARK: - What happens to the microphone

    private func registerObservers() {
        let center = NotificationCenter.default
        #if os(iOS)
        observers.append(center.addObserver(
            forName: AVAudioSession.interruptionNotification, object: nil, queue: nil
        ) { [weak self] note in
            guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                  let type = AVAudioSession.InterruptionType(rawValue: raw) else { return }
            let cause = note.userInfo?[AVAudioSessionInterruptionReasonKey] as? UInt ?? 0
            let optionsRaw = note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0
            let shouldResume = AVAudioSession.InterruptionOptions(rawValue: optionsRaw)
                .contains(.shouldResume)
            self?.handleInterruption(began: type == .began, cause: cause, shouldResume: shouldResume)
        })
        observers.append(center.addObserver(
            forName: AVAudioSession.routeChangeNotification, object: nil, queue: nil
        ) { [weak self] note in
            let raw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt ?? 0
            let reason = AVAudioSession.RouteChangeReason(rawValue: raw) ?? .unknown
            self?.handleRouteChange(reason)
        })
        observers.append(center.addObserver(
            forName: UIApplication.didBecomeActiveNotification, object: nil, queue: nil
        ) { [weak self] _ in
            self?.tellRecovery { $0.appBecameActive() }
        })
        observers.append(center.addObserver(
            forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: nil
        ) { [weak self] _ in
            // Everything — session, engine, graph — is invalid after this.
            self?.tellRecovery {
                $0.engineLost(reason: L("오디오가 다시 시작돼서 녹음을 다시 연결하고 있어요.",
                                        "The phone's audio restarted. Reconnecting the recording."))
            }
        })
        #endif
        observers.append(center.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: nil, queue: nil
        ) { [weak self] note in
            // The engine stops itself when the hardware format changes; the tap
            // installed against the old format never fires again.
            guard let changed = note.object.map({ ObjectIdentifier($0 as AnyObject) }) else { return }
            self?.handleConfigurationChange(of: changed)
        })
    }

    private func tellRecovery(_ news: @escaping @Sendable (MicRecovery) -> Void) {
        queue.async { [self] in news(recovery) }
    }

    /// Playback and voice chat have engines of their own, which post the same notice.
    private func handleConfigurationChange(of changed: ObjectIdentifier) {
        queue.async { [self] in
            guard changed == ObjectIdentifier(engine) else { return }
            recovery.engineLost(reason: L("오디오 장치가 바뀌어서 녹음을 다시 연결하고 있어요.",
                                          "The audio device changed. Reconnecting the recording."))
        }
    }

    #if os(iOS)
    private func handleInterruption(began: Bool, cause: UInt, shouldResume: Bool) {
        queue.async { [self] in
            guard recovery.active else { return }
            if began {
                CaptureTrace.log("mic: interruption began (reason \(cause))")
                engine.pause()
                recovery.interruptionBegan()
            } else {
                // `.shouldResume` is advisory for playback; a recording always
                // tries, because the cost of not trying is losing the meeting.
                CaptureTrace.log("mic: interruption ended (shouldResume=\(shouldResume))")
                recovery.interruptionEnded()
            }
        }
    }

    private func handleRouteChange(_ reason: AVAudioSession.RouteChangeReason) {
        switch reason {
        case .oldDeviceUnavailable, .newDeviceAvailable, .override,
             .categoryChange, .routeConfigurationChange:
            tellRecovery {
                let inputs = AVAudioSession.sharedInstance().currentRoute.inputs.map(\.portType.rawValue)
                $0.routeChanged("reason \(reason.rawValue), input \(inputs.joined(separator: "+"))")
            }
        default:
            break
        }
    }
    #endif

    private func report(_ health: CaptureHealth) {
        guard lastReported != health else { return }
        lastReported = health
        onHealth?(health)
    }

    private func restoreDefaultInputIfNeeded() {
        #if os(macOS)
        if let previous = previousDefaultInput {
            _ = Self.setDefaultInput(previous)
            previousDefaultInput = nil
            CaptureTrace.log("mic: default input restored")
        }
        #endif
    }

    #if os(macOS)
    private static func currentDefaultInput() -> AudioDeviceID? {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultInputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        var deviceID = AudioDeviceID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject),
                                         &address, 0, nil, &size, &deviceID) == noErr,
              deviceID != kAudioObjectUnknown else { return nil }
        return deviceID
    }

    private static func setDefaultInput(_ deviceID: AudioDeviceID) -> Bool {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultInputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        var device = deviceID
        return AudioObjectSetPropertyData(AudioObjectID(kAudioObjectSystemObject),
                                          &address, 0, nil,
                                          UInt32(MemoryLayout<AudioDeviceID>.size), &device) == noErr
    }

    private static func defaultInputTransport() -> UInt32 {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultInputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        var deviceID = AudioDeviceID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject),
                                         &address, 0, nil, &size, &deviceID) == noErr else { return 0 }
        var transport = UInt32(0)
        var transportAddress = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyTransportType,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        size = UInt32(MemoryLayout<UInt32>.size)
        AudioObjectGetPropertyData(deviceID, &transportAddress, 0, nil, &size, &transport)
        return transport
    }

    private static func builtInInputDevice() -> AudioDeviceID? {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
        var size = UInt32(0)
        guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject),
                                             &address, 0, nil, &size) == noErr else { return nil }
        let count = Int(size) / MemoryLayout<AudioDeviceID>.size
        var devices = [AudioDeviceID](repeating: 0, count: count)
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject),
                                         &address, 0, nil, &size, &devices) == noErr else { return nil }
        for device in devices {
            var transport = UInt32(0)
            var transportAddress = AudioObjectPropertyAddress(
                mSelector: kAudioDevicePropertyTransportType,
                mScope: kAudioObjectPropertyScopeGlobal,
                mElement: kAudioObjectPropertyElementMain)
            var transportSize = UInt32(MemoryLayout<UInt32>.size)
            guard AudioObjectGetPropertyData(device, &transportAddress, 0, nil,
                                             &transportSize, &transport) == noErr,
                  transport == kAudioDeviceTransportTypeBuiltIn else { continue }
            // Must actually have input channels.
            var streamsAddress = AudioObjectPropertyAddress(
                mSelector: kAudioDevicePropertyStreams,
                mScope: kAudioObjectPropertyScopeInput,
                mElement: kAudioObjectPropertyElementMain)
            var streamsSize = UInt32(0)
            guard AudioObjectGetPropertyDataSize(device, &streamsAddress, 0, nil,
                                                 &streamsSize) == noErr, streamsSize > 0 else { continue }
            return device
        }
        return nil
    }
    #endif

    func stop() -> (url: URL, duration: TimeInterval)? {
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
        observers = []
        // On the queue, so a start that is under way ends first and none
        // follows: nothing may write once the file has been handed off.
        queue.sync {
            recovery.stop()
            engine.inputNode.removeTap(onBus: 0)
            engine.stop()
        }
        restoreDefaultInputIfNeeded()
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
        releaseSessionClaim()
        onBuffer = nil
        onHealth = nil
        guard let writer else { return nil }
        writer.close()
        return (writer.fileURL, writer.elapsed)
    }
}

#if DEBUG && targetEnvironment(simulator)
extension MicOnlyCaptureEngine {
    public static var silentInputPreviewHealth: CaptureHealth { MicCapture.deadInputHealth }
}
#endif
