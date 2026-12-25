import Foundation
import ArcaVoiceKit
import UIKit

/// Arca has two note engines. The choice decides every step of a recording: who
/// writes down the words, who tells the speakers apart and who writes the notes.
/// The raw values predate the pair.
enum TranscriptionEngine: String, CaseIterable, Identifiable, Sendable {
    /// Best: Scribe v3 writes down the words, this device tells the voices apart,
    /// and Sonnet checks who said what and writes the notes.
    case cloudDiarized
    /// Free: the same steps, all on this device. Cohere Nano, Nemotron and
    /// Apple's on-device model. It must never ask a model anywhere else.
    case localFree

    var id: String { rawValue }

    var title: String {
        switch self {
        case .cloudDiarized: return L("최고", "Best")
        case .localFree: return L("무료", "Free")
        }
    }

    /// One line for a list.
    var summary: String {
        switch self {
        case .cloudDiarized: return L("가장 정확해요 · 1시간 녹음에 약 $1, 시끄러우면 약 $2", "Most accurate · about $1 for an hour of recording, $2 if it's noisy")
        case .localFree: return L("이 iPhone 안에서만 · 0원", "Only on this iPhone · $0")
        }
    }

    var detail: String {
        switch self {
        case .cloudDiarized:
            return L("녹음하는 동안 소리를 나눠서 클라우드로 보내 받아 적어요. 알아듣기 어려운 부분은 한 번 더 들어요. 누가 말했는지 확인하고 회의록을 쓰는 건 Claude가 해요. 내 키를 넣었으면 요금은 그 키로 나가요.",
                     "While you record, the audio goes to the cloud in parts to be transcribed. Parts that are hard to hear are transcribed twice. Claude checks who said what and writes the notes. With your own keys, the cost is billed to them.")
        case .localFree:
            return L("받아쓰기, 화자 구분, 회의록을 모두 이 iPhone이 해요. 인터넷이 없어도 되고 소리도 밖으로 나가지 않아요. 녹음이 끝나면 회의록이 나올 때까지 Arca를 열어 두세요. 닫으면 멈췄다가 다시 열 때 이어서 해요.",
                     "This iPhone makes the transcript, the speakers and the notes. It works offline, and no audio leaves it. After a recording, keep Arca open until the notes are there. If you close it, it stops and goes on when you open it again.")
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
        let own: [ApiKeyKind] = whisperStepsIn ? [.elevenLabs, .openAI] : [.elevenLabs]
        return hasFinalPassKey && (!CloudMonthlyLimit().isReached()
            || own.contains { KeychainStore.get($0)?.isEmpty == false })
    }

    /// The cloud has already said no for this month.
    static var minutesAreUsedUp: Bool { hasFinalPassKey && !cloudIsUsable }

    /// Whether the best engine has its own transcriber: an ElevenLabs key or
    /// ARCA Cloud. Without either it makes do with what there is.
    static var hasScribe: Bool { cloudEngines(cacheAccountId: nil).scribe != nil }

    /// Whisper writes only for a phone without a model of its own. Cohere Nano
    /// gets 2.7 % of the letters of a Korean meeting wrong, whisper 11.5 %.
    private static var whisperStepsIn: Bool { bestInstalledModel == .apple }

    /// Defaults to the best engine whenever any of it can run: people keep ARCA
    /// for the words, and the free engine is one tap away. Whatever the user
    /// picked themselves stays picked.
    static var transcriptionEngine: TranscriptionEngine {
        get {
            UserDefaults.standard.string(forKey: engineDefaultsKey)
                .flatMap(TranscriptionEngine.init(rawValue:))
                ?? (hasFinalPassKey || cloudSummarizer() != nil ? .cloudDiarized : .localFree)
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
        let whisper = whisperStepsIn ? engines.whisper : nil
        guard let scribe = engines.scribe else { return whisper }
        guard let whisper else { return scribe }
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
            corrector: corrector, listensTwice: wordChecker(for: .cloudDiarized) != nil, urlSession: urlSession,
            log: { DebugTrace.log($0) })
    }

    /// Corrects the voices of a recording from what is said in it. Without
    /// access to the cloud, and with the free engine, they stay as they sound.
    static func speakerReader(for engine: TranscriptionEngine) -> (any SpeakerReader)? {
        guard engine == .cloudDiarized, let key = ArcaCloud.anthropicKey, !key.isEmpty else { return nil }
        return ClaudeSpeakerReader(apiKey: key)
    }

    /// Settles the words of the parts that were hard to hear. Without it, and
    /// with the correction switched off, nothing is listened to twice.
    static func wordChecker(for engine: TranscriptionEngine) -> (any WordChecker)? {
        guard engine == .cloudDiarized, transcriptCorrectionEnabled,
              let key = ArcaCloud.anthropicKey, !key.isEmpty else { return nil }
        return ClaudeWordChecker(apiKey: key)
    }

    /// Works out who said what from the conversation alone, for a recording in
    /// which no two voices were found.
    static func speakerAttributor(for engine: TranscriptionEngine) -> (any SpeakerAttributor)? {
        guard engine == .cloudDiarized, let key = ArcaCloud.anthropicKey, !key.isEmpty else { return nil }
        return ClaudeSpeakerAttributor(apiKey: key)
    }

    /// Who writes the notes of a recording made with this engine. The best
    /// engine without any key still gets the ones this device can write. Nil
    /// where Apple Intelligence can't run or is off: ARCA still transcribes, and
    /// losing the summary is a smaller loss than losing the words.
    static func summarizer(for engine: TranscriptionEngine) -> (any Summarizer)? {
        (engine == .cloudDiarized ? cloudSummarizer() : nil) ?? OnDeviceSummarizer.apple()
    }

    /// Why there are no notes, when `summarizer(for:)` has nobody to write them.
    static func noWriterMessage(for engine: TranscriptionEngine) -> String {
        if engine == .cloudDiarized {
            return L("회의록을 쓰려면 설정의 'AI 계정'에서 연결해 주세요.", "To get notes, connect an AI account in Settings.")
        }
        return OnDeviceSummarizer.needsAppleIntelligence
            ? L("iPhone 설정에서 Apple Intelligence를 켜면 회의록도 이 iPhone이 써요.",
                "Turn on Apple Intelligence in iPhone Settings and this iPhone writes the notes too.")
            : L("이 iPhone은 받아쓰기와 화자 구분까지만 직접 할 수 있어요. 회의록이 필요하면 설정에서 회의록 엔진을 '최고'로 바꿔 주세요.",
                "This iPhone can make the transcript by itself, but not the notes. For notes, switch the note engine to \"Best\" in Settings.")
    }

    /// The summarizer for whichever key(s) are actually configured.
    ///
    /// Deliberately independent of the OpenAI key: summarizing a transcript that
    /// already exists needs no transcription, so an Anthropic-only user must not
    /// be left with nothing.
    static func cloudSummarizer() -> (any Summarizer)? {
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

    /// The model that writes down the words on this device: the best one that is
    /// installed, unless the user picked one themselves.
    static let localModelKey = "localTranscriptionModel"

    static var localSelection: CohereSelection {
        UserDefaults.standard.string(forKey: localModelKey).flatMap(CohereSelection.init(rawValue:))
            ?? bestInstalledModel
    }

    static var bestInstalledModel: CohereSelection {
        CohereSelection.best(of: Set(CohereModel.allCases.filter { $0.installed && $0.supported }))
    }

    /// What a recording that starts now keeps beside its audio. Nil unless the
    /// user picked the free engine themselves: having no cloud access yet is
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
    /// - Parameter deviceHasRead: this device has written the words down
    ///   already, for want of the cloud. It would only hear the same again.
    /// - Parameter standIn: covers the cloud engines while they can't be used.
    /// - Parameter onDeviceTakeover: called when the cloud fails and the
    ///   on-device engine answers in its place.
    /// - Parameter writesNotes: pass `false` when the recording keeps the notes
    ///   it has.
    static func processingPipeline(engine: TranscriptionEngine? = nil,
                                   localSelection recordedWith: CohereSelection? = nil,
                                   includeOnDeviceFallback: Bool = true,
                                   deviceHasRead: Bool = false,
                                   standIn: CloudStandIn? = nil,
                                   onDeviceTakeover: (@Sendable () -> Void)? = nil,
                                   writesNotes: Bool = true,
                                   accountId: String) -> ProcessingPipeline? {
        let finalTranscriber: any FinalTranscriber
        let engine = engine ?? transcriptionEngine
        // Made before a model was installed: it gets the one there is now.
        let local = recordedWith.flatMap { $0 == .apple ? nil : $0 } ?? localSelection
        switch (engine, includeOnDeviceFallback) {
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
            // Captions are there, but an installed model hears more.
            case (nil, false):
                guard !deviceHasRead, let model = cohereFileTranscriber(.full) else { return nil }
                finalTranscriber = model
            }
        }
        return ProcessingPipeline(finalTranscriber: finalTranscriber,
                                  summarizer: writesNotes ? summarizer(for: engine) : nil,
                                  speakerAttributor: speakerAttributor(for: engine),
                                  speakerPass: speakerPass(for: engine),
                                  wordChecker: wordChecker(for: engine))
    }

    /// Cross-channel dedup plus on-device voice separation of the microphone,
    /// for both engines — a room of five people all arrives on the mic, and only
    /// voices can tell them apart. That part is free: it runs on this device. The
    /// reading that follows is a model call, and only the best engine makes it.
    /// - Parameter timeLimit: notes are waiting for a final pass, so it gives
    ///   up after five minutes. Nothing waits for the user's own "Redo speakers".
    static func speakerPass(for engine: TranscriptionEngine, timeLimit: Int = 300) -> MeetingSpeakerPass {
        MeetingSpeakerPass(diarizer: voiceDiarizer, ownerPrint: OwnerVoice.print, timeLimit: timeLimit,
                           reader: speakerReader(for: engine))
    }

    /// The downloaded speaker model when there is one, the built-in one if not.
    static let voiceDiarizer: (any VoiceDiarizer)? = speakerModel

    private static let speakerModel = NemotronVoiceDiarizer(folder: { SpeakerModel.installedFolder })

    /// Gets a newly downloaded speaker model ready for its first recording.
    static func prepareSpeakerModel() async { try? await speakerModel.prepare() }
}
