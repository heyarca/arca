import AVFoundation
import Foundation
import Testing
import Synchronization
import ArcaVoiceCore
import ArcaVoiceKit
@testable import Transcribe

struct CohereTranscriberTests {
    private let rate = 16_000

    private func audio(_ samples: [Float], at time: Double) throws -> CapturedBuffer {
        let format = try #require(AVAudioFormat(standardFormatWithSampleRate: Double(rate), channels: 1))
        let pcm = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(samples.count)))
        pcm.frameLength = pcm.frameCapacity
        let dest = try #require(pcm.floatChannelData?[0])
        dest.update(from: samples, count: samples.count)
        return CapturedBuffer(channel: .microphone, buffer: pcm, elapsed: time)
    }

    private func results(_ input: [CapturedBuffer], using recognizer: CohereTranscriber) async throws -> [LiveSegment] {
        let (stream, push) = AsyncStream<CapturedBuffer>.makeStream()
        for buffer in input { push.yield(buffer) }
        push.finish()
        var events = [LiveSegment]()
        for try await event in recognizer.transcribe(stream, channel: .microphone, locale: Locale(identifier: "ko-KR")) {
            events.append(event)
        }
        return events
    }

    @Test func liveEditsOneLineAndCommitsTheLastWordsOnStop() async throws {
        let recognizer = CohereTranscriber(language: "auto") { samples, language in
            #expect(language == "auto")
            return "words \(samples.count)"
        }
        let input = try (0..<33).map { try audio([Float](repeating: 0.1, count: 1600), at: Double($0) / 10) }
        let events = try await results(input, using: recognizer)
        #expect(events.filter(\.isVolatile).count >= 2)
        #expect(Set(events.map(\.id)).count == 1)
        #expect(events.filter { !$0.isVolatile }.count == 1)
        #expect(events.last?.text == "words 52800")
        #expect(events.last?.end == 3.3)
    }

    @Test func boundedWindowsCoverContinuousSpeechOnce() async throws {
        let recognizer = CohereTranscriber(language: "ko-KR") { samples, language in
            #expect(language == "ko")
            #expect(samples.count <= 20 * 16_000)
            return String(samples.count)
        }
        let input = try (0..<51).map { try audio([Float](repeating: 0.07, count: rate), at: Double($0)) }
        let events = try await results(input, using: recognizer).filter { !$0.isVolatile }
        #expect(events.count >= 3)
        #expect(Set(events.map(\.id)).count == events.count)
        #expect(events.compactMap { Int($0.text) }.reduce(0, +) == 51 * rate)
        for (first, second) in zip(events, events.dropFirst()) {
            #expect(abs(first.end - second.start) < 0.0001)
        }
    }

    /// Somebody who talks on without a pause used to be cut off at exactly 16
    /// seconds, in the middle of a word.
    @Test func aLongSentenceIsCutWhereItIsQuietest() async throws {
        let recognizer = CohereTranscriber(language: "ko-KR") { samples, _ in String(samples.count) }
        var speech = [Float](repeating: 0.07, count: 20 * rate)
        // A breath between two words, too short to count as a pause.
        for index in (14 * rate)..<(14 * rate + rate / 5) { speech[index] = 0.01 }
        let input = try (0..<20).map { try audio(Array(speech[($0 * rate)..<(($0 + 1) * rate)]), at: Double($0)) }
        let events = try await results(input, using: recognizer).filter { !$0.isVolatile }
        #expect(events.count == 2)
        let cut = try #require(events.first).end
        #expect((14...14.2).contains(cut), "\(cut)")
        #expect(abs(try #require(events.last).start - cut) < 0.0001)
        #expect(events.compactMap { Int($0.text) }.reduce(0, +) == 20 * rate, "nothing is lost, nothing heard twice")
    }

    @Test func silenceDoesNotInvokeModelAndGapsKeepTheirRealClock() async throws {
        let voice = [Float](repeating: 0.0006, count: 8_000)
        let silence = [Float](repeating: 0, count: rate * 2)
        let recognizer = CohereTranscriber(language: "en-US") { samples, language in
            #expect(language == "en")
            #expect(samples.max() ?? 0 > 0.01)
            return "speech"
        }
        let blank = try await results([audio(silence, at: 0)], using: recognizer)
        #expect(blank.isEmpty)
        let events = try await results([audio(voice, at: 1.25), audio(voice, at: 9), audio(silence, at: 9.5),
                                        audio(voice, at: 11.5)], using: recognizer).filter { !$0.isVolatile }
        #expect(events.count == 3)
        #expect(events.first?.start == 1.25)
        #expect(events.first?.end == 1.75)
        #expect(events.dropFirst().first?.start == 9)
        #expect(events.last?.end == 12)
    }

    @Test func filePassIgnoresCloudHintAndReadsPastPauses() async throws {
        let location = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).caf")
        defer { try? FileManager.default.removeItem(at: location) }
        let voice = [Float](repeating: 0.03, count: 40_000)
        let buffer = try audio(voice + [Float](repeating: 0, count: rate) + voice, at: 0).buffer
        let file = try AVAudioFile(forWriting: location, settings: buffer.format.settings)
        try file.write(from: buffer)
        file.close()
        let recognizer = CohereTranscriber(language: "auto") { _, language in
            #expect(language == "auto")
            return "  saved  "
        }
        let transcript = try await recognizer.transcribe(fileURL: location, channel: .microphone,
                                                         hints: TranscriptHints(languageCodes: ["ko"]))
        #expect(transcript.segments.map(\.text) == ["saved", "saved"])
        #expect(transcript.languageCode == nil)
        #expect(transcript.segments.last?.end == 6)
    }

    /// Words count from the start of the recording, also behind a pause and
    /// behind the silence put around a sound that may be a breath.
    @Test func wordsKeepTheirPlaceInTheRecording() async throws {
        let voice = [Float](repeating: 0.03, count: 40_000), pause = [Float](repeating: 0, count: rate / 2)
        let location = try saved(voice + pause + breath(seconds: 0.4, level: 0.01))
        defer { try? FileManager.default.removeItem(at: location) }
        let recognizer = CohereTranscriber(language: "en") { samples, _, timed in
            #expect(timed)
            let padded = samples.prefix(8_000).allSatisfy { $0 == 0 }
            return CohereReply(text: "one two", words: [
                SpokenWord(text: "one", start: padded ? 0.5 : 0.1, end: padded ? 0.7 : 0.4),
                SpokenWord(text: "two", start: padded ? 0.8 : 0.5, end: 9)])
        }
        let segments = try await recognizer.transcribe(fileURL: location, channel: .microphone, hints: .init()).segments
        #expect(segments.count == 2)
        for segment in segments {
            #expect(segment.words.map(\.text) == ["one", "two"])
            #expect(segment.words.allSatisfy { $0.start >= segment.start && $0.end <= segment.end + 1e-9 })
        }
        #expect(abs((segments.first?.words.first?.start ?? 0) - 0.1) < 1e-9)
        #expect(abs((segments.last?.words.first?.start ?? 0) - (segments.last?.start ?? 1)) < 1e-9)
    }

    @Test func captionsDoNotAskForWordTimes() async throws {
        let recognizer = CohereTranscriber(language: "en") { _, _, timed in
            #expect(!timed)
            return CohereReply(text: "caption")
        }
        let events = try await results([audio([Float](repeating: 0.1, count: 40_000), at: 0)], using: recognizer)
        #expect(events.last?.text == "caption")
    }

    fileprivate func saved(_ samples: [Float]) throws -> URL {
        let location = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).caf")
        let buffer = try audio(samples, at: 0).buffer
        let file = try AVAudioFile(forWriting: location, settings: buffer.format.settings)
        try file.write(from: buffer)
        file.close()
        return location
    }

    /// Has the model's weakness: a voice far below the loudest one in the same
    /// clip goes missing. Answers with a letter for every 20 ms it did hear,
    /// "l" for the low tone and "h" for the high one.
    private static func hearsOnlyTheLoudest(_ samples: [Float]) -> String {
        let frames = stride(from: 0, through: samples.count - 320, by: 320).map { samples[$0..<($0 + 320)] }
        let levels = frames.map { frame in (frame.reduce(0) { $0 + $1 * $1 } / 320).squareRoot() }
        let audible = (levels.max() ?? 0) / 4  // 12 dB down
        return zip(frames, levels).filter { $1 >= audible }.map { frame, _ in
            zip(frame, frame.dropFirst()).count { ($0 < 0) != ($1 < 0) } > 24 ? "h" : "l"
        }.joined()
    }

    /// An English sentence after a change in loudness used to vanish. The two
    /// here are 20 dB apart, the second one quieter or louder.
    @Test(arguments: [Float(0.1), 0.01], [0, 9_600])
    func aSentenceAfterAChangeInLoudnessIsNotLost(first: Float, pause: Int) async throws {
        func tone(_ hertz: Float, _ level: Float) -> [Float] {
            (0..<4 * rate).map { level * sin(2 * .pi * hertz * Float($0) / Float(rate)) }
        }
        let pair = tone(300, first) + [Float](repeating: 0, count: pause) + tone(900, 0.001 / first)
        let asRecorded = Self.hearsOnlyTheLoudest(pair)
        #expect(Set(asRecorded).count == 1, "decoded in one piece as recorded, one of them is gone")

        let location = try saved(pair)
        defer { try? FileManager.default.removeItem(at: location) }
        let recognizer = CohereTranscriber(language: "auto") { samples, _ in Self.hearsOnlyTheLoudest(samples) }
        let heard = try await recognizer.transcribe(fileURL: location, channel: .microphone, hints: .init())
            .segments.map(\.text).joined()
        // 200 letters each. The gain needs under half a second to turn around.
        #expect(heard.count { $0 == "l" } > 170)
        #expect(heard.count { $0 == "h" } > 170)
    }

    /// Has the model's other weakness: of two languages in one clip it writes
    /// the longer one. A letter for every 65 ms of it, "l" for the low tone and
    /// "h" for the high one.
    private static func writesOneLanguage(_ samples: [Float]) -> String {
        let high = stride(from: 0, through: samples.count - 320, by: 320).map { start in
            let frame = samples[start..<(start + 320)]
            return zip(frame, frame.dropFirst()).count { ($0 < 0) != ($1 < 0) } > 24
        }
        let highs = high.count { $0 }, lows = high.count - highs
        return String(repeating: highs > lows ? "h" : "l", count: Int(Double(max(highs, lows)) * 0.02 / 0.065))
    }

    /// Someone answers in another language without a pause: too short a gap to
    /// cut at, and the model wrote only one of the two.
    @Test func aReplyInAnotherLanguageWithoutAPauseIsNotLost() async throws {
        func tone(_ hertz: Float, seconds: Int) -> [Float] {
            (0..<seconds * rate).map { 0.1 * sin(2 * .pi * hertz * Float($0) / Float(rate)) }
        }
        let breath = [Float](repeating: 0, count: rate / 10)
        let pair = tone(300, seconds: 6) + breath + tone(900, seconds: 4)
        #expect(Set(Self.writesOneLanguage(pair)) == ["l"], "in one piece the reply is gone")

        let location = try saved(pair)
        defer { try? FileManager.default.removeItem(at: location) }
        let recognizer = CohereTranscriber(language: "auto") { samples, _ in Self.writesOneLanguage(samples) }
        let heard = try await recognizer.transcribe(fileURL: location, channel: .microphone, hints: .init()).segments
        #expect(heard.map { Set($0.text) } == [["l"], ["h"]])
        #expect(heard.first?.start == 0)
        #expect(heard.first?.end == heard.last?.start)
        #expect(abs((heard.last?.start ?? 0) - 6.05) < 0.1)
        #expect(heard.last?.end == 10.1)
    }

    /// Listening again is for text that is too short, and changes nothing
    /// unless there was more to hear.
    @Test func aSlowSpeakerAndANoiseStayAsTheyWere() async throws {
        let location = try saved([Float](repeating: 0.1, count: 10 * rate))
        defer { try? FileManager.default.removeItem(at: location) }
        func pass(_ letter: String, perSecond: Double) async throws -> (texts: Int, letters: Int, decoded: Int) {
            let decoded = Mutex(0)
            let recognizer = CohereTranscriber(language: "auto") { samples, _ in
                decoded.withLock { $0 += 1 }
                return String(repeating: letter, count: Int(Double(samples.count) / 16_000 * perSecond))
            }
            let segments = try await recognizer.transcribe(fileURL: location, channel: .microphone, hints: .init()).segments
            return (segments.count, segments.reduce(0) { $0 + $1.text.count }, decoded.withLock { $0 })
        }
        #expect(try await pass("a", perSecond: 15) == (1, 150, 1), "plenty of text: heard once")
        #expect(try await pass("가", perSecond: 7) == (1, 70, 1), "a syllable takes longer to say than a letter")
        #expect(try await pass("a", perSecond: 5) == (1, 50, 5), "slow: heard again in two ways, and left alone")
        #expect(try await pass("a", perSecond: 0) == (0, 0, 1), "a noise without words isn't searched for some")
    }

    private func sine(_ hertz: Float, seconds: Double, level: Float) -> [Float] {
        (0..<Int(seconds * 16_000)).map { level * sin(2 * .pi * hertz * Float($0) / 16_000) }
    }

    /// Air without a voice, the same in every run.
    private func breath(seconds: Double, level: Float) -> [Float] {
        var state: UInt32 = 1
        return (0..<Int(seconds * 16_000)).map { _ in
            state = state &* 1_664_525 &+ 1_013_904_223
            return level * (Float(state >> 16) / 32_768 - 1)
        }
    }

    /// Someone breathes, or the room hums, until the recording is stopped. The
    /// model used to write "Okay." for that. With silence around the sound it
    /// writes nothing.
    @Test func aBreathOrAHumBeforeTheStopDoesNotTurnIntoAWord() async throws {
        let sentence = sine(300, seconds: 2, level: 0.1), pause = [Float](repeating: 0, count: rate / 2)
        let recognizer = CohereTranscriber(language: "auto") { samples, _ in
            if samples.count >= 32_000 { return "sentence" }
            return samples.prefix(8_000).allSatisfy { $0 == 0 } ? "" : "Okay."
        }
        for rest in [pause + breath(seconds: 0.4, level: 0.01), sine(120, seconds: 0.9, level: 0.003)] {
            let location = try saved(sentence + rest)
            defer { try? FileManager.default.removeItem(at: location) }
            let pass = try await recognizer.transcribe(fileURL: location, channel: .microphone, hints: .init())
            #expect(pass.segments.map(\.text) == ["sentence"])
            let live = try await results([audio(sentence + rest, at: 0)], using: recognizer)
            #expect(live.filter { !$0.isVolatile }.map(\.text) == ["sentence"])
        }
    }

    /// A short answer may be quiet, and the only thing in the recording. A
    /// voice is decoded just as it was recorded. A whisper has no voice, but
    /// the model hears its words with silence around them too.
    @Test func aShortAnswerIsNotTakenForABreath() async throws {
        let pause = [Float](repeating: 0, count: rate / 5)
        let recognizer = CohereTranscriber(language: "auto") { samples, _ in "네. \(samples.count)" }
        func heard(_ recording: [Float]) async throws -> [String] {
            let location = try saved(recording)
            defer { try? FileManager.default.removeItem(at: location) }
            return try await recognizer.transcribe(fileURL: location, channel: .microphone, hints: .init()).segments.map(\.text)
        }
        #expect(try await heard(pause + sine(150, seconds: 0.3, level: 0.005)) == ["네. 8000"])
        #expect(try await heard(pause + breath(seconds: 0.3, level: 0.005)) == ["네. 24000"])
        #expect(try await heard(breath(seconds: 1, level: 0.005)) == ["네. 16000"], "long enough to be decoded as it is")
    }

    @Test func cancellingThePassStopsTheDecoderAndStartsNoOtherEngine() async throws {
        let location = try saved([Float](repeating: 0.03, count: rate * 3))
        defer { try? FileManager.default.removeItem(at: location) }
        let (decoding, begin) = AsyncStream.makeStream(of: Void.self)
        let stopped = Mutex(false), others = Mutex(0)
        let recognizer = CohereTranscriber(language: "auto") { _, _ in
            begin.yield()
            do { try await Task.sleep(for: .seconds(60)) } catch {
                stopped.withLock { $0 = true }
                throw error
            }
            return "too late"
        }
        let chain = FallbackTranscriber.recoveringCohere(primary: recognizer, fallback: LocalPass {
            others.withLock { $0 += 1 }
            return ["another engine"]
        })
        let pass = Task {
            try await ProcessingPipeline(finalTranscriber: chain, summarizer: nil)
                .process(files: [.microphone: location], ownerName: "Me")
        }
        for await _ in decoding { break }
        pass.cancel()
        await #expect(throws: (any Error).self) { _ = try await pass.value }
        #expect(stopped.withLock { $0 })
        #expect(others.withLock { $0 } == 0)
    }

    @Test func pausedPreviewResumesWithoutDuplicatingThePreviousPart() async throws {
        let pauses = Mutex<[Bool]>([])
        let count = Mutex(0)
        let recognizer = CohereTranscriber(language: "auto", resumedOffset: 25,
                                            previewPaused: { value in pauses.withLock { $0.append(value) } }) { _, _ in
            let step = count.withLock { $0 += 1; return $0 }
            switch step {
            case 1: return "draft"
            case 2: throw CohereDecoder.Unavailable.inactive
            case 3: throw CohereDecoder.Unavailable.resources
            default: return "resumed"
            }
        }
        let input = try (0..<5).map { try audio([Float](repeating: 0.08, count: rate), at: 25 + Double($0)) }
        let events = try await results(input, using: recognizer)
        #expect(pauses.withLock { $0 } == [true, false])
        #expect(events.first?.start == 0)
        #expect(events.last?.end == 5)
        #expect(events.filter { !$0.isVolatile }.map(\.text) == ["resumed"])
        #expect(Set(events.map(\.id)).count == 1)
    }

    @Test func emptyFinalClearsOnlyItsOwnDraft() async throws {
        let recognizer = CohereTranscriber(language: "auto") { samples, _ in
            samples.count == 19_200 ? "temporary" : ""
        }
        let events = try await results([audio([Float](repeating: 0.04, count: rate * 2), at: 0)],
                                       using: recognizer)
        #expect(events.map(\.isVolatile) == [true, false])
        #expect(events.map(\.text) == ["temporary", ""])
        #expect(events.first?.id == events.last?.id)
    }

    @Test func unvoicedTailDoesNotTurnIntoAnExtraPhrase() async throws {
        let voice = [Float](repeating: 0.04, count: rate * 2)
        let silence = [Float](repeating: 0, count: rate * 10)
        let recognizer = CohereTranscriber(language: "auto") { _, _ in "words" }
        let events = try await results([audio(voice + silence, at: 0)], using: recognizer)
        let final = events.filter { !$0.isVolatile }
        #expect(final.count == 1)
        #expect(final.first?.end == 2.36)
        #expect(events.last?.isVolatile == false)
    }

    @Test func aPermanentDecoderErrorEndsPreviewWithoutReportingATemporaryPause() async throws {
        let recognizer = CohereTranscriber(language: "en", previewPaused: { _ in
            Issue.record("Permanent failure must not suggest a temporary pause")
        }) { _, _ in throw CohereAssetError.invalidFile }
        await #expect(throws: CohereAssetError.invalidFile) {
            _ = try await results([audio([Float](repeating: 0.03, count: rate * 3), at: 0)], using: recognizer)
        }
    }

    private struct LocalPass: FinalTranscriber {
        let run: @Sendable () throws -> [String]
        func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
            Transcript(channel: channel, segments: try run().map {
                Transcript.Segment(text: $0, start: 0, end: 1)
            }, languageCode: nil)
        }
    }

    @Test func localFallbackOnlyRetriesKnownAvailabilityErrors() async throws {
        let calls = Mutex(0)
        let backup = LocalPass { calls.withLock { $0 += 1 }; return ["local"] }
        @Sendable func run(_ action: @escaping @Sendable () throws -> [String]) async throws -> [String] {
            let chain = FallbackTranscriber.recoveringCohere(primary: LocalPass(run: action), fallback: backup)
            let result = try await chain.transcribe(fileURL: URL(fileURLWithPath: "/dev/null"),
                                                    channel: .microphone, hints: TranscriptHints())
            return result.segments.map(\.text)
        }
        #expect(try await run { [] } == [])
        #expect(try await run { ["primary"] } == ["primary"])
        await #expect(throws: CohereAssetError.invalidFile) { _ = try await run { throw CohereAssetError.invalidFile } }
        await #expect(throws: CancellationError.self) { _ = try await run { throw CancellationError() } }
        #expect(calls.withLock { $0 } == 0)
        for cause in [CohereDecoder.Unavailable.resources, .inactive, .unsupported] {
            #expect(try await run { throw cause } == ["local"])
        }
        #expect(calls.withLock { $0 } == 3)
    }

    @Test func aFallbackCannotMaskLocalCorruptionOrCancellation() async {
        let primary = LocalPass { throw CohereDecoder.Unavailable.resources }
        let corrupt = FallbackTranscriber.recoveringCohere(primary: primary,
                                                         fallback: LocalPass { throw CohereAssetError.invalidFile })
        let cancelled = FallbackTranscriber.recoveringCohere(primary: primary,
                                                           fallback: LocalPass { throw CancellationError() })
        let file = URL(fileURLWithPath: "/dev/null")
        await #expect(throws: CohereAssetError.invalidFile) {
            _ = try await corrupt.transcribe(fileURL: file, channel: .microphone, hints: .init())
        }
        await #expect(throws: CancellationError.self) {
            _ = try await cancelled.transcribe(fileURL: file, channel: .microphone, hints: .init())
        }
    }

    @Test func failuresDoNotPromoteSpeculativeWords() async throws {
        let recognizer = CohereTranscriber(language: "auto") { _, _ in throw CancellationError() }
        await #expect(throws: CancellationError.self) {
            _ = try await results([audio([Float](repeating: 0.03, count: rate), at: 0)], using: recognizer)
        }
    }
}

/// In that suite because its tests take turns with `TranscriptionProgress.sink`.
extension FinalPassResumeTests {
    /// The queue gives a pass's place away after ten minutes without one.
    @Test func aFilePassGivesASignOfLifeAfterEveryClip() async throws {
        let voice = [Float](repeating: 0.03, count: 40_000), pause = [Float](repeating: 0, count: 16_000)
        let location = try CohereTranscriberTests().saved(voice + pause + voice + pause + voice)
        defer { try? FileManager.default.removeItem(at: location) }
        let decoded = Mutex(0), signs = Mutex<[Int]>([])
        TranscriptionProgress.sink = { file, _, _ in
            guard file == location else { return }
            signs.withLock { $0.append(decoded.withLock { $0 }) }
        }
        let heard = Mutex<[Double]>([])
        TranscriptionProgress.listening = { file, part in
            if file == location { heard.withLock { $0.append(part) } }
        }
        defer {
            TranscriptionProgress.sink = nil
            TranscriptionProgress.listening = nil
        }
        let recognizer = CohereTranscriber(language: "auto") { _, _ in
            decoded.withLock { $0 += 1; return $0 == 2 ? "" : "words" }
        }
        let transcript = try await TranscriptionProgress.$recording.withValue(location) {
            try await recognizer.transcribe(fileURL: location, channel: .microphone, hints: .init())
        }
        #expect(transcript.segments.count == 2)
        #expect(signs.withLock { $0 } == [1, 2, 3], "also after a clip without words")
        let parts = heard.withLock { $0 }
        #expect(parts.count == 3 && parts == parts.sorted() && parts.last == 1, "the lock screen shows how far it is")
    }
}
