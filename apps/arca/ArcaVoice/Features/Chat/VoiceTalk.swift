#if os(iOS)
import AVFoundation
import Foundation
import NaturalLanguage
import Speech
import ArcaVoiceKit

/// Voice conversation with ARCA: tap to talk (live on-device STT), release →
/// the text goes through the normal chat brain, and ARCA speaks the reply.
/// Separate from Record — this is a quick back-and-forth, not a session.
@MainActor
@Observable
final class VoiceTalk: NSObject {
    private(set) var isListening = false
    private(set) var isSpeaking = false
    private(set) var liveTranscript = ""
    /// A real permission problem — the only failure that gets the Settings alert.
    var permissionProblem: String?
    /// Anything else worth a word: one short line, no Settings button.
    var notice: String?
    /// While on, assistant replies are spoken aloud.
    var voiceRepliesOn = false
    /// Recognition ended on its own (pause after speaking, server time limit)
    /// with words in hand — the chat sends them instead of dropping them.
    var onAutoFinish: ((String) -> Void)?

    private let engine = AVAudioEngine()
    private var recognizer: SFSpeechRecognizer?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private let synthesizer = AVSpeechSynthesizer()
    /// Bumped on every start and stop. A recognizer callback carrying an older
    /// value belongs to a session that's already over and is ignored — the
    /// cancel our own stop triggers used to land after the message was sent
    /// and raise "음성 인식을 시작하지 못했어요".
    private var generation = 0
    private var retriedThisTurn = false
    private var forceServer = false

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
        retriedThisTurn = false
        forceServer = false
        await begin()
    }

    private func begin() async {
        DebugTrace.log("voice: start (listening=\(isListening), recordingClaimed=\(AudioSessionArbiter.isRecordingClaimed))")
        guard !isListening else { return }
        // There is one AVAudioSession per process. Claiming it here
        // reconfigures the session under the recording's live AVAudioEngine,
        // which stops the tap — the meeting keeps "recording" with no audio
        // reaching disk. A recording in progress wins.
        guard !AudioSessionArbiter.isRecordingClaimed else {
            notice = L("녹음 중에는 음성 대화를 못 써요. 녹음을 멈추고 다시 눌러주세요.",
                       "Voice chat is off while recording. Stop the recording, then try again.")
            return
        }
        permissionProblem = nil
        notice = nil
        liveTranscript = ""

        let speechStatus = await Self.speechAuthorization()
        DebugTrace.log("voice: speech auth \(speechStatus.rawValue)")
        guard speechStatus == .authorized else {
            permissionProblem = L("음성 인식이 꺼져 있어요. 설정에서 켜주세요.",
                                  "Speech recognition is off. Turn it on in Settings.")
            return
        }
        guard await AVAudioApplication.requestRecordPermission() else {
            permissionProblem = L("마이크가 꺼져 있어요. 설정에서 켜주세요.",
                                  "The microphone is off. Turn it on in Settings.")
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
            notice = L("지금은 음성 인식을 쓸 수 없어요. 잠시 후 다시 눌러주세요.",
                       "Speech recognition isn't available right now. Try again in a moment.")
            return
        }

        // A tap left behind by a session that died before `engine.start()`
        // makes the next `installTap` throw — always clear the bus first.
        engine.inputNode.removeTap(onBus: 0)
        generation += 1
        let turn = generation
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
            isListening = true
            DebugTrace.log("voice: listening (onDevice=\(request.requiresOnDeviceRecognition))")

            task = Self.recognize(recognizer, request) { [weak self] text, ended, failure in
                Task { @MainActor in
                    guard let self, turn == self.generation else { return }
                    if let text { self.liveTranscript = text }
                    guard ended else { return }
                    await self.finish(failure: failure)
                }
            }
        } catch {
            let ns = error as NSError
            DebugTrace.log("voice: start failed — \(ns.domain) \(ns.code) \(ns.localizedDescription)")
            teardownAudio()
            notice = L("마이크를 열지 못했어요. 다시 눌러주세요.", "Couldn't open the microphone. Tap again.")
        }
    }

    /// The recognizer ended this session by itself (we didn't call stop).
    private func finish(failure: SpeechErrorKind?) async {
        let heard = liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
        teardownAudio()
        if !heard.isEmpty {
            liveTranscript = ""
            onAutoFinish?(heard)
            return
        }
        switch failure {
        case nil, .silent?:
            return
        case .transient?, .onDeviceUnavailable?:
            guard !retriedThisTurn else {
                notice = L("음성 인식이 잠깐 안 돼요. 다시 눌러주세요.",
                           "Speech recognition dropped. Tap the mic again.")
                return
            }
            retriedThisTurn = true
            if failure == .onDeviceUnavailable { forceServer = true }
            DebugTrace.log("voice: retrying once")
            try? await Task.sleep(for: .milliseconds(300))
            await begin()
        case .permission?:
            permissionProblem = L("받아쓰기가 꺼져 있어요. 설정 › 일반 › 키보드에서 받아쓰기를 켜주세요.",
                                  "Dictation is off. Turn it on in Settings › General › Keyboard.")
        case .other?:
            notice = L("음성 인식이 멈췄어요. 다시 눌러주세요.", "Listening stopped. Tap the mic again.")
        }
    }

    /// Stops listening and returns whatever was heard.
    @discardableResult
    func stopListening() -> String {
        request?.endAudio()
        teardownAudio()
        let text = liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
        liveTranscript = ""
        return text
    }

    private func teardownAudio() {
        // Late callbacks from this session (the cancel below among them) are
        // now stale and dropped.
        generation += 1
        if engine.isRunning { engine.stop() }
        engine.inputNode.removeTap(onBus: 0)
        task?.cancel()
        task = nil
        request = nil
        isListening = false
    }

    // MARK: - Speaking

    /// Reads a reply aloud (markdown chrome stripped for the ear).
    func speak(_ text: String) {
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
