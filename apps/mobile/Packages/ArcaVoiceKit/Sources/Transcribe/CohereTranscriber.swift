import AVFoundation
import ArcaVoiceCore
import Foundation

/// The file pass always starts from saved audio. Live results are drafts, so
/// a slow preview or a suspended GPU cannot truncate the recording.
public struct CohereTranscriber: LiveTranscriber, FinalTranscriber {
    typealias Decode = @Sendable ([Float], String) async throws -> String
    private let decode: Decode
    private let language: String
    private let resumedOffset: Double
    private let previewPaused: @Sendable (Bool) -> Void

    init(language: String, resumedOffset: Double = 0,
         previewPaused: @escaping @Sendable (Bool) -> Void = { _ in }, decode: @escaping Decode) {
        self.previewPaused = previewPaused
        let code = language.split(whereSeparator: { $0 == "-" || $0 == "_" }).first?.lowercased() ?? "auto"
        self.language = ["ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh"]
            .contains(code) ? code : "auto"
        self.decode = decode
        self.resumedOffset = resumedOffset
    }

    private func text(_ samples: [Float]) async throws -> String {
        try Task.checkCancellation()
        var audio = CohereSpeechWindow.leveled(samples)
        if CohereSpeechWindow.isDoubtful(samples) {
            // The model likes to write "Okay." or "Yeah." for a breath. With
            // silence around the sound it writes a word only if there is one.
            let silence = [Float](repeating: 0, count: 8_000)
            audio = silence + audio + silence
        }
        let words = try await decode(audio, language)
        try Task.checkCancellation()
        return words.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The model may write only one of two languages in a clip, so a reply in
    /// the other one without a pause could disappear. The text is then too
    /// short for the speech. Listen again in two parts, and keep them only if
    /// they say clearly more.
    private func segments(_ clip: CohereSpeechWindow.Clip) async throws -> [Transcript.Segment] {
        let words = try await text(clip.samples)
        guard !words.isEmpty else { return [] }
        var best = [Transcript.Segment(text: words, start: clip.start, end: clip.end)]
        guard clip.samples.count >= 4 * 16_000 else { return best }
        let leveled = CohereSpeechWindow.leveled(clip.samples)
        let said = CohereSpeechWindow.secondsToSay(words)
        guard said < 0.9 * CohereSpeechWindow.voiced(leveled) else { return best }
        var most = 1.2 * said
        for cut in CohereSpeechWindow.quietPoints(leveled, count: 2) {
            let first = try await text(Array(clip.samples[..<cut]))
            let second = try await text(Array(clip.samples[cut...]))
            let both = CohereSpeechWindow.secondsToSay(first + second)
            guard both > most else { continue }
            most = both
            let middle = clip.start + Double(cut) / 16_000
            best = [.init(text: first, start: clip.start, end: middle), .init(text: second, start: middle, end: clip.end)]
        }
        return best.filter { !$0.text.isEmpty }
    }

    public func transcribe(_ buffers: AsyncStream<CapturedBuffer>, channel: CaptureChannel, locale: Locale)
        -> AsyncThrowingStream<LiveSegment, Error> {
        AsyncThrowingStream { output in
            let task = Task.detached(priority: .userInitiated) {
                do {
                    var window = CohereSpeechWindow(live: true)
                    var paused = false
                    var draftID: UUID?
                    func emit(_ clip: CohereSpeechWindow.Clip) async throws {
                        let words: String
                        do {
                            words = try await text(clip.samples)
                        } catch let reason as CohereDecoder.Unavailable where reason != .unsupported {
                            // Do not end the capture stream when the phone locks.
                            if !paused { previewPaused(true) }
                            paused = true
                            draftID = nil
                            return
                        }
                        if paused { previewPaused(false) }
                        paused = false
                        guard !words.isEmpty || (!clip.draft && draftID == clip.id) else { return }
                        draftID = clip.draft ? clip.id : nil
                        // An empty final clears the provisional line without persisting it.
                        output.yield(LiveSegment(id: clip.id, channel: channel, text: words,
                                                 start: clip.start, end: clip.end, isVolatile: clip.draft))
                    }
                    for await captured in buffers {
                        try Task.checkCancellation()
                        let buffer = captured.buffer
                        guard buffer.format.sampleRate == 16_000, buffer.format.channelCount == 1,
                              let samples = buffer.floatChannelData?[0] else {
                            throw TranscribeError.noCompatibleAudioFormat
                        }
                        // ContinuousCapture includes the previous part on resume.
                        // The UI adds that offset back for every live engine.
                        let clips = window.push(UnsafeBufferPointer(start: samples, count: Int(buffer.frameLength)),
                                                at: max(0, captured.elapsed - resumedOffset))
                        for clip in clips { try await emit(clip) }
                    }
                    if let last = window.finish() { try await emit(last) }
                    output.finish()
                } catch {
                    output.finish(throwing: error)
                }
            }
            output.onTermination = { _ in task.cancel() }
        }
    }

    public func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
        try Task.checkCancellation()
        let file = try AVAudioFile(forReading: fileURL)
        guard let format = AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1),
              let read = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 16_384) else {
            throw TranscribeError.noCompatibleAudioFormat
        }
        let converter = BufferConverter()
        var window = CohereSpeechWindow(live: false)
        var segments = [Transcript.Segment]()
        var frames = 0
        func emit(_ clip: CohereSpeechWindow.Clip) async throws {
            segments += try await self.segments(clip)
            TranscriptionProgress.alive()
        }
        while file.framePosition < file.length {
            try Task.checkCancellation()
            let clips = try autoreleasepool {
                try file.read(into: read, frameCount: read.frameCapacity)
                guard read.frameLength > 0 else { throw CocoaError(.fileReadCorruptFile) }
                let pcm = try converter.convert(read, to: format)
                guard let samples = pcm.floatChannelData?[0] else { throw TranscribeError.noCompatibleAudioFormat }
                let input = UnsafeBufferPointer(start: samples, count: Int(pcm.frameLength))
                defer { frames += input.count }
                return window.push(input, at: Double(frames) / 16_000)
            }
            for clip in clips { try await emit(clip) }
        }
        if let last = window.finish() { try await emit(last) }
        return Transcript(channel: channel, segments: segments, languageCode: language == "auto" ? nil : language)
    }
}
