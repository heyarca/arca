import AVFoundation
import Foundation
import Synchronization
import Testing
@testable import ArcaVoiceCore
@testable import Capture
@testable import Transcribe

/// Writing a recording down while it is still running, and going on from there
/// when it stops.
@Suite struct EarlyTranscriberTests {
    private static let answer = #"{"words":[{"text":"유튜브","start":1.5,"end":2.5,"type":"word","speaker_id":"speaker_0"}]}"#

    private func folder() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("arca-early-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// A tone with a pause around the twelfth second, `seconds` of it.
    @discardableResult
    private func record(_ seconds: Range<Double>, to url: URL, silent: Bool = false) throws -> URL {
        let format = AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1)!
        let file = try AVAudioFile(forWriting: url, settings: ChannelWriter.fileSettings,
                                   commonFormat: .pcmFormatFloat32, interleaved: false)
        let first = Int(seconds.lowerBound * 16_000), frames = Int(seconds.upperBound * 16_000) - first
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames))!
        buffer.frameLength = AVAudioFrameCount(frames)
        for i in 0..<frames {
            let quiet = silent || (11.5...12.5).contains(Double(first + i) / 16_000)
            buffer.floatChannelData![0][i] = quiet ? 0 : sin(Float((first + i) % 100_000) * 0.05) * 0.3
        }
        try file.write(from: buffer)
        file.close()
        return url
    }

    private func transcriber(_ endpoint: URL, corrector: (any TranscriptCorrector)? = nil) -> OpenAIDiarizedTranscriber {
        OpenAIDiarizedTranscriber(apiKey: "test", endpoint: endpoint, auth: .arcaCloud, backend: .scribe,
                                  urlSession: URLSession(configuration: .ephemeral), corrector: corrector)
    }

    @Test func aRunningRecordingIsCutLikeAFinishedOne() throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let whole = try record(0..<25, to: folder.appendingPathComponent("whole.caf"))
        // The microphone was lost after eight seconds and came back.
        let parts = [try record(0..<8, to: folder.appendingPathComponent("a.caf")),
                     try record(8..<25, to: folder.appendingPathComponent("b.caf"))]
        let finished = try SpeechChunker.export(whole, into: folder, target: 10, maxExtension: 4)
        #expect(finished.count == 2)
        for sources in [[whole], parts, [folder.appendingPathComponent("gone.caf")] + parts] {
            let first = try #require(try SpeechChunker.next(in: sources, from: 0, index: 0, into: folder,
                                                            target: 10, maxExtension: 4))
            #expect(first.fingerprint == finished[0].fingerprint)
            #expect(first.duration == finished[0].duration)
            // Thirteen seconds are left, and the next cut may need fifteen.
            #expect(try SpeechChunker.next(in: sources, from: first.duration, index: 1, into: folder,
                                           target: 10, maxExtension: 4) == nil)
        }
        let rest = try SpeechChunker.export(whole, into: folder, from: finished[0].duration, index: 1,
                                            target: 10, maxExtension: 4)
        #expect(rest.map(\.index) == [1])
        #expect(rest.map(\.start) == [finished[1].start])
        #expect(rest.map(\.fingerprint) == [finished[1].fingerprint])
    }

    @Test func theFinalPassGoesOnWhereListeningEnded() async throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = try record(0..<340, to: folder.appendingPathComponent("microphone.caf"))
        let server = try LocalServer(status: 200, body: Self.answer)
        defer { server.stop() }
        let corrector = Rewriter()
        let engine = transcriber(try await server.start(), corrector: corrector)

        let early = EarlyTranscriber(directory: folder, channel: .microphone, sources: { [file] }) {
            (engine, TranscriptHints())
        }
        await early.start()
        var heard = HeardParts()
        for _ in 0..<200 where heard.parts.isEmpty {
            try await Task.sleep(for: .milliseconds(50))
            heard = HeardParts.load(from: folder, channel: .microphone, fitting: 340)
        }
        await early.finish()
        #expect(heard.parts.count == 1)
        #expect(server.requests == 1)
        #expect(heard.seconds >= 300 && heard.seconds <= 330)
        #expect(heard.segments.map(\.text) == ["YouTube"])

        let transcript = try await engine.transcribe(fileURL: file, channel: .microphone, hints: TranscriptHints())
        #expect(server.requests == 2, "only the rest was sent")
        #expect(transcript.segments.map(\.text) == ["YouTube", "YouTube"])
        #expect(transcript.segments.map(\.speakerLabel) == ["1/speaker_0", "2/speaker_0"])
        #expect(abs(transcript.segments[0].start - 1) < 0.001)
        #expect(abs(transcript.segments[1].start - heard.seconds - 1) < 0.001)
        // The rest is corrected with what was said before it in view.
        #expect(corrector.contexts == [CorrectionContext(opening: "유튜브"),
                                       CorrectionContext(opening: "YouTube", previous: "YouTube")])

        HeardParts.remove(from: folder)
        #expect(try await engine.transcribe(fileURL: file, channel: .microphone, hints: TranscriptHints())
            .segments.count == 2)
        #expect(server.requests == 4)
    }

    @Test func partsOfALongerRecordingAreNotUsed() throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let heard = HeardParts(parts: [.init(duration: 300, segments: [.init(text: "안녕", start: 0, end: 1)])])
        heard.save(to: folder, channel: .microphone)
        #expect(HeardParts.load(from: folder, channel: .microphone, fitting: 299.9) == heard)
        #expect(HeardParts.load(from: folder, channel: .microphone, fitting: 200) == HeardParts())
        #expect(HeardParts.load(from: folder, channel: .systemAudio, fitting: 300) == HeardParts())
    }

    /// The recording stopped while a part was on its way. Its minutes are paid.
    @Test func aPartUnderWayIsWaitedFor() async throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = try record(0..<340, to: folder.appendingPathComponent("microphone.caf"))
        let server = try LocalServer(status: 200, body: Self.answer, after: 1)
        defer { server.stop() }
        let engine = transcriber(try await server.start())
        let early = EarlyTranscriber(directory: folder, channel: .microphone, sources: { [file] }) {
            (engine, TranscriptHints())
        }
        await early.start()
        for _ in 0..<200 where server.requests == 0 { try await Task.sleep(for: .milliseconds(20)) }
        #expect(HeardParts.load(from: folder, channel: .microphone, fitting: 340).parts.isEmpty)
        await early.finish()
        #expect(HeardParts.load(from: folder, channel: .microphone, fitting: 340).parts.count == 1)
    }

    @Test func silenceIsNotSentAndARefusalEndsIt() async throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let server = try LocalServer(status: 402, body: #"{"error":"used up"}"#)
        defer { server.stop() }
        let engine = transcriber(try await server.start())

        let silent = try record(0..<340, to: folder.appendingPathComponent("silent.caf"), silent: true)
        let part = try await engine.next(in: [silent], channel: .microphone, hints: TranscriptHints(), after: HeardParts())
        #expect(part?.segments.isEmpty == true)
        #expect((part?.duration ?? 0) >= 300)
        #expect(server.requests == 0)

        let file = try record(0..<340, to: folder.appendingPathComponent("microphone.caf"))
        let asked = Atomic(0)
        let early = EarlyTranscriber(directory: folder, channel: .microphone, sources: { [file] }) {
            asked.add(1, ordering: .relaxed)
            return (engine, TranscriptHints())
        }
        await early.start()
        for _ in 0..<200 where server.requests == 0 { try await Task.sleep(for: .milliseconds(20)) }
        await early.finish()
        #expect(server.requests == 1)
        #expect(asked.load(ordering: .relaxed) == 1)
    }

    /// Correction is polish: whatever goes wrong, the words stay.
    @Test func correctionFailureKeepsTheWords() async throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = try record(0..<5, to: folder.appendingPathComponent("microphone.caf"))
        let server = try LocalServer(status: 200, body: Self.answer)
        defer { server.stop() }
        let endpoint = try await server.start()
        for (kind, text) in [(Rewriter.Kind.fails, "유튜브"), (.loses, "유튜브"), (.rewrites, "YouTube")] {
            let engine = transcriber(endpoint, corrector: Rewriter(kind))
            let transcript = try await engine.transcribe(fileURL: file, channel: .microphone, hints: TranscriptHints())
            #expect(transcript.segments.map(\.text) == [text])
        }
    }
}

private final class Rewriter: TranscriptCorrector {
    enum Kind { case rewrites, loses, fails }
    struct Failure: Error {}
    private let kind: Kind
    private let asked = Mutex<[CorrectionContext]>([])
    var contexts: [CorrectionContext] { asked.withLock { $0 } }

    init(_ kind: Kind = .rewrites) { self.kind = kind }

    func correct(_ segments: [Transcript.Segment], context: CorrectionContext,
                 hints: TranscriptHints) async throws -> [Transcript.Segment] {
        asked.withLock { $0.append(context) }
        switch kind {
        case .fails: throw Failure()
        case .loses: return []
        case .rewrites:
            return segments.map { segment in
                var segment = segment
                segment.text = segment.text.replacingOccurrences(of: "유튜브", with: "YouTube")
                return segment
            }
        }
    }
}
