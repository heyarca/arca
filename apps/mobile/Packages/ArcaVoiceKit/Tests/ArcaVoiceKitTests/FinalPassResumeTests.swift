import Foundation
import Testing
import AVFoundation
@testable import ArcaVoiceCore
@testable import Transcribe

/// A retried final pass must not pay for chunks an earlier attempt already got
/// back. One tester's phone re-sent the same seven chunks up to 19 times over
/// five days because every attempt started from chunk 0.
@Suite(.serialized) struct FinalPassResumeTests {
    private func withCache<T>(_ body: (UploadResultCache, URL) async throws -> T) async rethrows -> T {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("arca-upload-cache-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        return try await body(UploadResultCache(directory: dir), dir)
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
        try await withCache { cache, _ in
            let key = UploadResultCache.Key(accountId: "fictional-a", requestIdentity: Data("fixture".utf8))
            #expect(cache.load(key) == nil)
            let body = Data(#"{"segments":[]}"#.utf8)
            cache.store(body, for: key)
            #expect(cache.load(key) == body)
            let old = Date.now.addingTimeInterval(-UploadResultCache.maxAge - 60)
            try FileManager.default.setAttributes([.modificationDate: old], ofItemAtPath: cache.fileURL(for: key).path)
            #expect(cache.load(key) == nil)
        }
    }

    /// The whole point: chunks with a cached answer never reach the network.
    /// The endpoint is unroutable, so any real upload would throw.
    @Test func cachedChunksAreNotUploadedAgain() async throws {
        try await withCache { cache, _ in
            let source = try tone(seconds: 25, silences: [11.5...12.5])
            defer { try? FileManager.default.removeItem(at: source) }
            let transcriber = OpenAIDiarizedTranscriber(
                apiKey: "test", endpoint: URL(string: "https://127.0.0.1:9/api/arca/transcribe")!,
                auth: .arcaCloud, urlSession: URLSession(configuration: .ephemeral),
                cacheAccountId: "fictional-a", uploadResultCache: cache)
            let hints = TranscriptHints(languageCodes: ["ko"])

            // What an earlier attempt got back for each chunk.
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("arca-fp-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let chunks = try SpeechChunker.export(source, into: dir, target: 300, maxExtension: 30)
            #expect(chunks.count == 1)
            for chunk in chunks {
                let fields = transcriber.requestFields(language: "ko", prompt: OpenAIDiarizedTranscriber.promptHint(hints),
                                                       keyterms: [], seconds: chunk.duration)
                let key = try #require(transcriber.cacheKey(channel: .microphone, fingerprint: chunk.fingerprint, fields: fields))
                let body = #"{"text":"안녕하세요 회의 시작할게요","segments":[{"text":"안녕하세요 회의 시작할게요","start":0.5,"end":3.0}]}"#
                cache.store(Data(body.utf8), for: key)
            }

            let transcript = try await transcriber.transcribe(fileURL: source, channel: .microphone, hints: hints)
            #expect(transcript.segments.map(\.text).contains("안녕하세요 회의 시작할게요"))
        }
    }

    @Test func withoutTheCacheTheSameRunHitsTheNetwork() async throws {
        try await withCache { _, _ in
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

    @Test func cacheIdentityTracksTheActualTranscriptionRequest() throws {
        let endpoint = URL(string: "https://fixture.invalid/transcribe?mode=one")!
        func client(model: String = "whisper-1", url: URL? = nil,
                    auth: OpenAIDiarizedTranscriber.Auth = .arcaCloud,
                    backend: OpenAIDiarizedTranscriber.Backend = .whisper,
                    account: String? = "fictional-account") -> OpenAIDiarizedTranscriber {
            .init(apiKey: "fixture-secret", model: model, endpoint: url ?? endpoint,
                  auth: auth, backend: backend, cacheAccountId: account)
        }
        func key(_ client: OpenAIDiarizedTranscriber, language: String? = "ko", prompt: String? = "private prompt",
                 terms: [String] = [], channel: CaptureChannel = .microphone,
                 audio: String = "content-hash-a") -> UploadResultCache.Key? {
            let fields = client.requestFields(language: language, prompt: prompt, keyterms: terms, seconds: 5)
            return client.cacheKey(channel: channel, fingerprint: audio, fields: fields)
        }
        let baseline = try #require(key(client()))
        #expect(baseline == key(client()))
        #expect(baseline != key(client(account: "another-fictional-account")))
        #expect(baseline != key(client(), language: "en"))
        #expect(baseline != key(client(), prompt: "other private prompt"))
        #expect(baseline != key(client(), channel: .systemAudio))
        #expect(baseline != key(client(), audio: "content-hash-b"))
        #expect(baseline != key(client(model: "different-model")))
        #expect(baseline != key(client(url: URL(string: "https://fixture.invalid/transcribe?mode=two")!)))
        #expect(baseline != key(client(url: URL(string: "https://fixture.invalid/other?mode=one")!)))
        #expect(baseline != key(client(auth: .openAIKey)))
        #expect(key(client(account: nil)) == nil)
        #expect(key(client(), audio: "") == nil)
        #expect(key(client(url: URL(string: "https://fake:password@fixture.invalid/transcribe")!)) == nil)
        let scribe = client(backend: .scribe)
        let scribeKey = try #require(key(scribe, language: nil, prompt: nil, terms: ["private glossary A"]))
        #expect(scribeKey != baseline)
        #expect(scribeKey != key(scribe, language: nil, prompt: nil, terms: ["private glossary B"]))
        #expect(!scribeKey.taskDescription.contains("private glossary"))
        #expect(!scribeKey.taskDescription.contains("fictional-account"))
        #expect(!scribeKey.taskDescription.contains("fixture-secret"))
    }

    @Test func recoveredResponseRemainsWithRequestAccountAfterSwitch() async throws {
        try await withCache { cache, directory in
            let endpoint = URL(string: "https://fixture.invalid/transcribe")!
            let http = try #require(HTTPURLResponse(url: endpoint, statusCode: 200, httpVersion: nil, headerFields: nil))
            let audio = try tone(seconds: 1)
            defer { try? FileManager.default.removeItem(at: audio) }
            let exportDir = directory.appendingPathComponent("chunks", isDirectory: true)
            try FileManager.default.createDirectory(at: exportDir, withIntermediateDirectories: true)
            let chunks = try SpeechChunker.export(audio, into: exportDir)
            let chunk = try #require(chunks.first)
            func key(_ account: String) throws -> UploadResultCache.Key {
                let client = OpenAIDiarizedTranscriber(apiKey: "fixture", endpoint: endpoint, auth: .arcaCloud,
                                                       cacheAccountId: account, uploadResultCache: cache)
                let fields = client.requestFields(language: "ko", prompt: "fixture prompt", keyterms: [], seconds: chunk.duration)
                return try #require(client.cacheKey(channel: .microphone, fingerprint: chunk.fingerprint, fields: fields))
            }
            let uploadKey = try key("fictional-a")
            let savedTaskDescription = uploadKey.taskDescription
            let activeAccountAfterRelaunch = try key("fictional-b")
            let answer = Data("fixture private response for A".utf8)

            // Legacy task callbacks and on-disk entries are never adopted by an account.
            let legacyLabel = "fixture.invalid|whisper-1|whisper|ko|microphone|\(chunk.fingerprint)"
            try answer.write(to: directory.appendingPathComponent("legacy.json"))
            cache.storeRecoveredResponse(answer, taskDescription: legacyLabel, response: http, error: nil)
            #expect(cache.load(uploadKey) == nil)
            #expect(cache.load(activeAccountAfterRelaunch) == nil)
            #expect(FileManager.default.fileExists(atPath: directory.appendingPathComponent("legacy.json").path))

            cache.storeRecoveredResponse(answer, taskDescription: savedTaskDescription, response: http,
                                         error: URLError(.cancelled))
            #expect(cache.load(uploadKey) == nil)
            cache.storeRecoveredResponse(answer, taskDescription: savedTaskDescription, response: http, error: nil)
            #expect(cache.load(activeAccountAfterRelaunch) == nil)
            #expect(cache.load(try key("fictional-a")) == answer)
        }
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
