import AVFoundation
import Foundation
import Speech
import Testing
@testable import ArcaVoiceKit
@testable import Capture
@testable import Transcribe

/// Whether Apple's Korean model can be used here. A machine that has to download
/// it first gets half a minute; a test about the engine must not hang on that.
func koreanSpeechIsReady() async -> Bool {
    guard #available(macOS 26.0, iOS 26.0, *), SpeechTranscriber.isAvailable else { return false }
    let ready: Bool? = try? await withDeadline(seconds: 30) {
        let locale = try await AppleFileTranscriber.resolveLocale(preferred: Locale(identifier: "ko-KR"), hints: TranscriptHints())
        try await AppleFileTranscriber.installAssets(
            for: SpeechTranscriber(locale: locale, transcriptionOptions: [], reportingOptions: [], attributeOptions: []),
            locale: locale)
        return true
    }
    return ready ?? false
}

/// A recording that opened its file and never captured a sample. Apple's
/// on-device engine never ends its result stream for one, so the final pass
/// waited on it forever and every other recording waited behind it.
@Suite struct EmptyRecordingTests {
    /// A valid m4a with no audio in it, padded past the pipeline's header-only
    /// floor the way a phone's own files are.
    private func emptyRecording(paddedTo bytes: Int = 12_288) throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-empty-\(UUID().uuidString).m4a")
        let file = try AVAudioFile(forWriting: url, settings: SpeechChunker.aacSettings,
                                   commonFormat: .pcmFormatFloat32, interleaved: false)
        file.close()
        var data = try Data(contentsOf: url)
        let padding = bytes - data.count
        withUnsafeBytes(of: UInt32(padding).bigEndian) { data.append(contentsOf: $0) }
        data.append(contentsOf: Data("free".utf8))
        data.append(Data(count: padding - 8))
        try data.write(to: url)
        try #require(try AVAudioFile(forReading: url).length == 0)
        return url
    }

    private struct NoSpeech: FinalTranscriber {
        func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
            Transcript(channel: channel, segments: [])
        }
    }

    private final class Box<T: Sendable>: @unchecked Sendable {
        private let lock = NSLock()
        private var stored: Result<T, Error>?
        var value: Result<T, Error>? {
            get { lock.withLock { stored } }
            set { lock.withLock { stored = newValue } }
        }
    }

    /// The result, or nil if there is none after `seconds`. Leaves the work
    /// behind instead of awaiting it, because never returning is the bug.
    private func answer<T: Sendable>(within seconds: Double,
                                     _ work: @escaping @Sendable () async throws -> T) async throws -> T? {
        let box = Box<T>()
        Task {
            do { box.value = .success(try await work()) } catch { box.value = .failure(error) }
        }
        let deadline = ContinuousClock.now + .seconds(seconds)
        while box.value == nil, ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(50)) }
        return try box.value?.get()
    }

    @Test func onDeviceEngineAnswersForAnEmptyRecording() async throws {
        guard #available(macOS 26.0, iOS 26.0, *), SpeechTranscriber.isAvailable else { return }
        let url = try emptyRecording()
        defer { try? FileManager.default.removeItem(at: url) }
        let transcript = try await answer(within: 20) {
            try await AppleFileTranscriber(locale: Locale(identifier: "ko-KR"))
                .transcribe(fileURL: url, channel: .microphone, hints: TranscriptHints())
        }
        #expect(try #require(transcript, "the on-device engine never answered").segments.isEmpty)
    }

    /// The phone's exact path: the cloud engine finds nothing to send, so the
    /// on-device engine is asked about the same empty file.
    @Test func pipelineReportsNoAudioForAnEmptyRecording() async throws {
        guard #available(macOS 26.0, iOS 26.0, *), SpeechTranscriber.isAvailable else { return }
        let url = try emptyRecording()
        defer { try? FileManager.default.removeItem(at: url) }
        let pipeline = ProcessingPipeline(
            finalTranscriber: FallbackTranscriber(
                primary: NoSpeech(), fallback: AppleFileTranscriber(locale: Locale(identifier: "ko-KR"))),
            summarizer: nil)
        let output = try await answer(within: 20) {
            try await pipeline.process(files: [.microphone: url], ownerName: "Me")
        }
        #expect(try #require(output, "the pass never ended").emptyReason == .noAudioCaptured)
    }

    /// Being able to stop the engine is what lets a stuck pass give its place
    /// in line to the next recording.
    @Test(.enabled("needs Apple's Korean speech model") { await koreanSpeechIsReady() })
    func onDeviceEngineStopsWhenCancelled() async throws {
        guard #available(macOS 26.0, iOS 26.0, *) else { return }
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-long-\(UUID().uuidString).m4a")
        defer { try? FileManager.default.removeItem(at: url) }
        let file = try AVAudioFile(forWriting: url, settings: SpeechChunker.aacSettings,
                                   commonFormat: .pcmFormatFloat32, interleaved: false)
        // Ten minutes: several seconds of work for the engine.
        let buffer = try #require(AVAudioPCMBuffer(
            pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.processingFormat.sampleRate * 10)))
        buffer.frameLength = buffer.frameCapacity
        for index in 0..<Int(buffer.frameLength) {
            buffer.floatChannelData![0][index] = sin(Float(index) * 0.05) * 0.2
        }
        for _ in 0..<60 { try file.write(from: buffer) }
        file.close()

        let box = Box<Transcript>()
        let run = Task {
            do {
                box.value = .success(try await AppleFileTranscriber(locale: Locale(identifier: "ko-KR"))
                    .transcribe(fileURL: url, channel: .microphone, hints: TranscriptHints()))
            } catch { box.value = .failure(error) }
        }
        try await Task.sleep(for: .milliseconds(800))
        try #require(box.value == nil, "finished before it could be cancelled")
        run.cancel()
        await run.value
        #expect(throws: CancellationError.self) { _ = try box.value?.get() }
    }

    @Test func emptyIsNotTheSameAsDamagedOrQuiet() throws {
        let empty = try emptyRecording()
        let damaged = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-damaged-\(UUID().uuidString).m4a")
        try Data(repeating: 0x41, count: 12_288).write(to: damaged)
        let quiet = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-quiet-\(UUID().uuidString).caf")
        defer { for url in [empty, damaged, quiet] { try? FileManager.default.removeItem(at: url) } }
        let format = try #require(AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1))
        let writer = try AVAudioFile(forWriting: quiet, settings: format.settings)
        let second = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 16_000))
        second.frameLength = 16_000
        try writer.write(from: second)
        writer.close()

        #expect(AudioFinalizer.isEmpty(empty))
        #expect(!AudioFinalizer.isEmpty(damaged))
        #expect(!AudioFinalizer.isEmpty(quiet))
        #expect(!AudioFinalizer.isEmpty(URL(fileURLWithPath: "/nonexistent.m4a")))
    }
}
