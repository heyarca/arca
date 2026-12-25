import AVFoundation
import Foundation
import Synchronization
import Testing
@testable import ArcaVoiceCore
@testable import ArcaVoiceKit
@testable import Diarize
@testable import Transcribe

/// Listening to the voices of a recording while it is still running.
@Suite struct HeardVoicesTests {
    /// Hears how loud each span is, and remembers what it was asked.
    private final class Ears: VoiceDiarizer {
        let asked = Mutex<[Int]>([])
        /// The downloaded model's voices, when there is one.
        let model: [VoiceSegment]?
        init(model: [VoiceSegment]? = nil) { self.model = model }
        var worksAlongside: Bool { model != nil }
        func diarize(fileURL: URL) async throws -> VoiceDiarization {
            VoiceDiarization(segments: model ?? [], prints: [:], seats: model == nil ? nil : 8)
        }
        func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
        func voicePrints(fileURL: URL, spans: [Range<TimeInterval>],
                         started: @escaping @Sendable () -> Void) async throws -> [[Float]?] {
            asked.withLock { $0.append(spans.count) }
            let file = try AVAudioFile(forReading: fileURL)
            return try spans.map { span in
                if span.upperBound - span.lowerBound < 1 { return nil }
                let buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 1_600)!
                file.framePosition = AVAudioFramePosition((span.lowerBound + 0.5) * 16_000)
                try file.read(into: buffer, frameCount: 1_600)
                return buffer.floatChannelData![0][0] > 0.5 ? [1, 0] : [0, 1]
            }
        }
    }

    private func folder() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("arca-voices-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// Ten seconds loud, ten seconds soft, and so on.
    private func record(_ seconds: Range<Int>, to url: URL) throws -> URL {
        let format = AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1)!
        let file = try AVAudioFile(forWriting: url, settings: format.settings)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(seconds.count * 16_000))!
        buffer.frameLength = buffer.frameCapacity
        for i in 0..<Int(buffer.frameLength) {
            buffer.floatChannelData![0][i] = ((seconds.lowerBound * 16_000 + i) / 160_000).isMultiple(of: 2) ? 0.9 : 0.1
        }
        try file.write(from: buffer)
        file.close()
        return url
    }

    private func part(_ index: Int) -> HeardParts.Part {
        let start = Double(index) * 20
        return HeardParts.Part(duration: 20, segments: [
            Transcript.Segment(text: "첫 번째 사람이 말해요.", start: start + 1, end: start + 8, speakerLabel: "\(index)/speaker_0"),
            Transcript.Segment(text: "두 번째 사람이 말해요.", start: start + 11, end: start + 18, speakerLabel: "\(index)/speaker_1"),
            Transcript.Segment(text: "네.", start: start + 19.2, end: start + 19.6, speakerLabel: "\(index)/speaker_0"),
        ], languageCode: "ko")
    }

    private func turns(_ parts: [HeardParts.Part]) -> [SpeakerTurn] {
        ProcessingPipeline.turns(from: Transcript(channel: .microphone, segments: parts.flatMap(\.segments), languageCode: "ko"),
                                 channel: .microphone, grouped: false)
    }

    @Test func onlyTheEndIsListenedToAfterTheStop() async throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = try record(0..<60, to: folder.appendingPathComponent("microphone.caf"))
        let all = turns([part(0), part(1), part(2)])

        let late = Ears()
        let without = await MeetingSpeakerPass(diarizer: late, ownerPrint: [0, 1]).run(all, micFile: file, ownerName: "Min")
        #expect(late.asked.withLock { $0 } == [9])

        let early = Ears()
        for index in 0..<2 {
            await ProcessingPipeline.hearVoices(of: part(index), in: [file], directory: folder, with: early)
        }
        #expect(early.asked.withLock { $0 } == [3, 3])
        let with = await MeetingSpeakerPass(diarizer: early, ownerPrint: [0, 1]).run(all, micFile: file, ownerName: "Min")
        #expect(early.asked.withLock { $0 } == [3, 3, 3])
        #expect(with.kept.map(\.speakerKey) == without.kept.map(\.speakerKey))
        #expect(with.micVoices == 2 && with.ownerMatched)

        MeetingSpeakerPass.forgetVoices(in: folder)
        let again = Ears()
        _ = await MeetingSpeakerPass(diarizer: again, ownerPrint: nil).run(all, micFile: file, ownerName: "Min")
        #expect(again.asked.withLock { $0 } == [9])
    }

    /// With the downloaded model every turn is a line, also neighbouring ones
    /// of one person. Listening to them early must not be for nothing.
    @Test func theModelsLinesAreListenedToEarlyToo() async throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = try record(0..<40, to: folder.appendingPathComponent("microphone.caf"))
        var parts = [part(0), part(1)]
        for index in parts.indices {
            parts[index].segments.insert(Transcript.Segment(text: "더 있어요.", start: Double(index) * 20 + 8.2, end: Double(index) * 20 + 9.8,
                                                            speakerLabel: "\(index)/speaker_0"), at: 1)
        }
        let ears = Ears(model: [VoiceSegment(voice: "S1", start: 0, end: 10), VoiceSegment(voice: "S2", start: 10, end: 19),
                                VoiceSegment(voice: "S1", start: 19, end: 30), VoiceSegment(voice: "S2", start: 30, end: 39),
                                VoiceSegment(voice: "S1", start: 39, end: 40)])
        for part in parts { await ProcessingPipeline.hearVoices(of: part, in: [file], directory: folder, with: ears) }
        #expect(ears.asked.withLock { $0 } == [4, 4])
        let result = await MeetingSpeakerPass(diarizer: ears, ownerPrint: nil).run(turns(parts), micFile: file, ownerName: "Min")
        #expect(ears.asked.withLock { $0 } == [4, 4])
        #expect(result.micVoices == 2)
    }

    /// The microphone was lost and came back: every file starts at zero again.
    @Test func aRestartedRecordingIsHeardInTheRightPlace() async throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let files = [try record(0..<30, to: folder.appendingPathComponent("a.caf")),
                     try record(30..<60, to: folder.appendingPathComponent("b.caf"))]
        let ears = Ears()
        for index in 0..<3 {
            await ProcessingPipeline.hearVoices(of: part(index), in: files, directory: folder, with: ears)
        }
        // The second part lies across both files and is left to the final pass.
        #expect(ears.asked.withLock { $0 } == [3, 3])
        let whole = try record(0..<60, to: folder.appendingPathComponent("microphone.caf"))
        let result = await MeetingSpeakerPass(diarizer: ears, ownerPrint: [0, 1])
            .run(turns([part(0), part(1), part(2)]), micFile: whole, ownerName: "Min")
        #expect(ears.asked.withLock { $0 } == [3, 3, 3])
        #expect(result.kept.enumerated().filter { $0.offset % 3 == 1 }.allSatisfy { $0.element.speakerKey == "Min" })
    }

    @Test func aPartWithoutVoicesIsLeftAlone() async throws {
        let folder = try folder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = try record(0..<20, to: folder.appendingPathComponent("microphone.caf"))
        var silent = part(0)
        for index in silent.segments.indices { silent.segments[index].speakerLabel = nil }
        let ears = Ears()
        await ProcessingPipeline.hearVoices(of: silent, in: [file], directory: folder, with: ears)
        await ProcessingPipeline.hearVoices(of: part(0), in: [], directory: folder, with: ears)
        #expect(ears.asked.withLock { $0 }.isEmpty)
    }
}
