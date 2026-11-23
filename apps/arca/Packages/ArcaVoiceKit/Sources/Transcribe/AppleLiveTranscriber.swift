import Foundation
import Speech
import AVFoundation
import ArcaVoiceCore

/// Live streaming transcription on Apple's SpeechAnalyzer/SpeechTranscriber
/// (macOS 26 / iOS 26). Emits volatile segments that settle into finalized ones —
/// the UI animates that stabilization. Models are OS-managed; the first use of a
/// locale may download an asset.
@available(macOS 26.0, iOS 26.0, *)
public final class AppleLiveTranscriber: LiveTranscriber {
    /// Words the recognizer should expect — attendee names, product terms.
    ///
    /// Set at construction rather than passed per call because `LiveTranscriber`
    /// takes no hints: the caller knows who is in the room before the first
    /// buffer arrives, which is exactly when this has to be decided.
    private let vocabulary: [String]

    public init(vocabulary: [String] = []) {
        self.vocabulary = vocabulary
    }

    public static func isLocaleSupported(_ locale: Locale) async -> Bool {
        let supported = await SpeechTranscriber.supportedLocales
        return supported.contains { $0.identifier(.bcp47) == locale.identifier(.bcp47) }
    }

    public func transcribe(_ buffers: AsyncStream<CapturedBuffer>, channel: CaptureChannel, locale: Locale)
        -> AsyncThrowingStream<LiveSegment, Error>
    {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    let transcriber = SpeechTranscriber(
                        locale: locale,
                        transcriptionOptions: [],
                        reportingOptions: [.volatileResults],
                        attributeOptions: [.audioTimeRange, .transcriptionConfidence]
                    )
                    do {
                        try await Self.ensureModel(for: transcriber, locale: locale)
                    } catch {
                        // The on-device model couldn't be readied (not downloaded
                        // yet, no network on first use, a Simulator). The older
                        // recognizer needs no asset — a recording must never start
                        // without a live transcript because of it. `buffers` hasn't
                        // been read yet, so it can be handed over whole.
                        for try await segment in LegacyLiveTranscriber(vocabulary: self.vocabulary)
                            .transcribe(buffers, channel: channel, locale: locale) {
                            continuation.yield(segment)
                        }
                        continuation.finish()
                        return
                    }

                    let analyzer = SpeechAnalyzer(modules: [transcriber])
                    // Names the user entered before the meeting, so they are
                    // spelled right in the transcript scrolling past them.
                    try await AppleFileTranscriber.applyVocabulary(self.vocabulary, to: analyzer)
                    guard let analyzerFormat = await SpeechAnalyzer.bestAvailableAudioFormat(
                        compatibleWith: [transcriber]) else {
                        throw TranscribeError.noCompatibleAudioFormat
                    }

                    let (inputStream, inputBuilder) = AsyncStream<AnalyzerInput>.makeStream()

                    // Volatile results share an ID window; we reuse one UUID until
                    // a finalized result closes it so the UI can animate in place.
                    let resultsTask = Task {
                        var volatileID = UUID()
                        for try await result in transcriber.results {
                            let text = String(result.text.characters)
                            guard !text.isEmpty else { continue }
                            let (start, end) = Self.timeRange(of: result.text)
                            let segment = LiveSegment(
                                id: volatileID,
                                channel: channel,
                                text: text,
                                start: start,
                                end: end,
                                isVolatile: !result.isFinal,
                                confidence: Self.confidence(of: result.text)
                            )
                            continuation.yield(segment)
                            if result.isFinal {
                                volatileID = UUID()
                            }
                        }
                    }

                    try await analyzer.start(inputSequence: inputStream)

                    let converter = BufferConverter()
                    for await captured in buffers {
                        if Task.isCancelled { break }
                        let converted = try converter.convert(captured.buffer, to: analyzerFormat)
                        inputBuilder.yield(AnalyzerInput(buffer: converted))
                    }
                    inputBuilder.finish()
                    try await analyzer.finalizeAndFinishThroughEndOfInput()
                    _ = try? await resultsTask.value
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    /// Mean per-run confidence, weighted by run length; nil if none reported.
    static func confidence(of text: AttributedString) -> Double? {
        var total = 0.0, weight = 0.0
        for run in text.runs {
            guard let value = run.transcriptionConfidence else { continue }
            let length = Double(text[run.range].characters.count)
            total += value * length
            weight += length
        }
        return weight > 0 ? total / weight : nil
    }

    /// Shared with the file-based transcriber in this module.
    static func timeRange(of text: AttributedString) -> (TimeInterval, TimeInterval) {
        var start = TimeInterval.greatestFiniteMagnitude
        var end: TimeInterval = 0
        for run in text.runs {
            if let range = run.audioTimeRange {
                start = min(start, range.start.seconds)
                end = max(end, range.end.seconds)
            }
        }
        if start == .greatestFiniteMagnitude { start = 0 }
        return (start, end)
    }

    /// Shared with the file-based transcriber in this module.
    static func ensureModel(for transcriber: SpeechTranscriber, locale: Locale) async throws {
        let supported = await SpeechTranscriber.supportedLocales
        guard supported.contains(where: { $0.identifier(.bcp47) == locale.identifier(.bcp47) }) else {
            throw TranscribeError.localeNotSupported(locale.identifier)
        }
        // Reserve first: asking for the download status of a locale the app
        // hasn't reserved fails with "… is not subscribed to transcription.ko",
        // which is what a fresh install hit on its first recording.
        let reserved = await AssetInventory.reservedLocales
        if !reserved.contains(where: { $0.identifier(.bcp47) == locale.identifier(.bcp47) }) {
            try? await AssetInventory.reserve(locale: locale)
        }
        if let request = try await AssetInventory.assetInstallationRequest(supporting: [transcriber]) {
            try await request.downloadAndInstall()
        }
    }
}

public enum TranscribeError: Error, LocalizedError {
    case noCompatibleAudioFormat
    case localeNotSupported(String)
    case speechNotAuthorized

    public var errorDescription: String? {
        switch self {
        case .noCompatibleAudioFormat:
            return L("이 오디오 형식은 받아쓰기를 할 수 없어요.", "This audio format can't be transcribed.")
        case .localeNotSupported(let identifier):
            return L("이 기기에서는 \(identifier) 받아쓰기를 지원하지 않아요.", "This device can't transcribe \(identifier) on-device.")
        case .speechNotAuthorized:
            #if os(iOS)
            return L("설정 › 개인정보 보호 및 보안 › 음성 인식에서 Arca를 켜면 받아쓸 수 있어요.",
                     "Turn on Arca in Settings › Privacy & Security › Speech Recognition to transcribe.")
            #else
            return L("시스템 설정 › 개인정보 보호 및 보안 › 음성 인식에서 Arca를 켜면 받아쓸 수 있어요.",
                     "Turn on Arca in System Settings › Privacy & Security › Speech Recognition to transcribe.")
            #endif
        }
    }
}
