#if os(iOS)
import AVFoundation
import Foundation
import NaturalLanguage
import Speech
import ArcaVoiceKit

/// Voice conversation with ARCA: tap to talk (Apple Speech recognition), release →
/// the text goes through the normal chat brain, and ARCA speaks the reply.
/// Separate from Record — this is a quick back-and-forth, not a session.
@MainActor
@Observable
final class VoiceTalk: NSObject {
    /// Active from the first attempt until completion, including a pending retry.
    var isListening: Bool { turn.activeAttempt != nil }
    private(set) var isSpeaking = false
    private(set) var liveTranscript = ""
    /// A real permission problem — the only failure that gets the Settings alert.
    var permissionProblem: String?
    /// Anything else worth a word: one short line, no Settings button.
    var notice: String?
    /// Recognition ended on its own (pause after speaking, server time limit)
    /// with words in hand — the chat sends them instead of dropping them.
    var onAutoFinish: ((String) -> Void)?

    private let engine = AVAudioEngine()
    private var recognizer: SFSpeechRecognizer?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private let synthesizer = AVSpeechSynthesizer()
    private var turn = VoiceListeningTurn()

    #if DEBUG && targetEnvironment(simulator)
    static let scriptedDelay: Duration? = {
        guard SidebarFixtureMode.isActive else { return nil }
        let seconds = UserDefaults.standard.integer(forKey: "arcaVoiceFixture")
        return seconds > 0 ? .seconds(seconds) : nil
    }()
    static let scriptedWords = "Scripted voice result"
    private(set) var scriptedSpokenText = ""
    private(set) var scriptedSpeechCount = 0
    #endif

    override init() {
        super.init()
        synthesizer.delegate = self
    }

    /// The system answers on a background queue. A closure written inside this
    /// @MainActor class inherits its isolation, and Swift 6 traps the moment
    /// the callback runs off the main thread — the first tap on the mic (or a
    /// hold on the home face) crashed the app. Nonisolated, it's just a value.
    nonisolated private static func speechAuthorization() async -> SFSpeechRecognizerAuthorizationStatus {
        await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { continuation.resume(returning: $0) }
        }
    }

    /// Same trap, audio thread: the tap runs on the render thread and the
    /// recognizer calls back on its own queue, so neither closure may be born
    /// inside this @MainActor class.
    nonisolated private static func feed(_ input: AVAudioInputNode, format: AVAudioFormat,
                                         into request: SFSpeechAudioBufferRecognitionRequest) {
        nonisolated(unsafe) let request = request
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
            request.append(buffer)
        }
    }

    nonisolated private static func recognize(
        _ recognizer: SFSpeechRecognizer, _ request: SFSpeechAudioBufferRecognitionRequest,
        update: @escaping @Sendable (String?, Bool, SpeechErrorKind?) -> Void
    ) -> SFSpeechRecognitionTask {
        recognizer.recognitionTask(with: request) { result, error in
            var kind: SpeechErrorKind?
            if let error {
                let ns = error as NSError
                kind = SpeechErrorKind.classify(ns)
                DebugTrace.log("voice: recognizer ended — \(ns.domain) \(ns.code) \(kind.map { "\($0)" } ?? "") \(ns.localizedDescription)")
            }
            update(result?.bestTranscription.formattedString, error != nil || (result?.isFinal ?? false), kind)
        }
    }

    /// Starts listening; live text lands in `liveTranscript`.
    func startListening() async {
        guard let attempt = turn.start() else { return }
        permissionProblem = nil
        notice = nil
        liveTranscript = ""
        #if DEBUG && targetEnvironment(simulator)
        if let delay = Self.scriptedDelay {
            Task { [weak self] in
                try await Task.sleep(for: delay)
                guard let self, self.turn.activeAttempt == attempt else { return }
                self.liveTranscript = Self.scriptedWords
                await self.finish(attempt: attempt, failure: nil)
            }
            return
        }
        #endif
        await begin(attempt: attempt, forceServer: false)
    }

    private func begin(attempt: Int, forceServer: Bool) async {
        guard turn.activeAttempt == attempt else { return }
        var started = false
        defer {
            // A stop/new turn while an OS permission prompt was open wins.
            if !started, turn.activeAttempt == attempt { turn.stop() }
        }
        guard !Task.isCancelled else { return }
        DebugTrace.log("voice: start (recordingClaimed=\(AudioSessionArbiter.isRecordingClaimed))")
        // There is one AVAudioSession per process. Claiming it here
        // reconfigures the session under the recording's live AVAudioEngine,
        // which stops the tap — the meeting keeps "recording" with no audio
        // reaching disk. A recording in progress wins.
        guard !AudioSessionArbiter.isRecordingClaimed else {
            notice = L("녹음을 멈추면 음성 대화를 쓸 수 있어요.",
                       "Stop recording to use voice chat.")
            return
        }
        let speechStatus = await Self.speechAuthorization()
        guard !Task.isCancelled, turn.activeAttempt == attempt else { return }
        DebugTrace.log("voice: speech auth \(speechStatus.rawValue)")
        guard speechStatus == .authorized else {
            permissionProblem = L("설정에서 음성 인식을 켜면 말로 대화할 수 있어요.",
                                  "Turn on Speech Recognition in Settings to talk by voice.")
            return
        }
        let recordingAllowed = await AVAudioApplication.requestRecordPermission()
        guard !Task.isCancelled, turn.activeAttempt == attempt else { return }
        guard recordingAllowed else {
            permissionProblem = L("설정에서 마이크를 켜면 말로 대화할 수 있어요.",
                                  "Turn on the microphone in Settings to talk by voice.")
            return
        }

        guard !AudioSessionArbiter.isRecordingClaimed else {
            notice = L("녹음을 멈추면 음성 대화를 쓸 수 있어요.",
                       "Stop recording to use voice chat.")
            return
        }
        stopSpeaking()
        // The language recordings turned out to be in, not the phone's. A
        // locale the recognizer can't do (nil, or not available right now)
        // falls back to Korean, then English, instead of failing.
        let candidates = [TranscriptionPrefs.liveLocale, Locale(identifier: "ko-KR"), Locale(identifier: "en-US")]
        recognizer = candidates.lazy.compactMap { SFSpeechRecognizer(locale: $0) }.first { $0.isAvailable }
        DebugTrace.log("voice: recognizer \(recognizer?.locale.identifier ?? "nil") onDevice=\(recognizer?.supportsOnDeviceRecognition ?? false)")
        guard let recognizer else {
            notice = L("음성 인식을 시작하지 못했어요. 잠시 후 다시 눌러주세요.",
                       "Couldn't start speech recognition. Try again in a moment.")
            return
        }

        // A tap left behind by a session that died before `engine.start()`
        // makes the next `installTap` throw — always clear the bus first.
        engine.inputNode.removeTap(onBus: 0)
        do {
            let session = AVAudioSession.sharedInstance()
            // `.measurement` switches off the mic's automatic gain: quiet
            // speech arrived as near-silence and ended in 1110 "no speech".
            try session.setCategory(.playAndRecord, mode: .default,
                                    options: [.duckOthers, .defaultToSpeaker])
            try session.setActive(true, options: .notifyOthersOnDeactivation)

            let request = SFSpeechAudioBufferRecognitionRequest()
            request.shouldReportPartialResults = true
            // On-device when the phone has the model: no network, no Siri
            // server round trip, and none of its 1101/1107 drops.
            request.requiresOnDeviceRecognition = recognizer.supportsOnDeviceRecognition && !forceServer
            self.request = request

            let input = engine.inputNode
            let format = input.outputFormat(forBus: 0)
            guard format.sampleRate > 0, format.channelCount > 0 else {
                throw NSError(domain: "ArcaVoice", code: 1, userInfo: [NSLocalizedDescriptionKey: "no input route"])
            }
            Self.feed(input, format: format, into: request)
            engine.prepare()
            try engine.start()
            started = true
            DebugTrace.log("voice: listening (onDevice=\(request.requiresOnDeviceRecognition))")

            task = Self.recognize(recognizer, request) { [weak self] text, ended, failure in
                Task { @MainActor in
                    guard let self, self.turn.activeAttempt == attempt else { return }
                    if let text { self.liveTranscript = text }
                    guard ended else { return }
                    await self.finish(attempt: attempt, failure: failure)
                }
            }
        } catch {
            let ns = error as NSError
            DebugTrace.log("voice: start failed — \(ns.domain) \(ns.code) \(ns.localizedDescription)")
            teardownAudio()
            notice = L("마이크를 열지 못했어요. 다시 눌러주세요.", "Couldn't open the microphone. Tap to try again.")
        }
    }

    /// The recognizer ended this session by itself (we didn't call stop).
    private func finish(attempt: Int, failure: SpeechErrorKind?) async {
        let heard = liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
        let retry: Int?
        if heard.isEmpty, failure == .transient || failure == .onDeviceUnavailable {
            retry = turn.retry(attempt)
        } else {
            retry = nil
        }
        if retry == nil { turn.stop() }
        teardownAudio()
        liveTranscript = ""
        if !heard.isEmpty {
            onAutoFinish?(heard)
            return
        }
        if let retry {
            DebugTrace.log("voice: retrying once")
            do {
                try await Task.sleep(for: .milliseconds(300))
                await begin(attempt: retry, forceServer: failure == .onDeviceUnavailable)
            } catch {
                if turn.activeAttempt == retry { turn.stop() }
            }
            return
        }
        switch failure {
        case nil, .silent?:
            return
        case .transient?, .onDeviceUnavailable?:
            notice = L("음성 인식이 끊겼어요. 다시 눌러주세요.",
                       "Speech recognition dropped. Tap the mic again.")
        case .permission?:
            permissionProblem = L("설정 › 일반 › 키보드에서 받아쓰기를 켜면 말로 대화할 수 있어요.",
                                  "Turn on Dictation in Settings › General › Keyboard to talk by voice.")
        case .other?:
            notice = L("음성 인식이 멈췄어요. 다시 눌러주세요.", "Listening stopped. Tap the mic again.")
        }
    }

    /// Stops listening and returns whatever was heard. Also cancels any pending restart.
    @discardableResult
    func stopListening() -> String {
        turn.stop()
        request?.endAudio()
        teardownAudio()
        let text = liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
        liveTranscript = ""
        return text
    }

    private func teardownAudio() {
        if engine.isRunning { engine.stop() }
        if request != nil { engine.inputNode.removeTap(onBus: 0) }
        task?.cancel()
        task = nil
        request = nil
    }

    // MARK: - Speaking

    /// Reads a reply aloud (markdown chrome stripped for the ear).
    func speak(_ text: String) {
        #if DEBUG && targetEnvironment(simulator)
        if Self.scriptedDelay != nil {
            scriptedSpokenText = text
            scriptedSpeechCount += 1
            return
        }
        #endif
        let clean = text
            .replacingOccurrences(of: #"[*_#`>\[\]()-]"#, with: "", options: .regularExpression)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else { return }
        stopSpeaking()
        // Switching to `.playback` mid-recording deactivates the recording's
        // input route. The recording's own `.playAndRecord` + `.defaultToSpeaker`
        // session already plays out loud, so speak on top of it and leave the
        // category alone.
        if !AudioSessionArbiter.isRecordingClaimed {
            try? AVAudioSession.sharedInstance().setCategory(.playback, options: [.duckOthers])
            try? AVAudioSession.sharedInstance().setActive(true)
        }
        let utterance = AVSpeechUtterance(string: String(clean.prefix(600)))
        utterance.voice = Self.voice(for: clean)
        utterance.rate = 0.5
        isSpeaking = true
        synthesizer.speak(utterance)
    }

    /// Speak in the reply's own language — ARCA answers in Korean as often as
    /// English, and Hangul through an English voice is noise, not speech.
    private static func voice(for text: String) -> AVSpeechSynthesisVoice? {
        let code = NLLanguageRecognizer.dominantLanguage(for: text)?.rawValue ?? "en"
        let candidates = AVSpeechSynthesisVoice.speechVoices()
            .filter { $0.language.hasPrefix(code) }
        return candidates.first { $0.quality == .premium }
            ?? candidates.first { $0.quality == .enhanced }
            ?? candidates.first
            ?? AVSpeechSynthesisVoice(language: "en-US")
    }

    func stopSpeaking() {
        if synthesizer.isSpeaking {
            synthesizer.stopSpeaking(at: .immediate)
        }
        isSpeaking = false
    }
}

extension VoiceTalk: AVSpeechSynthesizerDelegate {
    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer,
                                       didFinish utterance: AVSpeechUtterance) {
        Task { @MainActor in self.isSpeaking = false }
    }
    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer,
                                       didCancel utterance: AVSpeechUtterance) {
        Task { @MainActor in self.isSpeaking = false }
    }
}
#endif
