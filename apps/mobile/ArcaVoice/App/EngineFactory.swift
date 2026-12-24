import Foundation
import ArcaVoiceKit
import UIKit

/// Which engine runs the post-recording transcription pass.
enum TranscriptionEngine: String, CaseIterable, Identifiable, Sendable {
    /// Apple Speech or an installed Cohere model, on this device. Free,
    /// offline, no diarization.
    case localFree
    /// ElevenLabs Scribe (the user's own key, else ARCA Cloud), whisper as the
    /// fallback, with speakers worked out from voices and the conversation.
    /// The raw value predates both.
    case cloudDiarized

    var id: String { rawValue }

    var title: String {
        switch self {
        case .localFree: return L("기기에서 (무료)", "On this device (free)")
        case .cloudDiarized: return L("클라우드 (더 정확하게)", "Cloud (more accurate)")
        }
    }

    var detail: String {
        switch self {
        case .localFree:
            return L("기기 안에서 무료로 받아 적어요. 인터넷이 없어도 되고 오디오가 밖으로 나가지 않아요. 말한 사람은 목소리로 구분하고, 화자 구분 모델을 받으면 더 정확해요.",
                     "Transcribes on this device for free. Works offline, and audio never leaves the device. It tells speakers apart by voice, more accurately with the speaker model installed.")
        case .cloudDiarized:
            return L("녹음이 끝나면 오디오를 Arca 클라우드로 보내서 더 정확하게 받아 적어요. 한국어·영어·일본어·중국어가 섞여도 말한 언어 그대로 적고, 누가 말했는지는 목소리와 대화 흐름으로 나눠요. 인터넷이 없으면 기기 받아쓰기를 먼저 쓰고, 연결되면 다시 받아 적어요.",
                     "When a recording ends, the audio goes to Arca Cloud for a more accurate transcript. Korean, English, Japanese and Chinese are each written in the language spoken, and speakers are told apart from voices and the conversation. Offline, the on-device transcript is used first and redone once you're online.")
        }
    }
}

/// Builds the processing engines from user-owned keys (BYOK, Keychain-stored).
enum EngineFactory {
    static let engineDefaultsKey = "transcriptionEngine"
    /// Off switch for the spelling pass over cloud transcripts (on by default).
    static let correctionDefaultsKey = "transcriptCorrection"

    /// Whether the cloud pass can run: the user's own ElevenLabs or OpenAI key,
    /// or an ARCA Cloud grant (an invite, or the free tier every install enrolls in).
    static var hasFinalPassKey: Bool {
        cloudTranscriber() != nil
    }

    /// Whether the cloud would transcribe a recording right now. A key of the
    /// user's own doesn't run on ARCA Cloud's monthly minutes.
    static var cloudIsUsable: Bool {
        hasFinalPassKey && (!CloudMonthlyLimit().isReached()
            || [ApiKeyKind.elevenLabs, .openAI].contains { KeychainStore.get($0)?.isEmpty == false })
    }

    /// The cloud has already said no for this month.
    static var minutesAreUsedUp: Bool { hasFinalPassKey && !cloudIsUsable }

    static var hasSummarizerKey: Bool {
        ArcaCloud.anthropicKey?.isEmpty == false || KeychainStore.get(.openAI)?.isEmpty == false
    }

    /// Defaults to the cloud pass whenever it can run. The on-device engine
    /// hears one language per recording and trips over Korean-English
    /// code-switching; people keep ARCA for the words, so accuracy is the
    /// default and the free engine is one tap away. Whatever the user picked
    /// themselves stays picked.
    static var transcriptionEngine: TranscriptionEngine {
        get {
            UserDefaults.standard.string(forKey: engineDefaultsKey)
                .flatMap(TranscriptionEngine.init(rawValue:))
                ?? (hasFinalPassKey ? .cloudDiarized : .localFree)
        }
        set {
            UserDefaults.standard.set(newValue.rawValue, forKey: engineDefaultsKey)
            PhoneWatchSync.shared.pushContext()
        }
    }

    static var transcriptCorrectionEnabled: Bool {
        UserDefaults.standard.object(forKey: correctionDefaultsKey) as? Bool ?? true
    }

    /// The cloud chain: Scribe (the user's own ElevenLabs key, else ARCA Cloud
    /// on the invite), then whisper (the user's own OpenAI key, else ARCA
    /// Cloud) when Scribe fails. Scribe leads even with an OpenAI key — see
    /// `OpenAIDiarizedTranscriber.cloudEngines`. nil when no engine can run.
    static func cloudTranscriber(loopFallback: (any FinalTranscriber)? = nil,
                                 cacheAccountId: String? = nil) -> (any FinalTranscriber)? {
        let engines = cloudEngines(loopFallback: loopFallback, cacheAccountId: cacheAccountId)
        guard let scribe = engines.scribe else { return engines.whisper }
        guard let whisper = engines.whisper else { return scribe }
        return FallbackTranscriber(primary: scribe, fallback: whisper, fallbackOnEmpty: false,
                                   log: { DebugTrace.log($0) })
    }

    /// What writes down a recording while it is still running: the same engine
    /// as the final pass, and only when that one would use it. Someone who
    /// chose this device keeps the audio here.
    static func earlyTranscriber(accountId: String) -> OpenAIDiarizedTranscriber? {
        guard transcriptionEngine == .cloudDiarized, cloudIsUsable else { return nil }
        // Not the background session: the app stays awake while it records, and
        // iOS holds back uploads that were started with the screen off.
        return cloudEngines(cacheAccountId: cacheAccount(accountId), urlSession: earlySession).scribe
    }

    private static let earlySession = URLSession(configuration: .default)

    /// ARCA, ARCA Beta and ARCA-Test do not share the launch store.
    private static func cacheAccount(_ accountId: String) -> String {
        "\(ArcaEdition.dataFolderName):\(accountId)"
    }

    private static func cloudEngines(loopFallback: (any FinalTranscriber)? = nil, cacheAccountId: String?,
                                     urlSession: URLSession = .shared)
        -> (scribe: OpenAIDiarizedTranscriber?, whisper: OpenAIDiarizedTranscriber?) {
        let corrector = transcriptCorrectionEnabled
            ? ArcaCloud.anthropicKey.flatMap { $0.isEmpty ? nil : ClaudeTranscriptCorrector(apiKey: $0) } : nil
        return OpenAIDiarizedTranscriber.cloudEngines(
            openAIKey: KeychainStore.get(.openAI), elevenLabsKey: KeychainStore.get(.elevenLabs),
            inviteToken: ArcaCloud.inviteToken,
            arcaCloudURL: ArcaCloud.baseURL.deletingLastPathComponent().appendingPathComponent("transcribe"),
            loopFallback: loopFallback,
            cacheAccountId: cacheAccountId,
            minutesUsedUp: CloudMonthlyLimit().isReached(),
            corrector: corrector, urlSession: urlSession,
            log: { DebugTrace.log($0) })
    }

    /// Corrects the voices of a recording from what is said in it. Without
    /// access to the cloud they stay as they sound.
    static func speakerReader() -> (any SpeakerReader)? {
        guard let key = ArcaCloud.anthropicKey, !key.isEmpty else { return nil }
        return ClaudeSpeakerReader(apiKey: key)
    }

    /// Works out who said what from the conversation alone, for a recording in
    /// which no two voices were found.
    static func speakerAttributor() -> (any SpeakerAttributor)? {
        guard let key = ArcaCloud.anthropicKey, !key.isEmpty else { return nil }
        return ClaudeSpeakerAttributor(apiKey: key)
    }

    /// The summarizer for whichever key(s) are actually configured.
    ///
    /// Deliberately independent of the OpenAI key: summarizing a transcript that
    /// already exists needs no transcription, so an Anthropic-only user must not
    /// be left with nothing. Optional on purpose — with the local engine and no
    /// keys at all ARCA still transcribes, and losing the summary is a smaller
    /// loss than losing the words.
    static func summarizer() -> (any Summarizer)? {
        let anthropicKey = ArcaCloud.anthropicKey.flatMap { $0.isEmpty ? nil : $0 }
        let openAIKey = KeychainStore.get(.openAI).flatMap { $0.isEmpty ? nil : $0 }
        switch (anthropicKey, openAIKey) {
        case let (anthropic?, openAI?):
            return FallbackSummarizer(
                primary: ClaudeSummarizer(apiKey: anthropic),
                fallback: OpenAISummarizer(apiKey: openAI)
            )
        case let (anthropic?, nil):
            return ClaudeSummarizer(apiKey: anthropic)
        case let (nil, openAI?):
            return OpenAISummarizer(apiKey: openAI)
        case (nil, nil):
            return nil
        }
    }

    /// Apple's on-device file transcriber for this OS. SpeechAnalyzer only
    /// exists on macOS 26 / iOS 26, so anything older (and anyone who ticked
    /// `legacySpeech`) gets `SFSpeechRecognizer` instead.
    private static func onDeviceTranscriber() -> any FinalTranscriber {
        if #available(macOS 26.0, iOS 26.0, *), !UserDefaults.standard.bool(forKey: "legacySpeech") {
            // The same locale the live pass already transcribes with, rather
            // than the cloud model's language hints — those can be empty (the
            // "auto" setting) or bare like "ko", and the on-device engine wants
            // a locale it actually publishes.
            return AppleFileTranscriber(locale: TranscriptionPrefs.liveLocale)
        }
        return LegacyFileTranscriber(locale: TranscriptionPrefs.liveLocale)
    }

    // MARK: - Models on this device

    /// Which model "on this device" uses. Apple's unless the user installs
    /// another one and picks it.
    static let localModelKey = "localTranscriptionModel"

    static var localSelection: CohereSelection {
        UserDefaults.standard.string(forKey: localModelKey).flatMap(CohereSelection.init(rawValue:)) ?? .apple
    }

    /// What a recording that starts now keeps beside its audio. Nil unless the
    /// user picked "on this device" themselves: having no cloud access yet is
    /// not a choice, and must not hold a recording back once there is some.
    static var chosenLocalModel: CohereSelection? {
        UserDefaults.standard.string(forKey: engineDefaultsKey) == TranscriptionEngine.localFree.rawValue
            ? localSelection : nil
    }

    static func localModelPlan(_ choice: CohereSelection) -> (live: CohereModel?, final: CohereModel?) {
        guard choice != .apple else { return (nil, nil) }
        return choice.plan(installed: Set(CohereModel.allCases.filter { $0.installed && $0.supported }))
    }

    /// The large model needs the graphics processor, which iOS gives only to
    /// the app in front. Nano doesn't.
    static func cohere(_ model: CohereModel, resumedOffset: Double = 0,
                       previewPaused: @escaping @Sendable (Bool) -> Void = { _ in }) -> CohereTranscriber {
        CohereTranscriber(model: model, folder: model.folder, language: TranscriptionPrefs.storedValue,
                          resumedOffset: resumedOffset, previewPaused: previewPaused) {
            UIApplication.shared.applicationState == .active
        }
    }

    /// The installed model for this choice over a saved file. The small one
    /// steps in when the phone has no memory left for the large one.
    private static func cohereFileTranscriber(_ choice: CohereSelection) -> (any FinalTranscriber)? {
        let plan = localModelPlan(choice)
        guard let model = plan.final else { return nil }
        guard model == .full, let small = plan.live else { return cohere(model) }
        return FallbackTranscriber.recoveringCohere(primary: cohere(model), fallback: cohere(small),
                                                    log: { DebugTrace.log($0) })
    }

    /// The best installed model, to read a recording the cloud can't. Nil
    /// without one: most people never install a model.
    static func cloudStandIn(in directory: URL, cloud: CloudStandIn.Cloud) -> CloudStandIn? {
        cohereFileTranscriber(.full).flatMap {
            CloudStandIn(device: $0, cloud: cloud, directory: directory, log: { DebugTrace.log($0) })
        }
    }

    private static func localFileTranscriber(_ choice: CohereSelection) -> any FinalTranscriber {
        guard let cohere = cohereFileTranscriber(choice) else { return onDeviceTranscriber() }
        return FallbackTranscriber.recoveringCohere(primary: cohere, fallback: onDeviceTranscriber(),
                                                    log: { DebugTrace.log($0) })
    }

    /// The final-pass pipeline.
    ///
    /// On the paid engine transcription is a chain, not a single provider: the
    /// cloud pass first, then Apple's on-device recognizer over the saved file.
    /// Before that chain existed, a dead key or an outage meant no transcript
    /// and — because the pipeline threw before summarization — no notes either.
    ///
    /// - Parameter engine: overrides the stored preference for one run, so a
    ///   single recording can be sent for paid diarization without changing the
    ///   default for everything else.
    /// - Parameter localSelection: the on-device model this recording was made
    ///   with; nil uses the current setting.
    /// - Parameter includeOnDeviceFallback: pass `false` when the caller already
    ///   holds a usable live transcript for this session. Re-running on-device
    ///   recognition over audio that was already recognized in real time is pure
    ///   duplicated work; promoting the stored segments is free. See
    ///   `FinalPassRunner`, which makes that call per session.
    /// - Parameter standIn: covers the cloud engines while they can't be used.
    /// - Parameter onDeviceTakeover: called when the cloud fails and the
    ///   on-device engine answers in its place.
    /// - Parameter writesNotes: pass `false` when the recording keeps the notes
    ///   it has.
    static func processingPipeline(engine: TranscriptionEngine? = nil,
                                   localSelection recordedWith: CohereSelection? = nil,
                                   includeOnDeviceFallback: Bool = true,
                                   standIn: CloudStandIn? = nil,
                                   onDeviceTakeover: (@Sendable () -> Void)? = nil,
                                   writesNotes: Bool = true,
                                   accountId: String) -> ProcessingPipeline? {
        let finalTranscriber: any FinalTranscriber
        let local = recordedWith ?? localSelection
        switch (engine ?? transcriptionEngine, includeOnDeviceFallback) {
        case (.localFree, false) where local == .apple:
            // Nothing left to run: the on-device pass is the only engine here
            // and its output is already in the store. The caller summarizes the
            // live transcript instead of paying to redo it.
            return nil
        case (.localFree, _):
            // Cohere's captions pause while the phone is hot, so it always gets a complete pass over the saved file.
            finalTranscriber = localFileTranscriber(local)
        case let (.cloudDiarized, includeFallback):
            // A looped whisper chunk goes on-device on its own; without the
            // on-device engine it fails the pass and the live transcript stays.
            let cloud = cloudTranscriber(loopFallback: includeFallback ? onDeviceTranscriber() : nil,
                                         cacheAccountId: cacheAccount(accountId))
                .map { standIn?.covering($0) ?? $0 }
            switch (cloud, includeFallback) {
            case let (cloud?, true):
                finalTranscriber = FallbackTranscriber(primary: cloud,
                                                       fallback: onDeviceTranscriber(),
                                                       onTakeover: onDeviceTakeover,
                                                       log: { DebugTrace.log($0) })
            case let (cloud?, false):
                finalTranscriber = cloud
            // No access to the cloud, and nothing was heard while recording (a
            // Watch memo): this device can still write down the words.
            case (nil, true):
                finalTranscriber = localFileTranscriber(.full)
            case (nil, false):
                return nil
            }
        }
        return ProcessingPipeline(finalTranscriber: finalTranscriber,
                                  summarizer: writesNotes ? summarizer() : nil,
                                  speakerAttributor: speakerAttributor(),
                                  speakerPass: speakerPass())
    }

    /// Cross-channel dedup plus on-device voice separation of the microphone,
    /// on by default for every engine — a room of five people all arrives on
    /// the mic, and only voices can tell them apart. That part is free: it runs
    /// on this device. The reading that follows is a model call.
    /// - Parameter timeLimit: notes are waiting for a final pass, so it gives
    ///   up after five minutes. Nothing waits for the user's own "Redo speakers".
    static func speakerPass(timeLimit: Int = 300) -> MeetingSpeakerPass {
        MeetingSpeakerPass(diarizer: voiceDiarizer, ownerPrint: OwnerVoice.print, timeLimit: timeLimit,
                           reader: speakerReader())
    }

    /// The downloaded speaker model when there is one, the built-in one if not.
    static let voiceDiarizer: (any VoiceDiarizer)? = speakerModel

    private static let speakerModel = NemotronVoiceDiarizer(folder: { SpeakerModel.installedFolder })

    /// Gets a newly downloaded speaker model ready for its first recording.
    static func prepareSpeakerModel() async { try? await speakerModel.prepare() }
}
