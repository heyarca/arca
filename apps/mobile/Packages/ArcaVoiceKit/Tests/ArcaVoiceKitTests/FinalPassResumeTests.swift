import Foundation
import Network
import Synchronization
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

    @Test func anAnswerStaysPastTheMonthOnlyIfItCanGoWithItsRecording() async throws {
        try await withCache { cache, _ in
            let request = Data("fixture".utf8), body = Data(#"{"segments":[]}"#.utf8)
            let known = UploadResultCache.Key(accountId: "a", requestIdentity: request, recording: "meeting")
            let unknown = UploadResultCache.Key(accountId: "a", requestIdentity: Data("older".utf8))
            for key in [known, unknown] {
                cache.store(body, for: key)
                try FileManager.default.setAttributes([.modificationDate: Date.now.addingTimeInterval(-31 * 86_400)],
                                                      ofItemAtPath: cache.fileURL(for: key).path)
            }
            #expect(cache.load(known) == body)
            #expect(cache.load(unknown) == nil)
        }
    }

    /// The words of a deleted recording used to stay for a week.
    @Test func answersGoWithTheirRecording() async {
        await withCache { cache, _ in
            let body = Data(#"{"segments":[]}"#.utf8)
            func key(_ request: String, _ recording: String?) -> UploadResultCache.Key {
                .init(accountId: "a", requestIdentity: Data(request.utf8), recording: recording)
            }
            for (request, recording) in [("1", "first"), ("2", "first"), ("3", "second"), ("4", nil)] {
                cache.store(body, for: key(request, recording))
            }
            // Kept before the recording was part of the name, and still found.
            #expect(cache.load(key("4", "first")) == body)
            #expect(cache.load(key("3", "a copy of the second")) == body)
            // What iOS brings back later carries the recording too.
            let label = key("1", "first").taskDescription
            #expect(UploadResultCache.Key(taskDescription: label) == key("1", "first"))
            #expect(UploadResultCache.Key(taskDescription: label)?.belongs(to: "first") == true)
            #expect(UploadResultCache.Key(taskDescription: label + ":0") == nil)
            #expect(!label.contains("first"))

            cache.removeAll(recording: "first")
            #expect(cache.load(key("1", "first")) == nil)
            #expect(cache.load(key("2", "first")) == nil)
            #expect(cache.load(key("3", "second")) == body)
            #expect(cache.load(key("4", nil)) == body)
            // The pass is finished, but the user can ask for another.
            cache.store(body, for: key("1", "first"))
            #expect(cache.load(key("1", "first")) == body)
        }
    }

    /// The upload was under way when its recording was deleted. Its answer came
    /// after the others had gone, and stayed.
    @Test func noAnswerIsKeptForADeletedRecording() async throws {
        await withCache { cache, _ in
            let body = Data(#"{"segments":[]}"#.utf8)
            let deleted = UploadResultCache.Key(accountId: "a", requestIdentity: Data("1".utf8), recording: "deleted")
            let other = UploadResultCache.Key(accountId: "a", requestIdentity: Data("2".utf8), recording: "other")
            for key in [deleted, other] { cache.store(body, for: key) }
            cache.forget(recording: "deleted")
            #expect(cache.load(deleted) == nil)

            let answered = HTTPURLResponse(url: URL(string: "https://fixture.invalid")!, statusCode: 200,
                                           httpVersion: nil, headerFields: nil)
            for key in [deleted, other] {
                cache.store(body, for: key)
                cache.storeRecoveredResponse(body, taskDescription: key.taskDescription, response: answered, error: nil)
            }
            #expect(cache.load(deleted) == nil)
            #expect(cache.load(other) == body)
        }
    }

    /// The month's minutes ran out: what was paid for still counts, and nothing
    /// is uploaded to hear the same answer again.
    @Test func withoutMinutesOnlyKeptChunksAreRead() async throws {
        try await withCache { cache, _ in
            let source = try tone(seconds: 25, silences: [11.5...12.5])
            defer { try? FileManager.default.removeItem(at: source) }
            let transcriber = OpenAIDiarizedTranscriber(
                apiKey: "test", endpoint: URL(string: "https://127.0.0.1:9/api/arca/transcribe")!,
                auth: .arcaCloud, backend: .scribe, urlSession: URLSession(configuration: .ephemeral),
                cacheAccountId: "fictional-a", uploadResultCache: cache, minutes: CloudMinutes(usedUp: true))
            func run() async throws -> Transcript {
                try await TranscriptionProgress.$recording.withValue(source) {
                    try await transcriber.transcribe(fileURL: source, channel: .microphone, hints: TranscriptHints())
                }
            }
            do {
                _ = try await run()
                Issue.record("There was nothing to read")
            } catch let error as OpenAITranscriptionError {
                #expect(error.isMonthlyLimit)
            }

            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("arca-fp-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: folder) }
            for chunk in try SpeechChunker.export(source, into: folder) {
                let fields = transcriber.requestFields(language: nil, prompt: nil, keyterms: [], seconds: chunk.duration)
                // Kept under the recording's own name, as a real pass keeps it.
                let key = try #require(TranscriptionProgress.$recording.withValue(source) {
                    transcriber.cacheKey(channel: .microphone, fingerprint: chunk.fingerprint, fields: fields)
                })
                cache.store(Data(#"{"words":[{"text":"kept","start":1,"end":2,"type":"word","speaker_id":"speaker_0"}]}"#.utf8), for: key)
            }
            #expect(try await run().segments.map(\.text) == ["kept"])
        }
    }

    /// Scribe and whisper run on the same minutes. Whisper used to send the same
    /// audio again, only to hear the refusal Scribe had just got.
    @Test func whisperDoesNotAskAfterScribeWasRefused() async throws {
        let source = try tone(seconds: 5)
        defer { try? FileManager.default.removeItem(at: source) }
        let server = try LocalServer(status: 402, body: #"{"error":"used up"}"#)
        defer { server.stop() }
        let endpoint = try await server.start()
        let minutes = CloudMinutes()
        func engine(_ backend: OpenAIDiarizedTranscriber.Backend) -> OpenAIDiarizedTranscriber {
            OpenAIDiarizedTranscriber(apiKey: "test", endpoint: endpoint, auth: .arcaCloud, backend: backend,
                                      urlSession: URLSession(configuration: .ephemeral), minutes: minutes)
        }
        let pass = FallbackTranscriber(primary: engine(.scribe), fallback: engine(.whisper), fallbackOnEmpty: false)
        do {
            _ = try await pass.transcribe(fileURL: source, channel: .microphone, hints: TranscriptHints())
            Issue.record("The server refused")
        } catch let error as OpenAITranscriptionError {
            #expect(error.isMonthlyLimit)
        }
        #expect(server.requests == 1)

        let cloud = OpenAIDiarizedTranscriber.cloudEngines(openAIKey: nil, elevenLabsKey: nil, inviteToken: "test",
                                                           arcaCloudURL: endpoint)
        let scribe = try #require(cloud.scribe), whisper = try #require(cloud.whisper)
        #expect(scribe.minutes === whisper.minutes)
    }

    /// Only what the server said just now. Chunks from the cache count as done
    /// too, and a recording that kept crashing the app looked like progress.
    @Test func theServersAnswersAreReported() async throws {
        final class Heard: @unchecked Sendable {
            private let lock = NSLock()
            private var stored: [TranscriptionProgress.Answer] = []
            func add(_ answer: TranscriptionProgress.Answer) { lock.withLock { stored.append(answer) } }
            var all: [TranscriptionProgress.Answer] { lock.withLock { stored } }
        }
        let source = try tone(seconds: 5)
        defer { try? FileManager.default.removeItem(at: source) }
        let heard = Heard()
        TranscriptionProgress.answers = { file, answer in if file == source { heard.add(answer) } }
        defer { TranscriptionProgress.answers = nil }

        func ask(status: Int, body: String) async throws -> Transcript {
            let server = try LocalServer(status: status, body: body)
            defer { server.stop() }
            let transcriber = OpenAIDiarizedTranscriber(
                apiKey: "test", endpoint: try await server.start(), auth: .arcaCloud, backend: .scribe,
                urlSession: URLSession(configuration: .ephemeral))
            return try await TranscriptionProgress.$recording.withValue(source) {
                try await transcriber.transcribe(fileURL: source, channel: .microphone, hints: TranscriptHints())
            }
        }
        let words = #"{"words":[{"text":"hello","start":1,"end":2,"type":"word","speaker_id":"speaker_0"}]}"#
        #expect(try await ask(status: 200, body: words).segments.map(\.text) == ["hello"])
        #expect(heard.all == [.words])

        let before = Date.now
        await #expect(throws: OpenAITranscriptionError.self) {
            _ = try await ask(status: 402, body: #"{"error":"used up"}"#)
        }
        guard heard.all.count == 2, case .monthlyLimit(let asked) = heard.all[1] else {
            Issue.record("The refusal was not reported: \(heard.all)")
            return
        }
        #expect(asked >= before && asked <= .now)
    }

    /// Cutting hours of audio takes a while on an old phone. Without a sign of
    /// life the pass was given up at the same place every time.
    @Test func cuttingALongRecordingShowsThatItIsAlive() throws {
        final class Count: @unchecked Sendable {
            private let lock = NSLock()
            private var value = 0
            func add() { lock.withLock { value += 1 } }
            var total: Int { lock.withLock { value } }
        }
        let source = try tone(seconds: 25, silences: [11.5...12.5])
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("arca-fp-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer {
            try? FileManager.default.removeItem(at: source)
            try? FileManager.default.removeItem(at: folder)
        }
        let signs = Count()
        TranscriptionProgress.sink = { file, _, total in if file == source, total == 0 { signs.add() } }
        defer { TranscriptionProgress.sink = nil }
        let chunks = try TranscriptionProgress.$recording.withValue(source) {
            try SpeechChunker.export(source, into: folder, target: 10, maxExtension: 4)
        }
        #expect(chunks.count == 2)
        #expect(signs.total == chunks.count)
    }

    /// An hour in which nobody speaks brings no words for the engine to report,
    /// and used to look like one that hangs.
    @Test(.enabled("needs Apple's Korean speech model") { await koreanSpeechIsReady() })
    func listeningToSilenceShowsThatItIsAlive() async throws {
        guard #available(macOS 26.0, iOS 26.0, *) else { return }
        let source = FileManager.default.temporaryDirectory.appendingPathComponent("arca-silent-\(UUID().uuidString).caf")
        defer { try? FileManager.default.removeItem(at: source) }
        let format = try #require(AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1))
        let minute = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 960_000))
        minute.frameLength = minute.frameCapacity
        let file = try AVAudioFile(forWriting: source, settings: format.settings)
        for _ in 0..<5 { try file.write(from: minute) }
        file.close()

        let signs = Atomic(0)
        TranscriptionProgress.sink = { file, _, total in
            if file == source, total == 0 { signs.add(1, ordering: .relaxed) }
        }
        defer { TranscriptionProgress.sink = nil }
        let transcript = try await TranscriptionProgress.$recording.withValue(source) {
            try await AppleFileTranscriber(locale: Locale(identifier: "ko-KR"))
                .transcribe(fileURL: source, channel: .microphone, hints: TranscriptHints())
        }
        #expect(transcript.segments.isEmpty)
        #expect(signs.load(ordering: .relaxed) >= 4)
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

/// Gives every request the same answer, on this machine only.
final class LocalServer: Sendable {
    private final class Counter: Sendable { let value = Mutex(0) }

    private let listener: NWListener
    private let counter = Counter()
    /// Every answer closes its connection, so connections are requests.
    var requests: Int { counter.value.withLock { $0 } }

    init(status: Int, body: String, after delay: TimeInterval = 0) throws {
        let loopback = NWParameters.tcp
        loopback.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: loopback)
        let answer = Data(("HTTP/1.1 \(status) Fixture\r\nContent-Type: application/json\r\n"
            + "Content-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n" + body).utf8)
        listener.newConnectionHandler = { [counter] connection in
            counter.value.withLock { $0 += 1 }
            connection.start(queue: .global())
            Self.read(connection, received: Data(), answer: answer, after: delay)
        }
    }

    func start() async throws -> URL {
        try await withCheckedThrowingContinuation { (started: CheckedContinuation<URL, any Error>) in
            listener.stateUpdateHandler = { [listener] state in
                switch state {
                case .ready:
                    listener.stateUpdateHandler = nil
                    started.resume(returning: URL(string: "http://127.0.0.1:\(listener.port!.rawValue)/transcribe")!)
                case .failed(let error):
                    listener.stateUpdateHandler = nil
                    started.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: .global())
        }
    }

    func stop() { listener.cancel() }

    private static func read(_ connection: NWConnection, received: Data, answer: Data, after delay: TimeInterval) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 1 << 20) { data, _, isComplete, error in
            let all = received + (data ?? Data())
            guard isComplete || error != nil || isWhole(all) else {
                return read(connection, received: all, answer: answer, after: delay)
            }
            DispatchQueue.global().asyncAfter(deadline: .now() + delay) {
                connection.send(content: answer, contentContext: .finalMessage, isComplete: true,
                                completion: .contentProcessed { _ in connection.cancel() })
            }
        }
    }

    private static func isWhole(_ request: Data) -> Bool {
        guard let end = request.range(of: Data("\r\n\r\n".utf8)) else { return false }
        let head = String(decoding: request[..<end.lowerBound], as: UTF8.self).lowercased()
        let length = head.components(separatedBy: "\r\n").first { $0.hasPrefix("content-length:") }
            .flatMap { Int($0.dropFirst("content-length:".count).trimmingCharacters(in: .whitespaces)) } ?? 0
        return request.distance(from: end.upperBound, to: request.endIndex) >= length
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
