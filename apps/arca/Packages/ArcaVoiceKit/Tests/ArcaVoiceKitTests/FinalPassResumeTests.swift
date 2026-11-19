import Foundation
import Testing
import AVFoundation
@testable import ArcaVoiceCore
@testable import Transcribe

/// A retried final pass must not pay for chunks an earlier attempt already got
/// back. One tester's phone re-sent the same seven chunks up to 19 times over
/// five days because every attempt started from chunk 0.
@Suite(.serialized) struct FinalPassResumeTests {
    private func withCache<T>(_ body: () async throws -> T) async rethrows -> T {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("arca-upload-cache-\(UUID().uuidString)")
        UploadResultCache.directoryOverride = dir
        defer {
            UploadResultCache.directoryOverride = nil
            try? FileManager.default.removeItem(at: dir)
        }
        return try await body()
    }

    private func tone(seconds: Double, silences: [ClosedRange<Double>] = []) throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("arca-resume-\(UUID().uuidString).caf")
        let format = AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1)!
        let file = try AVAudioFile(forWriting: url, settings: format.settings)
        let frames = Int(seconds * 16_000)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames))!
        buffer.frameLength = AVAudioFrameCount(frames)
        for i in 0..<frames {
            let t = Double(i) / 16_000
            buffer.floatChannelData![0][i] = silences.contains { $0.contains(t) } ? 0 : sin(Float(i) * 0.05) * 0.3
        }
        try file.write(from: buffer)
        return url
    }

    @Test func fingerprintsAreStableAcrossExportsAndDifferPerChunk() throws {
        let source = try tone(seconds: 25, silences: [11.5...12.5])
        defer { try? FileManager.default.removeItem(at: source) }
        func export() throws -> [SpeechChunker.Chunk] {
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("arca-fp-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            return try SpeechChunker.export(source, into: dir, target: 10, maxExtension: 4)
        }
        let first = try export(), second = try export()
        #expect(first.count == 2)
        #expect(first.map(\.fingerprint) == second.map(\.fingerprint))
        #expect(first.allSatisfy { $0.fingerprint.count == 64 })
        #expect(Set(first.map(\.fingerprint)).count == first.count)
    }

    @Test func cacheRoundTripsAndExpires() async throws {
        try await withCache {
            #expect(UploadResultCache.load("k") == nil)
            UploadResultCache.store(Data("{\"segments\":[]}".utf8), for: "k")
            #expect(UploadResultCache.load("k") == Data("{\"segments\":[]}".utf8))
            let old = Date.now.addingTimeInterval(-UploadResultCache.maxAge - 60)
            try FileManager.default.setAttributes([.modificationDate: old],
                                                  ofItemAtPath: UploadResultCache.fileURL(for: "k").path)
            #expect(UploadResultCache.load("k") == nil)
        }
    }

    /// The whole point: chunks with a cached answer never reach the network.
    /// The endpoint is unroutable, so any real upload would throw.
    @Test func cachedChunksAreNotUploadedAgain() async throws {
        try await withCache {
            let source = try tone(seconds: 25, silences: [11.5...12.5])
            defer { try? FileManager.default.removeItem(at: source) }
            let transcriber = OpenAIDiarizedTranscriber(
                apiKey: "test", endpoint: URL(string: "http://127.0.0.1:9/api/arca/transcribe")!,
                auth: .arcaCloud, urlSession: URLSession(configuration: .ephemeral))
            let hints = TranscriptHints(languageCodes: ["ko"])

            // What an earlier attempt got back for each chunk.
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("arca-fp-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let chunks = try SpeechChunker.export(source, into: dir, target: 300, maxExtension: 30)
            #expect(chunks.count == 1)
            for chunk in chunks {
                let key = try #require(transcriber.cacheKey(chunk: chunk, channel: .microphone, language: "ko"))
                let body = #"{"text":"안녕하세요 회의 시작할게요","segments":[{"text":"안녕하세요 회의 시작할게요","start":0.5,"end":3.0}]}"#
                UploadResultCache.store(Data(body.utf8), for: key)
            }

            let transcript = try await transcriber.transcribe(fileURL: source, channel: .microphone, hints: hints)
            #expect(transcript.segments.map(\.text).contains("안녕하세요 회의 시작할게요"))
        }
    }

    @Test func withoutTheCacheTheSameRunHitsTheNetwork() async throws {
        try await withCache {
            let source = try tone(seconds: 5)
            defer { try? FileManager.default.removeItem(at: source) }
            let transcriber = OpenAIDiarizedTranscriber(
                apiKey: "test", endpoint: URL(string: "http://127.0.0.1:9/api/arca/transcribe")!,
                auth: .arcaCloud, urlSession: URLSession(configuration: .ephemeral))
            await #expect(throws: OpenAITranscriptionError.self) {
                _ = try await transcriber.transcribe(fileURL: source, channel: .microphone,
                                                     hints: TranscriptHints(languageCodes: ["ko"]))
            }
        }
    }

    @Test func keyChangesWithLanguageAndEngine() throws {
        let chunk = SpeechChunker.Chunk(index: 0, start: 0, duration: 300,
                                        url: URL(fileURLWithPath: "/dev/null"), fingerprint: "abc")
        let whisper = OpenAIDiarizedTranscriber(apiKey: "k", endpoint: URL(string: "https://x.test/t")!, auth: .arcaCloud)
        let scribe = OpenAIDiarizedTranscriber(apiKey: "k", endpoint: URL(string: "https://x.test/t")!,
                                               auth: .arcaCloud, backend: .scribe)
        let ko = whisper.cacheKey(chunk: chunk, channel: .microphone, language: "ko")
        #expect(ko != whisper.cacheKey(chunk: chunk, channel: .microphone, language: "en"))
        #expect(ko != scribe.cacheKey(chunk: chunk, channel: .microphone, language: nil))
        #expect(ko != whisper.cacheKey(chunk: chunk, channel: .systemAudio, language: "ko"))
        let blank = SpeechChunker.Chunk(index: 0, start: 0, duration: 1, url: URL(fileURLWithPath: "/dev/null"))
        #expect(whisper.cacheKey(chunk: blank, channel: .microphone, language: "ko") == nil)
    }
}

@Suite struct FailureEventTests {
    @Test func failuresCarryOkFalseAndTheAllowedCode() throws {
        let data = try #require(BrainClient.eventsPayload(events: [
            BrainClient.QueuedEvent(kind: "app_open"),
            BrainClient.QueuedEvent(kind: "transcript_ready", failure: .transcriptionFailed),
        ]))
        let json = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        let events = try #require(json?["events"] as? [[String: Any]])
        #expect(events[0].keys.sorted() == ["kind"])
        #expect(events[1]["ok"] as? Bool == false)
        #expect(events[1]["error"] as? String == "transcription_failed")
    }

    /// Queues written by older builds are bare strings; they must still flush.
    @Test func oldQueueFormatStillDecodes() throws {
        let old = Data(#"["app_open","recording_started"]"#.utf8)
        let decoded = try JSONDecoder().decode([BrainClient.QueuedEvent].self, from: old)
        #expect(decoded.map(\.kind) == ["app_open", "recording_started"])
        #expect(decoded.allSatisfy { $0.failure == nil })
        let mixed = [BrainClient.QueuedEvent(kind: "a"), BrainClient.QueuedEvent(kind: "b", failure: .transcriptionFailed)]
        let round = try JSONDecoder().decode([BrainClient.QueuedEvent].self, from: JSONEncoder().encode(mixed))
        #expect(round == mixed)
        #expect(String(decoding: try JSONEncoder().encode([mixed[0]]), as: UTF8.self) == #"["a"]"#)
    }

    @Test func legacyFreeFormFailureIsConvertedWithoutForwardingText() throws {
        let old = Data(#"[{"kind":"transcript_ready","error":"synthetic private diagnostic"}]"#.utf8)
        let decoded = try JSONDecoder().decode([BrainClient.QueuedEvent].self, from: old)
        let body = try #require(BrainClient.eventsPayload(events: decoded))
        #expect(!String(decoding: body, as: UTF8.self).contains("private diagnostic"))
        #expect(decoded.first?.failure == .transcriptionFailed)
    }

    @Test func flightPinsPrefixAndDoesNotOverwriteNewEvents() async {
        let suite = "arca-traction-test-\(UUID().uuidString)"
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let queue = BrainClient.EventOutbox(suiteName: suite)
        let key = "queue"
        await queue.append(.init(kind: "first"), key: key)
        let count = await queue.flush(key: key) { batch in
            if batch.first?.kind == "first" {
                await queue.append(.init(kind: "second"), key: key)
                let concurrent = await queue.flush(key: key) { _ in
                    Issue.record("A concurrent flush sent another batch")
                    return nil
                }
                #expect(concurrent == nil)
            } else {
                #expect(batch.map(\.kind) == ["second"])
            }
            return batch.count
        }
        #expect(count == 2)
        #expect(await queue.flush(key: key) { _ in 0 } == nil)
    }

    @Test func failedFlightRetainsBatchForTheNextAttempt() async {
        let suite = "arca-traction-test-\(UUID().uuidString)"
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let queue = BrainClient.EventOutbox(suiteName: suite)
        await queue.append(.init(kind: "first"), key: "queue")
        #expect(await queue.flush(key: "queue") { _ in nil } == nil)
        let accepted = await queue.flush(key: "queue") { batch in
            #expect(batch.map(\.kind) == ["first"])
            return batch.count
        }
        #expect(accepted == 1)
    }

}
