import AVFoundation
import Foundation
import ArcaVoiceCore

/// What the lines of a recording sound like, worked out while it was still
/// running. Comparing the voices of half an hour of talk took 30 of the 112
/// seconds between the stop and the notes.
///
/// A file beside the audio that belongs to this one recording. The app removes
/// it together with `HeardParts` when nothing is owed any more.
struct HeardVoices: Codable {
    private struct Line: Codable {
        var start: TimeInterval
        var end: TimeInterval
        /// The floats of the voice print; empty for a line too short to have one.
        var print: Data
    }

    private var lines: [Line] = []

    private static func file(in directory: URL) -> URL { directory.appendingPathComponent(".heard-voices.plist") }

    static func load(from directory: URL) -> HeardVoices {
        guard let data = try? Data(contentsOf: file(in: directory)),
              let heard = try? PropertyListDecoder().decode(HeardVoices.self, from: data) else { return HeardVoices() }
        return heard
    }

    static func remove(from directory: URL) {
        try? FileManager.default.removeItem(at: file(in: directory))
    }

    mutating func add(_ prints: [[Float]?], for spans: [Range<TimeInterval>]) {
        for (span, print) in zip(spans, prints) {
            lines.append(Line(start: span.lowerBound, end: span.upperBound,
                              print: (print ?? []).withUnsafeBufferPointer { Data(buffer: $0) }))
        }
    }

    func save(to directory: URL) {
        #if os(iOS)
        let options: Data.WritingOptions = [.atomic, .completeFileProtectionUntilFirstUserAuthentication]
        #else
        let options: Data.WritingOptions = [.atomic]
        #endif
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        try? encoder.encode(self).write(to: Self.file(in: directory), options: options)
    }

    /// One voice print per span. Only the spans nobody has listened to yet
    /// take time; a span has to be exactly the same to count as known.
    func prints(for spans: [Range<TimeInterval>], file: URL, with diarizer: any VoiceDiarizer,
                started: @escaping @Sendable () -> Void) async throws -> [[Float]?] {
        let known = Dictionary(lines.map { ($0.start..<max($0.start, $0.end), $0.print) }, uniquingKeysWith: { $1 })
        var prints: [[Float]?] = spans.map { span in
            guard let data = known[span], !data.isEmpty else { return nil }
            var floats = [Float](repeating: 0, count: data.count / MemoryLayout<Float>.stride)
            _ = floats.withUnsafeMutableBytes { data.copyBytes(to: $0) }
            return floats
        }
        let missing = spans.indices.filter { known[spans[$0]] == nil }
        guard !missing.isEmpty else {
            started()
            return prints
        }
        let fresh = try await diarizer.voicePrints(fileURL: file, spans: missing.map { spans[$0] }, started: started)
        guard fresh.count == missing.count else { throw VoicePrintError.noSpeech }
        for (index, print) in zip(missing, fresh) { prints[index] = print }
        return prints
    }

    /// Copies `range` out of the one file that holds all of it, in that file's
    /// own format. Nil when the recording was restarted in the middle of it.
    static func clip(_ range: Range<TimeInterval>, of files: [URL], into directory: URL) throws -> URL? {
        var start: TimeInterval = 0
        for url in files {
            guard let source = try? AVAudioFile(forReading: url), source.length > 0 else { continue }
            let format = source.processingFormat, length = Double(source.length) / format.sampleRate
            defer { start += length }
            guard range.lowerBound < start + length else { continue }
            guard range.lowerBound >= start, range.upperBound <= start + length + 0.05,
                  let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 65_536) else { return nil }
            let clip = directory.appendingPathComponent("arca-voices-\(UUID().uuidString).caf")
            let output = try AVAudioFile(forWriting: clip, settings: format.settings,
                                         commonFormat: format.commonFormat, interleaved: format.isInterleaved)
            source.framePosition = AVAudioFramePosition(((range.lowerBound - start) * format.sampleRate).rounded())
            var left = AVAudioFramePosition(((range.upperBound - range.lowerBound) * format.sampleRate).rounded())
            while left > 0, source.framePosition < source.length {
                try source.read(into: buffer, frameCount: AVAudioFrameCount(min(left, 65_536)))
                guard buffer.frameLength > 0 else { break }
                try output.write(from: buffer)
                left -= AVAudioFramePosition(buffer.frameLength)
            }
            return clip
        }
        return nil
    }
}

extension MeetingSpeakerPass {
    /// Listens to the voices of one finished part of a running recording, so
    /// that `run` doesn't have to. Whatever goes wrong here is done by `run`.
    /// - Parameter turns: the part's lines on the microphone, in recording time.
    /// - Parameter files: the recording's microphone files in order.
    /// - Parameter directory: the recording's folder.
    public static func hear(_ turns: [SpeakerTurn], in files: [URL], directory: URL,
                            with diarizer: any VoiceDiarizer) async {
        let turns = turns.sorted { $0.start < $1.start }
        guard let (_, named) = namedLines(turns) else { return }
        // The downloaded model tells voices apart turn by turn, the
        // recognizer's names by neighbouring turns of one name.
        let lines = diarizer.worksAlongside ? turns.indices.map { [$0] } : named
        let spans = lines.map { span($0, in: turns) }
        guard let first = spans.map(\.lowerBound).min(), let last = spans.map(\.upperBound).max(), first < last,
              let clip = try? HeardVoices.clip(first..<last, of: files, into: FileManager.default.temporaryDirectory)
        else { return }
        defer { try? FileManager.default.removeItem(at: clip) }
        let shifted = spans.map { ($0.lowerBound - first)..<($0.upperBound - first) }
        guard let prints = try? await diarizer.voicePrints(fileURL: clip, spans: shifted, started: {}),
              prints.count == spans.count, !Task.isCancelled else { return }
        var heard = HeardVoices.load(from: directory)
        heard.add(prints, for: spans)
        heard.save(to: directory)
    }

    /// Nothing is owed any more.
    public static func forgetVoices(in directory: URL) { HeardVoices.remove(from: directory) }
}
