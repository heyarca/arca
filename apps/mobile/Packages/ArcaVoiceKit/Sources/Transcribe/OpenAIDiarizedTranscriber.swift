import AVFoundation
import Foundation
import Synchronization
import ArcaVoiceCore

/// Final-pass transcriber: ElevenLabs Scribe through ARCA Cloud, or OpenAI
/// whisper-1 (the type name predates both and is kept for source compatibility).
///
/// `.scribe` is the default cloud engine (bench/asr/RESULTS-v2.md: CER 10.6%
/// vs whisper's 18–20%, and Japanese/Chinese/English kept in their own script
/// where whisper pinned to Korean translated all of it). It sends no language
/// (Scribe auto-detects, per word), diarizes, and takes the meeting's names
/// and the user's memory glossary as `keyterms`. Speaker ids come back per
/// chunk, so they're tagged with the chunk number: "speaker_0" in chunk 1 and
/// in chunk 2 are not known to be the same voice. Speaker attribution links
/// them from the conversation.
///
/// `.whisper` is the fallback path. The model is `whisper-1`, not
/// `gpt-4o-transcribe-diarize`. On far-field Korean room audio the
/// diarizing model measured 9% Hangul and looped on hallucinated English, while
/// `whisper-1` with an explicit `language` hint measured 95–99% on the same
/// recordings — the same finding that made the web backend
/// (`app/api/arca/transcribe/route.ts`) pick whisper. Diarization is not worth
/// losing the transcript, so segments come back without a `speaker` label and
/// each channel collapses to one speaker (`ProcessingPipeline` falls back to
/// "S1"). Mic-vs-system channel separation, not the model, is what still
/// distinguishes you from everyone else in the room.
///
/// Every recording is cut by `SpeechChunker` into ~5-minute chunks at pauses,
/// transcribed a few at a time — each retried on its own when the network
/// hiccups — and stitched back together with sample-exact offsets.
///
/// Three ways in: the user's own OpenAI key straight to OpenAI (whisper), the
/// user's own ElevenLabs key straight to ElevenLabs (Scribe), or ARCA Cloud
/// (`app/api/arca/transcribe`) with the tester's invite code, which is how the
/// beta gets cloud accuracy without anyone owning a key.
public struct OpenAIDiarizedTranscriber: FinalTranscriber {
    public enum Backend: Sendable {
        /// ElevenLabs Scribe, via ARCA Cloud (`engine=scribe`) or directly
        /// with the user's own ElevenLabs key.
        case scribe
        /// OpenAI whisper-1, directly or via ARCA Cloud.
        case whisper
    }

    public enum Auth: Sendable {
        /// `Authorization: Bearer <OpenAI key>`.
        case openAIKey
        /// `x-api-key: <invite code>` — ARCA Cloud's own check.
        case arcaCloud
        /// `xi-api-key: <ElevenLabs key>` — Scribe called directly.
        case elevenLabsKey
    }

    public static let elevenLabsURL = URL(string: "https://api.elevenlabs.io/v1/speech-to-text")!

    /// How many chunk uploads may be in flight at once. Bounded so peak memory
    /// and socket count don't grow with the length of the meeting.
    public static let maxConcurrentUploads = 3
    /// v3 makes fewer mistakes than v2 in a talk held in one language: 1.3
    /// against 1.7 % of the letters in two hours of made Korean, the same in
    /// read Korean. In sentences that mix Korean and English it is worse, 5.5
    /// against 2.3 %: it writes English words in Hangul. ARCA Cloud picks its
    /// own (`ELEVENLABS_STT_MODEL`).
    static let scribeModel = "scribe_v3"
    /// Listens again where v3 wasn't sure. In noisy rooms it hears more: 21.1
    /// against 25.0 % of the words wrong in 11 English meetings.
    static let secondScribeModel = "scribe_v2"
    /// v3 says how sure it is of every word. A part is hard to hear when it
    /// wasn't sure of this share: 46 of 52 five-minute parts of noisy or
    /// crowded talk, and 1 of 10 of quiet talk (25 December 2026).
    static let hardToHear = 0.07
    /// The probability of a word under which v3 wasn't sure, as a logarithm.
    static let unsureWord = -0.05
    /// The same for the spelling pass. ARCA Cloud takes 30 questions a minute.
    static let maxConcurrentCorrections = 6
    /// Last-resort language when the caller passes no hint. Whisper drifts into
    /// hallucinated English on Korean audio when it has to guess.
    public static let fallbackLanguage = "ko"
    /// Copy granularity when streaming audio into the multipart file.
    private static let copyBufferBytes = 1 << 20
    /// Waits between attempts at one chunk. Four retries ride out a tunnel, a
    /// provider blip, or a rate limit; a chunk that still fails fails the pass,
    /// which keeps the recording queued for the next sweep.
    static let retryDelays: [Duration] = [.seconds(2), .seconds(6), .seconds(15), .seconds(30)]

    private let apiKey: String
    private var model: String
    private let endpoint: URL
    let auth: Auth
    let backend: Backend
    private let urlSession: URLSession
    private let cacheAccountId: String?
    private let uploadResultCache: UploadResultCache
    /// Runs over one chunk whose whisper result was a repetition loop (see
    /// `isRepetitionLoop`). Without it that chunk fails the whole pass.
    private let loopFallback: (any FinalTranscriber)?
    /// Fixes the spelling of every chunk; nil leaves the words as they came.
    private let corrector: (any TranscriptCorrector)?
    /// Whether to listen again where it was hard to hear. Only worth paying for
    /// when a `WordChecker` compares the two.
    private let listensTwice: Bool
    private let log: (@Sendable (String) -> Void)?
    /// Once ARCA Cloud has said that the month's minutes are used up, chunks
    /// from the cache still count; any other gets that answer without an upload.
    let minutes: CloudMinutes

    public init(
        apiKey: String,
        model: String = "whisper-1",
        endpoint: URL = URL(string: "https://api.openai.com/v1/audio/transcriptions")!,
        auth: Auth = .openAIKey,
        backend: Backend = .whisper,
        urlSession: URLSession = .shared,
        loopFallback: (any FinalTranscriber)? = nil,
        cacheAccountId: String? = nil,
        uploadResultCache: UploadResultCache = .shared,
        minutes: CloudMinutes = CloudMinutes(),
        corrector: (any TranscriptCorrector)? = nil,
        listensTwice: Bool = false,
        log: (@Sendable (String) -> Void)? = nil
    ) {
        self.apiKey = apiKey
        self.model = backend == .scribe ? Self.scribeModel : model
        self.endpoint = endpoint
        self.auth = auth
        self.backend = backend
        self.urlSession = urlSession
        self.loopFallback = loopFallback
        self.cacheAccountId = cacheAccountId
        self.uploadResultCache = uploadResultCache
        self.minutes = minutes
        self.corrector = corrector
        // ARCA Cloud picks its own model and doesn't say how sure it was.
        self.listensTwice = listensTwice && backend == .scribe && auth == .elevenLabsKey
        self.log = log
    }

    public func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
        do {
            return try await transcribeChunks(fileURL: fileURL, channel: channel, hints: hints)
        } catch {
            // Uploads are over for this file, whatever runs next (the
            // on-device fallback reports no chunks).
            TranscriptionProgress.report(file: fileURL, done: -1, total: -1)
            throw error
        }
    }

    private func transcribeChunks(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-chunks-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        // What was written down while the recording was still running.
        let heard = backend == .scribe
            ? HeardParts.load(from: fileURL.deletingLastPathComponent(), channel: channel,
                              fitting: SpeechChunker.duration(of: fileURL))
            : HeardParts()
        let chunks: [SpeechChunker.Chunk]
        do {
            chunks = try SpeechChunker.export(fileURL, into: tempDir, from: heard.seconds, index: heard.parts.count)
        } catch {
            throw OpenAITranscriptionError.chunking(error.localizedDescription)
        }

        // The words of each chunk, and whether somebody has checked them. All
        // of it at once: each chunk is corrected as soon as the words before it
        // are there, not when the last one is.
        var words = [Transcript?](repeating: nil, count: chunks.count)
        var corrected = [[Transcript.Segment]?](repeating: nil, count: chunks.count)
        var second = [SecondHearing?](repeating: nil, count: chunks.count)
        try await withThrowingTaskGroup(of: Step.self) { group in
            var next = 0, uploading = 0, correcting = 0
            var asked = Set<Int>()
            TranscriptionProgress.report(file: fileURL, done: heard.parts.count, total: heard.parts.count + chunks.count)
            while true {
                while uploading < Self.maxConcurrentUploads, next < chunks.count {
                    let index = next
                    next += 1
                    uploading += 1
                    group.addTask { .words(index, try await transcribe(chunks[index], channel: channel, hints: hints)) }
                }
                for index in chunks.indices where corrector != nil && correcting < Self.maxConcurrentCorrections {
                    guard !asked.contains(index), let mine = words[index], !mine.segments.isEmpty,
                          let first = heard.parts.isEmpty ? words[0]?.segments : heard.segments,
                          let before = index == 0 ? heard.segments : words[index - 1]?.segments else { continue }
                    asked.insert(index)
                    correcting += 1
                    let context = CorrectionContext(first: first, before: before)
                    group.addTask {
                        .corrected(index, try await correct(mine.segments, context: context, hints: hints))
                    }
                }
                guard let step = try await group.next() else { return }
                switch step {
                case .words(let index, let transcript):
                    uploading -= 1
                    words[index] = transcript
                    if isHardToHear(transcript) {
                        group.addTask {
                            .heardAgain(index, try await hearAgain(chunks[index], channel: channel, hints: hints))
                        }
                    }
                    TranscriptionProgress.report(file: fileURL,
                                                 done: heard.parts.count + words.count { $0 != nil },
                                                 total: heard.parts.count + chunks.count)
                case .corrected(let index, let segments):
                    correcting -= 1
                    corrected[index] = segments
                case .heardAgain(let index, let hearing):
                    second[index] = hearing
                }
            }
        }

        // Logged once per channel with the whole duration, not per chunk —
        // billing follows the audio, so counting chunks would inflate it.
        logAudio(channel, seconds: chunks.reduce(0) { $0 + $1.duration })
        let languages = heard.parts.map(\.languageCode) + words.map { $0?.languageCode }
        return Transcript(channel: channel,
                          segments: heard.segments + chunks.indices.flatMap { corrected[$0] ?? words[$0]?.segments ?? [] },
                          languageCode: languages.compactMap { $0 }.first { !$0.isEmpty },
                          secondHearings: heard.parts.compactMap(\.second) + second.compactMap { $0 })
    }

    private enum Step: Sendable {
        case words(Int, Transcript)
        case corrected(Int, [Transcript.Segment])
        case heardAgain(Int, SecondHearing?)
    }

    // MARK: - Listening again

    /// Only the microphone: a call's other side arrives clean, and nobody
    /// compares it.
    private func isHardToHear(_ transcript: Transcript) -> Bool {
        listensTwice && transcript.channel == .microphone && !transcript.segments.isEmpty && (transcript.doubt ?? 0) >= Self.hardToHear
    }

    /// The same chunk in the words of the older model. The transcript is there
    /// without it, so a failure is only written down.
    private func hearAgain(_ chunk: SpeechChunker.Chunk, channel: CaptureChannel,
                           hints: TranscriptHints) async throws -> SecondHearing? {
        var older = self
        older.model = Self.secondScribeModel
        do {
            let transcript = try await older.transcribe(chunk, channel: channel, hints: hints, retries: [.seconds(2), .seconds(6)])
            older.logAudio(channel, seconds: chunk.duration)
            guard !transcript.segments.isEmpty else { return nil }
            return SecondHearing(start: SpeechChunker.recordingTime(SpeechChunker.leadIn, in: chunk),
                                 end: SpeechChunker.recordingTime(SpeechChunker.leadIn + chunk.duration, in: chunk),
                                 segments: transcript.segments)
        } catch {
            try Task.checkCancellation()
            log?("second hearing: failed, \(error.localizedDescription)")
            return nil
        }
    }

    /// The next finished part of a recording that is still running, transcribed
    /// and corrected. Nil while there isn't enough audio for one.
    /// - Parameter sources: the recording's files in order.
    func next(in sources: [URL], channel: CaptureChannel, hints: TranscriptHints,
              after heard: HeardParts) async throws -> HeardParts.Part? {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-chunks-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let chunk: SpeechChunker.Chunk
        do {
            guard let next = try SpeechChunker.next(in: sources, from: heard.seconds, index: heard.parts.count,
                                                    into: folder) else { return nil }
            chunk = next
        } catch {
            throw OpenAITranscriptionError.chunking(error.localizedDescription)
        }
        var part = HeardParts.Part(duration: chunk.duration, segments: [])
        // Exact zeros, from a dead or virtual input. There is nothing to send.
        guard chunk.windowRMS.contains(where: { $0 > 0 }) else { return part }
        let transcript = try await transcribe(chunk, channel: channel, hints: hints)
        logAudio(channel, seconds: chunk.duration)
        part.languageCode = transcript.languageCode
        part.segments = transcript.segments
        async let second = isHardToHear(transcript) ? hearAgain(chunk, channel: channel, hints: hints) : nil
        if corrector != nil, !part.segments.isEmpty {
            let context = CorrectionContext(first: heard.parts.isEmpty ? part.segments : heard.segments,
                                            before: heard.segments)
            part.segments = try await correct(part.segments, context: context, hints: hints)
        }
        part.second = try await second
        return part
    }

    /// Correction is polish, never a reason to lose the words: a chunk that
    /// can't be corrected stays as it was heard.
    private func correct(_ segments: [Transcript.Segment], context: CorrectionContext,
                         hints: TranscriptHints) async throws -> [Transcript.Segment] {
        guard let corrector else { return segments }
        do {
            let corrected = try await corrector.correct(segments, context: context, hints: hints)
            guard corrected.count == segments.count else {
                log?("correct: \(corrected.count) segments back for \(segments.count), keeping original")
                return segments
            }
            return corrected
        } catch {
            try Task.checkCancellation()
            log?("correct: failed — \(error.localizedDescription), keeping original")
            return segments
        }
    }

    /// One chunk's words, in recording time.
    private func transcribe(_ chunk: SpeechChunker.Chunk, channel: CaptureChannel, hints: TranscriptHints,
                            retries: [Duration] = Self.retryDelays) async throws -> Transcript {
        let scribe = backend == .scribe
        var transcript: Transcript
        do {
            transcript = try await withTransientRetry(delays: retries) {
                try await transcribeSingle(fileURL: chunk.url, channel: channel,
                                           language: scribe ? nil : Self.resolvedLanguage(hints),
                                           prompt: scribe ? nil : Self.promptHint(hints),
                                           keyterms: scribe ? Self.keyterms(hints) : [],
                                           seconds: chunk.duration, fingerprint: chunk.fingerprint)
            }
            // The gap pass exists to recover what a Korean-pinned whisper
            // drops; Scribe never pins a language.
            if !scribe {
                transcript.segments = await fillGaps(in: transcript.segments, chunk: chunk, channel: channel)
            }
        } catch OpenAITranscriptionError.repetitionLoop where loopFallback != nil {
            // Only this chunk goes to the next engine; its times are
            // chunk-file times like whisper's.
            transcript = try await loopFallback!.transcribe(fileURL: chunk.url, channel: channel, hints: hints)
        }
        transcript.segments = transcript.segments.map { segment in
            let start = SpeechChunker.recordingTime(segment.start, in: chunk)
            return Transcript.Segment(
                text: segment.text, start: start,
                end: max(start, SpeechChunker.recordingTime(segment.end, in: chunk)),
                confidence: segment.confidence,
                speakerLabel: segment.speakerLabel.map { "\(chunk.index + 1)/\($0)" },
                words: segment.words.map {
                    let start = SpeechChunker.recordingTime($0.start, in: chunk)
                    return SpokenWord(text: $0.text, start: start,
                                      end: max(start, SpeechChunker.recordingTime($0.end, in: chunk)))
                })
        }
        return transcript
    }

    private func logAudio(_ channel: CaptureChannel, seconds: TimeInterval) {
        let provider = switch auth {
        case .arcaCloud: "arca-cloud"
        case .elevenLabsKey: "elevenlabs"
        case .openAIKey: "openai"
        }
        AIUsageLog.appendAudio(provider: provider, model: model, source: "transcribe-\(channel.rawValue)", seconds: seconds)
    }

    /// Re-transcribes, with no language hint, the stretches of `chunk` where
    /// there was speech and the hinted pass returned nothing (see
    /// `SpeechGaps`). Best-effort: a gap that fails stays a gap, the chunk's
    /// own transcript is never put at risk. Segments are in chunk-file time,
    /// like the ones they join.
    private func fillGaps(in segments: [Transcript.Segment], chunk: SpeechChunker.Chunk,
                          channel: CaptureChannel) async -> [Transcript.Segment] {
        let lead = SpeechChunker.leadIn
        let covered = segments.map { ($0.start - lead)...max($0.start - lead, $0.end - lead) }
        let regions = SpeechGaps.regions(windowRMS: chunk.windowRMS,
                                         windowSeconds: SpeechChunker.windowSeconds, covered: covered)
        guard !regions.isEmpty else { return segments }
        var result = segments
        // ponytail: a dozen per chunk bounds the extra requests on a noisy
        // recording; raise it if real meetings hit the cap.
        for (number, region) in regions.prefix(12).enumerated() {
            let clipStart = max(0, region.lowerBound - 0.3)
            let clipEnd = min(chunk.duration, region.upperBound + 0.3)
            let clip = chunk.url.deletingLastPathComponent()
                .appendingPathComponent("gap-\(chunk.index)-\(number).m4a")
            defer { try? FileManager.default.removeItem(at: clip) }
            guard (try? SpeechChunker.extractClip(from: chunk, start: clipStart, end: clipEnd, to: clip)) != nil,
                  let found = try? await withTransientRetry(delays: [.seconds(2), .seconds(6)], {
                      try await transcribeSingle(fileURL: clip, channel: channel, language: nil, prompt: nil,
                                                 keyterms: [], seconds: clipEnd - clipStart)
                  }) else { continue }
            for segment in found.segments {
                let text = segment.text.trimmingCharacters(in: .whitespacesAndNewlines)
                let start = clipStart + segment.start          // clip-file → chunk-file time
                let end = clipStart + segment.end
                let words = text.split(separator: " ").count
                guard !text.isEmpty,
                      end - start >= 0.6 || words >= 3,
                      start - lead <= region.upperBound,
                      !SpeechGaps.noisePhrases.contains(text.lowercased()),
                      !result.contains(where: { $0.text.contains(text) }) else { continue }
                result.append(Transcript.Segment(text: text, start: start, end: end,
                                                 confidence: segment.confidence,
                                                 speakerLabel: segment.speakerLabel))
            }
        }
        return result.sorted { $0.start < $1.start }
    }

    // The cache follows the effective form, not the raw hints. Both the
    // multipart encoder and this identity use the same resolved fields.
    struct ChunkRequestIdentity: Encodable {
        let endpoint: String
        let provider: String
        let channel: String
        let fingerprint: String
        let fields: [[String]]
    }

    func cacheKey(channel: CaptureChannel, fingerprint: String,
                  fields: [(String, String)]) -> UploadResultCache.Key? {
        guard let cacheAccountId, !cacheAccountId.isEmpty, !fingerprint.isEmpty,
              var url = URLComponents(url: endpoint, resolvingAgainstBaseURL: true),
              url.scheme?.lowercased() == "https", url.host != nil,
              url.user == nil, url.password == nil else { return nil }
        url.fragment = nil
        guard let endpointIdentity = url.string else { return nil }
        let provider = switch auth {
        case .arcaCloud: "arca-cloud"
        case .elevenLabsKey: "elevenlabs"
        case .openAIKey: "openai"
        }
        let identity = ChunkRequestIdentity(endpoint: endpointIdentity, provider: provider,
            channel: channel.rawValue, fingerprint: fingerprint, fields: fields.map { [$0.0, $0.1] })
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        guard let encoded = try? encoder.encode(identity) else { return nil }
        return UploadResultCache.Key(
            accountId: cacheAccountId, requestIdentity: encoded,
            recording: TranscriptionProgress.recording?.deletingLastPathComponent().lastPathComponent)
    }

    func requestFields(language: String?, prompt: String?, keyterms: [String],
                       seconds: TimeInterval) -> [(String, String)] {
        Self.formFields(model: model, language: language, prompt: prompt,
            engine: backend == .scribe ? "scribe" : nil, scribeDirect: auth == .elevenLabsKey,
            keyterms: keyterms, autoLanguageToken: auth == .arcaCloud && backend == .whisper ? "auto" : nil,
            audioSeconds: auth == .arcaCloud ? seconds : nil)
    }

    private func transcribeSingle(fileURL: URL, channel: CaptureChannel,
                                  language: String?, prompt: String?, keyterms: [String],
                                  seconds: TimeInterval, fingerprint: String? = nil) async throws -> Transcript {
        let fields = requestFields(language: language, prompt: prompt, keyterms: keyterms, seconds: seconds)
        let cacheKey = fingerprint.flatMap { self.cacheKey(channel: channel, fingerprint: $0, fields: fields) }
        if let cacheKey, let cached = uploadResultCache.load(cacheKey) {
            if let transcript = try? Self.decodeTranscript(from: cached, channel: channel,
                                                           rejectLoops: backend == .whisper) {
                return transcript
            }
            uploadResultCache.remove(cacheKey)
        }
        if minutes.areUsedUp {
            throw OpenAITranscriptionError.api(status: 402, message: "This month's minutes are used up.")
        }
        let asked = Date.now
        let boundary = "arca-\(UUID().uuidString)"

        var request = URLRequest(url: endpoint)
        request.httpMethod = "POST"
        // A five-minute chunk normally comes back in 10–30 s. Whisper does
        // occasionally stall on one request (measured: 4 minutes for a clip
        // that took 3 s on the next try), and a retry is faster than waiting.
        request.timeoutInterval = 120
        switch auth {
        case .openAIKey: request.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")
        case .arcaCloud: request.setValue(apiKey, forHTTPHeaderField: "x-api-key")
        case .elevenLabsKey: request.setValue(apiKey, forHTTPHeaderField: "xi-api-key")
        }
        request.setValue("multipart/form-data; boundary=\(boundary)", forHTTPHeaderField: "Content-Type")

        // Streamed to disk, never assembled in memory — see writeMultipartFile.
        let bodyFile = try Self.writeMultipartFile(boundary: boundary, audioURL: fileURL, fields: fields)
        defer { try? FileManager.default.removeItem(at: bodyFile) }

        let (data, response): (Data, URLResponse)
        do {
            #if os(macOS)
            if auth == .arcaCloud, urlSession === URLSession.shared,
               let protected = try await ArcaCloudProofTransport.uploadTranscription(request, bodyFile: bodyFile) {
                (data, response) = protected
            } else {
                (data, response) = try await uploadFile(urlSession, for: request, bodyFile: bodyFile, cacheKey: cacheKey)
            }
            #else
            // Only the provider-scoped grant travels with an iOS background
            // upload; a reusable device credential must never be attached.
            (data, response) = try await uploadFile(urlSession, for: request, bodyFile: bodyFile, cacheKey: cacheKey)
            #endif
        } catch {
            if error is CancellationError || (error as? URLError)?.code == .cancelled { throw CancellationError() }
            throw OpenAITranscriptionError.transport(error)
        }

        guard let http = response as? HTTPURLResponse else {
            throw OpenAITranscriptionError.invalidResponse
        }
        guard (200..<300).contains(http.statusCode) else {
            let error = OpenAITranscriptionError.api(status: http.statusCode, message: Self.apiErrorMessage(from: data))
            if auth == .arcaCloud, error.isMonthlyLimit {
                minutes.ranOut()
                TranscriptionProgress.answered(.monthlyLimit(asked: asked))
            }
            throw error
        }

        let transcript = try Self.decodeTranscript(from: data, channel: channel, rejectLoops: backend == .whisper)
        if let cacheKey { uploadResultCache.store(data, for: cacheKey) }
        // Not for a gap's clip, which has no fingerprint and isn't kept.
        if fingerprint != nil { TranscriptionProgress.answered(.words) }
        return transcript
    }

    // MARK: - Request building

    /// The language actually sent. Whisper's failure mode without a hint is not
    /// a worse guess but a different language entirely, so there is always one.
    public static func resolvedLanguage(_ hints: TranscriptHints) -> String {
        let hint = hints.languageCodes.first?.trimmingCharacters(in: .whitespaces) ?? ""
        return hint.isEmpty ? fallbackLanguage : hint
    }

    /// Attendee names and jargon, handed to whisper as a decoding prompt so it
    /// spells them the way the meeting does. These were already collected for
    /// this purpose and then dropped on the floor. Whisper only reads ~224
    /// tokens of prompt, so the list is truncated rather than sent whole.
    public static func promptHint(_ hints: TranscriptHints) -> String? {
        let vocabulary = hints.vocabulary
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        var parts: [String] = []
        if !vocabulary.isEmpty {
            parts.append(String(vocabulary.joined(separator: ", ").prefix(300)))
        }
        // Whisper reads the prompt as the text that came before, and copies its
        // style. Korean meetings are full of English product words; a prompt
        // that already mixes the two keeps them in Latin letters instead of
        // turning "TestFlight" into "테스트 플라이트".
        if resolvedLanguage(hints) == "ko" {
            parts.append(koreanStyleSeed)
        }
        return parts.isEmpty ? nil : parts.joined(separator: ". ")
    }

    /// Scribe `keyterms`: the meeting's names first, then the memory glossary.
    /// Scribe rejects the whole request over 100 terms, or a term of 50+
    /// characters or more than 5 words, so the list is cut to fit.
    public static func keyterms(_ hints: TranscriptHints) -> [String] {
        var seen = Set<String>()
        var terms: [String] = []
        for raw in hints.vocabulary + hints.keyterms {
            let term = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !term.isEmpty, term.count < 50, term.split(separator: " ").count <= 5,
                  seen.insert(term).inserted else { continue }
            terms.append(term)
            if terms.count == 100 { break }
        }
        return terms
    }

    public static let koreanStyleSeed = "네, 그럼 다음 주 미팅 전에 TestFlight 빌드랑 API 문서 정리해서 Slack에 공유할게요."

    /// Form fields sent alongside the audio part.
    ///
    /// `temperature=0` matters as much as the model choice: sampling is what
    /// produces whisper's repetition loops on quiet passages.
    public static func formFields(model: String, language: String?, prompt: String?,
                                  engine: String? = nil, scribeDirect: Bool = false,
                                  keyterms: [String] = [],
                                  autoLanguageToken: String? = nil,
                                  audioSeconds: TimeInterval? = nil) -> [(String, String)] {
        if engine != nil, scribeDirect {
            // ElevenLabs itself: the request ARCA Cloud's route makes.
            return [("model_id", model), ("diarize", "true"), ("timestamps_granularity", "word"),
                    ("tag_audio_events", "false")] + keyterms.map { ("keyterms", $0) }
        }
        if let engine {
            // ARCA Cloud's Scribe path: language, prompt and decoding knobs
            // are whisper's; Scribe gets the terms instead.
            var fields: [(String, String)] = [("model", model), ("engine", engine)]
            if let audioSeconds {
                fields.append(("audioSeconds", String(format: "%.1f", audioSeconds)))
            }
            fields += keyterms.map { ("keyterms", $0) }
            return fields
        }
        var fields: [(String, String)] = [
            ("model", model),
            ("response_format", "verbose_json"),
            ("temperature", "0"),
        ]
        if let language = language ?? autoLanguageToken {
            fields.append(("language", language))
        }
        if let audioSeconds {
            fields.append(("audioSeconds", String(format: "%.1f", audioSeconds)))
        }
        if let prompt, !prompt.isEmpty {
            fields.append(("prompt", prompt))
        }
        return fields
    }

    /// Writes the whole multipart payload to a temp file and returns its URL.
    /// The caller owns the file and must delete it.
    ///
    /// The audio is copied through a 1MB window instead of being loaded with
    /// `Data(contentsOf:)` and then copied again into a `Data` body. Those two
    /// copies plus URLSession's own made a multi-hour recording cost ~2.5× the
    /// file size in RAM at the moment of upload, which is what iOS was killing
    /// the app for. Peak is now one buffer, and the payload lives on disk.
    public static func writeMultipartFile(
        boundary: String,
        audioURL: URL,
        model: String,
        language: String?,
        prompt: String?,
        engine: String? = nil,
        scribeDirect: Bool = false,
        keyterms: [String] = [],
        autoLanguageToken: String? = nil,
        audioSeconds: TimeInterval? = nil
    ) throws -> URL {
        try writeMultipartFile(boundary: boundary, audioURL: audioURL,
            fields: formFields(model: model, language: language, prompt: prompt,
                engine: engine, scribeDirect: scribeDirect, keyterms: keyterms,
                autoLanguageToken: autoLanguageToken, audioSeconds: audioSeconds))
    }

    private static func writeMultipartFile(boundary: String, audioURL: URL, fields: [(String, String)]) throws -> URL {
        let fileName = audioURL.lastPathComponent
        var prologue = Data()
        for (name, value) in fields {
            prologue.appendString("--\(boundary)\r\n")
            prologue.appendString("Content-Disposition: form-data; name=\"\(name)\"\r\n\r\n")
            prologue.appendString("\(value)\r\n")
        }
        prologue.appendString("--\(boundary)\r\n")
        prologue.appendString("Content-Disposition: form-data; name=\"file\"; filename=\"\(fileName)\"\r\n")
        prologue.appendString("Content-Type: \(mimeType(for: fileName))\r\n\r\n")

        var epilogue = Data()
        epilogue.appendString("\r\n--\(boundary)--\r\n")

        let destination = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-upload-\(UUID().uuidString).multipart")
        guard FileManager.default.createFile(atPath: destination.path, contents: nil) else {
            throw OpenAITranscriptionError.chunking("Could not open a temporary file for the upload body.")
        }
        do {
            let output = try FileHandle(forWritingTo: destination)
            defer { try? output.close() }
            let input = try FileHandle(forReadingFrom: audioURL)
            defer { try? input.close() }

            try output.write(contentsOf: prologue)
            while let chunk = try input.read(upToCount: copyBufferBytes), !chunk.isEmpty {
                try output.write(contentsOf: chunk)
            }
            try output.write(contentsOf: epilogue)
        } catch {
            try? FileManager.default.removeItem(at: destination)
            throw error
        }
        return destination
    }

    private static func mimeType(for fileName: String) -> String {
        switch (fileName as NSString).pathExtension.lowercased() {
        case "wav": return "audio/wav"
        case "mp3": return "audio/mpeg"
        case "m4a": return "audio/mp4"
        case "mp4": return "audio/mp4"
        case "webm": return "audio/webm"
        case "flac": return "audio/flac"
        case "ogg": return "audio/ogg"
        default: return "application/octet-stream"
        }
    }

    // MARK: - Response decoding

    /// A top-level object with a `segments` array; each segment carries
    /// `start`, `end`, `text`, and — only from a diarizing model — `speaker`.
    /// Whisper's `verbose_json` and the diarized shape agree on everything
    /// else, so one decoder covers both and a missing speaker just means the
    /// channel has a single voice.
    struct DiarizedResponse: Decodable {
        struct Segment: Decodable {
            var text: String
            var start: Double?
            var end: Double?
            var speaker: String?
            /// When each word was said; not every server says it.
            var words: [Word]?
        }
        /// ElevenLabs' own shape, when Scribe is called directly.
        struct Word: Decodable {
            var text: String
            var start: Double?
            var end: Double?
            var type: String?
            var speaker_id: String?
            /// How sure the model is of the word: 0 is certain.
            var logprob: Double?
        }
        var task: String?
        var language: String?
        var language_code: String?
        var text: String?
        var segments: [Segment]?
        var words: [Word]?
    }

    /// - Parameter rejectLoops: throw `.repetitionLoop` when the result is a
    ///   whisper loop (`isRepetitionLoop`), before any of it is collapsed.
    public static func decodeTranscript(from data: Data, channel: CaptureChannel,
                                        rejectLoops: Bool = false) throws -> Transcript {
        let decoded: DiarizedResponse
        do {
            decoded = try JSONDecoder().decode(DiarizedResponse.self, from: data)
        } catch {
            throw OpenAITranscriptionError.decoding(error)
        }

        let segments: [Transcript.Segment] = decoded.segments == nil && decoded.words != nil
            ? scribeSegments(decoded.words ?? [])
            : (decoded.segments ?? []).map { seg in
            Transcript.Segment(
                text: seg.text,
                start: seg.start ?? 0,
                end: seg.end ?? seg.start ?? 0,
                confidence: nil,
                speakerLabel: seg.speaker,
                words: spokenWords(seg.words ?? [])
            )
        }
        if rejectLoops, isRepetitionLoop(segments) { throw OpenAITranscriptionError.repetitionLoop }
        return Transcript(channel: channel, segments: dropHallucinatedRepeats(segments),
                          languageCode: decoded.language ?? decoded.language_code,
                          doubt: doubt(decoded.words ?? []))
    }

    /// The share of the words the model wasn't sure of.
    static func doubt(_ words: [DiarizedResponse.Word]) -> Double? {
        let sure = words.filter { $0.type == nil || $0.type == "word" }.compactMap(\.logprob)
        guard !sure.isEmpty else { return nil }
        return Double(sure.count { $0 < unsureWord }) / Double(sure.count)
    }

    /// Scribe's word list → segments, as `lib/transcription/scribe-segments.ts`
    /// does for ARCA Cloud: a segment ends at a speaker change, a pause over
    /// 0.8 s, or a sentence end, so one line never spans two voices.
    static func scribeSegments(_ words: [DiarizedResponse.Word]) -> [Transcript.Segment] {
        var segments: [Transcript.Segment] = []
        /// The words of each segment as they came, spaces among them.
        var parts: [[DiarizedResponse.Word]] = []
        for word in words {
            guard word.type == nil || word.type == "word" else {
                if word.type == "spacing", !segments.isEmpty {
                    segments[segments.count - 1].text += word.text
                    parts[parts.count - 1].append(word)
                }
                continue
            }
            let speaker = word.speaker_id ?? "speaker_0"
            let start = word.start ?? segments.last?.end ?? 0
            let end = word.end ?? start
            if let last = segments.last, last.speakerLabel == speaker, start - last.end <= 0.8,
               !".?!。？！".contains(last.text.trimmingCharacters(in: .whitespaces).last ?? " ") {
                segments[segments.count - 1].text += word.text
                segments[segments.count - 1].end = end
                parts[parts.count - 1].append(word)
            } else {
                segments.append(Transcript.Segment(text: word.text, start: start, end: end, speakerLabel: speaker))
                parts.append([word])
            }
        }
        return zip(segments, parts).compactMap { segment, words in
            var trimmed = segment
            trimmed.text = segment.text.trimmingCharacters(in: .whitespacesAndNewlines)
            trimmed.words = spokenWords(words)
            return trimmed.text.isEmpty ? nil : trimmed
        }
    }

    /// The words between two spaces are one: Scribe hands out Japanese and
    /// Chinese in smaller pieces than the text is written in.
    private static func spokenWords(_ words: [DiarizedResponse.Word]) -> [SpokenWord] {
        var spoken: [SpokenWord] = []
        var goesOn = false
        for word in words {
            guard word.type == nil || word.type == "word", let start = word.start, let end = word.end else {
                goesOn = false
                continue
            }
            // A server that leaves the spaces out sends whole words.
            if goesOn, word.type == "word" {
                spoken[spoken.count - 1].text += word.text
                spoken[spoken.count - 1].end = max(end, spoken[spoken.count - 1].end)
            } else {
                spoken.append(SpokenWord(text: word.text, start: start, end: max(start, end)))
            }
            goesOn = true
        }
        return spoken
    }

    // MARK: - Hallucination filtering

    /// Whisper-family models (this one included) hallucinate filler text on
    /// silence or low-energy audio — a lull in the conversation comes back as
    /// the same short phrase ("you", "감사합니다") repeated segment after
    /// segment at regular intervals, or as one segment whose text is a single
    /// phrase looping dozens of times. Neither pattern occurs in real speech,
    /// so both get collapsed to a single instance rather than spammed verbatim
    /// into the transcript and, from there, into the meeting summary.
    static func dropHallucinatedRepeats(_ segments: [Transcript.Segment]) -> [Transcript.Segment] {
        var result: [Transcript.Segment] = []
        var run: [Transcript.Segment] = []

        func flushRun() {
            guard let first = run.first else { return }
            if run.count >= 3 {
                // Keep one copy, spanning the whole run's time — the silence
                // happened, but there's no reason to say "you" nine times.
                var collapsed = first
                collapsed.end = run.last!.end
                result.append(collapsed)
            } else {
                result.append(contentsOf: run)
            }
            run.removeAll()
        }

        for rawSegment in segments {
            var segment = rawSegment
            segment.text = collapseInternalRepeat(segment.text)
            let normalized = segment.text.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            let runNormalized = run.first?.text.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            // Same speaker too — two different speakers trading the same short
            // reply ("네" / "네") is a real exchange, not a hallucination loop.
            if !normalized.isEmpty, normalized == runNormalized, segment.speakerLabel == run.first?.speakerLabel {
                run.append(segment)
            } else {
                flushRun()
                run = [segment]
            }
        }
        flushRun()
        return result
    }

    /// ponytail: 0.3 — share of a chunk's words that are repeats of its most
    /// common 4-word run (one copy excused). On 1,476 five-minute windows of
    /// stored transcripts every window at or above it was a loop ("I I I",
    /// "아 아 아", session 302's "그리고 우리는 웹브라우저를 공부합니다." ×180);
    /// real speech topped out near 0.25. Retune against new false positives.
    static let loopShareLimit = 0.3

    /// Whether whisper's result for one chunk is a repetition loop: one phrase
    /// looped until the output budget ran out. Counted over words, not
    /// segments or sentences, because whisper splits a loop at shifting
    /// boundaries ("…공부합니다. 그리고 우리는" / "웹브라우저를 공부합니다.")
    /// that `dropHallucinatedRepeats` can't match up.
    static func isRepetitionLoop(_ segments: [Transcript.Segment]) -> Bool {
        let words = segments.flatMap { $0.text.lowercased().split { $0.isWhitespace || $0.isPunctuation } }
        guard words.count > 4 else { return false }
        let grams = (0...(words.count - 4)).map { Array(words[$0..<$0 + 4]) }
        var counts: [[Substring]: Int] = [:]
        for gram in grams { counts[gram, default: 0] += 1 }
        guard let top = counts.max(by: { $0.value < $1.value })?.key else { return false }
        var covered = Set<Int>()
        for (index, gram) in grams.enumerated() where gram == top { covered.formUnion(index..<index + 4) }
        return Double(covered.count - 4) >= loopShareLimit * Double(words.count)
    }

    /// A single segment can itself be a hallucination loop — the same short
    /// sentence repeated until the model's output budget runs out. Detect a
    /// sentence that accounts for at least half the segment and occurs 4+
    /// times, and collapse it to one copy.
    static func collapseInternalRepeat(_ text: String) -> String {
        let sentences = text
            .split(whereSeparator: { ".!?。".contains($0) })
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        guard sentences.count >= 4 else { return text }

        var counts: [String: Int] = [:]
        for sentence in sentences { counts[sentence, default: 0] += 1 }
        guard let (phrase, count) = counts.max(by: { $0.value < $1.value }),
              count >= 4, count * 2 >= sentences.count else {
            return text
        }
        return phrase.hasSuffix(".") || phrase.hasSuffix("!") || phrase.hasSuffix("?") || phrase.hasSuffix("。")
            ? phrase : phrase + "."
    }

    // MARK: - Errors

    /// OpenAI error bodies are `{"error": {"message": "...", ...}}`. Fall back to
    /// the raw body if that shape is absent.
    public static func apiErrorMessage(from data: Data) -> String {
        struct ErrorEnvelope: Decodable {
            struct APIError: Decodable { var message: String? }
            var error: APIError?
        }
        if let envelope = try? JSONDecoder().decode(ErrorEnvelope.self, from: data),
           let message = envelope.error?.message, !message.isEmpty {
            return message
        }
        if let raw = String(data: data, encoding: .utf8), !raw.isEmpty {
            return raw
        }
        return "Unknown error."
    }
}

/// LocalizedError conformance matters: FinalPassRunner stores
/// `error.localizedDescription`, which without it collapses to the useless
/// "(Transcribe.OpenAITranscriptionError error 2.)".
public enum OpenAITranscriptionError: Error, CustomStringConvertible, LocalizedError, TransientError {
    case transport(Error)
    case invalidResponse
    case api(status: Int, message: String)
    case decoding(Error)
    case chunking(String)
    /// Whisper looped one phrase over the chunk (`isRepetitionLoop`).
    case repetitionLoop

    public var description: String {
        switch self {
        case .transport(let error):
            return "Network error contacting cloud transcription: \(error.localizedDescription)"
        case .invalidResponse:
            return "Cloud transcription returned a response that was not HTTP."
        case .api(let status, let message):
            return "Cloud transcription failed (HTTP \(status)): \(message)"
        case .decoding(let error):
            return "Could not parse the cloud transcription response: \(error.localizedDescription)"
        case .chunking(let message):
            return "Could not split the recording for transcription: \(message)"
        case .repetitionLoop:
            return "Cloud transcription returned one phrase repeated over the audio (a whisper loop)."
        }
    }

    public var errorDescription: String? { description }

    /// ARCA Cloud's "this month's minutes are used up".
    public var isMonthlyLimit: Bool {
        if case .api(status: 402, _) = self { true } else { false }
    }

    public var isTransient: Bool {
        switch self {
        case .transport(let error): return isTransientTransportError(error)
        case .api(let status, _): return isTransientHTTPStatus(status)
        case .invalidResponse, .decoding, .chunking, .repetitionLoop: return false
        }
    }
}

/// Whether ARCA Cloud has minutes left this month. The engines of a pass share
/// one, so whisper doesn't send the same audio to hear what Scribe was just told.
public final class CloudMinutes: Sendable {
    private let usedUp: Mutex<Bool>

    public init(usedUp: Bool = false) { self.usedUp = Mutex(usedUp) }

    var areUsedUp: Bool { usedUp.withLock { $0 } }
    func ranOut() { usedUp.withLock { $0 = true } }
}

private extension Data {
    mutating func appendString(_ string: String) {
        if let data = string.data(using: .utf8) {
            append(data)
        }
    }
}

extension OpenAIDiarizedTranscriber {
    /// The final pass's two cloud engines. Scribe always leads when it can
    /// run — the user's own ElevenLabs key first, else ARCA Cloud on the
    /// invite — even for someone with their own OpenAI key: whisper-1 pinned
    /// to Korean translated English speech into Korean and looped one
    /// sentence ~180 times (session 302, 2026-11-01). Whisper, on the user's
    /// key else the invite, is only the fallback, and a looped whisper chunk
    /// goes to `loopFallback`. `minutesUsedUp` is about ARCA Cloud only: a key
    /// of the user's own goes on working.
    public static func cloudEngines(openAIKey: String?, elevenLabsKey: String?, inviteToken: String?,
                                    arcaCloudURL: URL, loopFallback: (any FinalTranscriber)? = nil,
                                    cacheAccountId: String? = nil, minutesUsedUp: Bool = false,
                                    corrector: (any TranscriptCorrector)? = nil, listensTwice: Bool = false,
                                    urlSession: URLSession = .shared,
                                    log: (@Sendable (String) -> Void)? = nil)
        -> (scribe: OpenAIDiarizedTranscriber?, whisper: OpenAIDiarizedTranscriber?) {
        func present(_ value: String?) -> String? { value?.isEmpty == false ? value : nil }
        let minutes = CloudMinutes(usedUp: minutesUsedUp)
        let scribe: OpenAIDiarizedTranscriber?
        if let key = present(elevenLabsKey) {
            scribe = OpenAIDiarizedTranscriber(apiKey: key, endpoint: elevenLabsURL, auth: .elevenLabsKey,
                                               backend: .scribe, urlSession: urlSession,
                                               cacheAccountId: cacheAccountId, corrector: corrector,
                                               listensTwice: listensTwice, log: log)
        } else if let invite = present(inviteToken) {
            scribe = OpenAIDiarizedTranscriber(apiKey: invite, endpoint: arcaCloudURL, auth: .arcaCloud,
                                               backend: .scribe, urlSession: urlSession,
                                               cacheAccountId: cacheAccountId, minutes: minutes,
                                               corrector: corrector, log: log)
        } else {
            scribe = nil
        }
        let whisper: OpenAIDiarizedTranscriber?
        if let key = present(openAIKey) {
            whisper = OpenAIDiarizedTranscriber(apiKey: key, loopFallback: loopFallback, cacheAccountId: cacheAccountId)
        } else if let invite = present(inviteToken) {
            whisper = OpenAIDiarizedTranscriber(apiKey: invite, endpoint: arcaCloudURL, auth: .arcaCloud,
                                                loopFallback: loopFallback, cacheAccountId: cacheAccountId,
                                                minutes: minutes)
        } else {
            whisper = nil
        }
        return (scribe, whisper)
    }
}
