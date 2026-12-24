import ArcaVoiceCore
import CoreML
import FluidAudio
import Foundation

/// On-device diarization with NVIDIA's Nemotron 3 Diarization. It follows up
/// to eight voices, also while they talk at once, and runs on the Neural
/// Engine. From iOS 27 on a locked phone waits for the app with it.
///
/// It needs a model someone chose to download. Without one, or when the model
/// fails, `LocalVoiceDiarizer` does the work. That one makes the voice prints
/// too: this model has none.
public final class NemotronVoiceDiarizer: VoiceDiarizer {
    /// Ten seconds of audio at a time, the fastest version for the Neural Engine.
    static let preset = "c128-split-w8a8"
    /// A cough or a chair can pass for a voice. It never lasts this long.
    static let leastSeconds = 1.0

    private let folder: @Sendable () -> URL?
    private let backup: LocalVoiceDiarizer
    private let gate = AsyncGate()

    /// - Parameter folder: the model's folder, nil while it isn't installed.
    public init(folder: @escaping @Sendable () -> URL?, backup: LocalVoiceDiarizer = LocalVoiceDiarizer()) {
        self.folder = folder
        self.backup = backup
    }

    /// The words and this share the Neural Engine, and still both are done
    /// sooner than one after the other.
    public var worksAlongside: Bool { folder() != nil }

    public func diarize(fileURL: URL) async throws -> VoiceDiarization {
        try await diarize(fileURL: fileURL, started: {})
    }

    public func diarize(fileURL: URL, started: @escaping @Sendable () -> Void) async throws -> VoiceDiarization {
        guard let folder = folder() else { return try await backup.diarize(fileURL: fileURL, started: started) }
        let segments: [VoiceSegment]
        do {
            segments = try await gate.run {
                started()
                return try await Self.segments(of: fileURL, folder: folder)
            }
        } catch {
            try Task.checkCancellation()
            if await AppInFront.isAway {
                try await AppInFront.wait(started)
                return try await diarize(fileURL: fileURL, started: started)
            }
            return try await backup.diarize(fileURL: fileURL, started: started)
        }
        // Prints only recognize the owner. Losing them loses one name, so one
        // failure (their model isn't here and the phone is offline) is enough.
        var prints: [String: [Float]] = [:]
        for (voice, spans) in Self.solo(segments) {
            guard let vector = try? await backup.voicePrint(fileURL: fileURL, spans: spans) else { break }
            prints[voice] = vector
        }
        try Task.checkCancellation()
        return VoiceDiarization(segments: segments, prints: prints, seats: Nemotron3Config.preset(named: Self.preset)?.numSpeakers)
    }

    public func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] {
        try await backup.voicePrint(fileURL: fileURL, spans: spans)
    }

    /// Asked for explicitly: the protocol's own answer is that there are none.
    public func voicePrints(fileURL: URL, spans: [Range<TimeInterval>],
                            started: @escaping @Sendable () -> Void) async throws -> [[Float]?] {
        try await backup.voicePrints(fileURL: fileURL, spans: spans, started: started)
    }

    /// The first load translates the model for this phone's Neural Engine. That
    /// takes most of a minute on an iPhone 17 Pro, better spent right after
    /// the download than while somebody waits for notes.
    public func prepare() async throws {
        guard let folder = folder() else { return }
        try await gate.run { _ = try await Self.load(from: folder) }
    }

    private static func load(from folder: URL) async throws -> (config: Nemotron3Config, models: Nemotron3Models) {
        guard let config = Nemotron3Config.preset(named: preset) else {
            throw Nemotron3Error.modelLoadFailed(preset)
        }
        return (config, try await Nemotron3Models.load(config: config, directory: folder,
                                                       computeUnits: .cpuAndNeuralEngine))
    }

    private static func segments(of fileURL: URL, folder: URL) async throws -> [VoiceSegment] {
        let (config, models) = try await load(from: folder)
        let diarizer = Nemotron3Diarizer(config: config, models: models)
        let (source, _) = try AudioSourceFactory().makeDiskBackedSource(from: fileURL, targetSampleRate: 16_000)
        defer { source.cleanup() }
        var activity = VoiceActivity(voices: config.numSpeakers)
        let step = 10 * 16_000
        for offset in stride(from: 0, to: source.sampleCount, by: step) {
            try Task.checkCancellation()
            var samples = [Float](repeating: 0, count: min(step, source.sampleCount - offset))
            try samples.withUnsafeMutableBufferPointer {
                try source.copySamples(into: $0.baseAddress!, offset: offset, count: $0.count)
            }
            diarizer.appendAudio(samples)
            for part in try diarizer.processBufferedAudio() { activity.add(part.probabilities) }
        }
        for part in try diarizer.finishStream() { activity.add(part.probabilities) }
        return activity.finish(leastSeconds: leastSeconds)
    }

    /// Where each voice talks with nobody else, its longest stretches first,
    /// up to half a minute. A print of two voices at once is nobody's.
    static func solo(_ segments: [VoiceSegment], limit: TimeInterval = 30) -> [String: [Range<TimeInterval>]] {
        var edges: [(time: TimeInterval, voice: String, on: Bool)] = []
        for segment in segments {
            edges.append((segment.start, segment.voice, true))
            edges.append((segment.end, segment.voice, false))
        }
        edges.sort { ($0.time, $0.on ? 1 : 0) < ($1.time, $1.on ? 1 : 0) }
        var talking = Set<String>()
        var from = 0.0
        var alone: [String: [Range<TimeInterval>]] = [:]
        for edge in edges {
            if talking.count == 1, let voice = talking.first, edge.time - from >= 0.5 {
                alone[voice, default: []].append(from..<edge.time)
            }
            if edge.on { talking.insert(edge.voice) } else { talking.remove(edge.voice) }
            from = edge.time
        }
        return alone.mapValues { spans in
            var left = limit
            var chosen: [Range<TimeInterval>] = []
            for span in spans.sorted(by: { $0.upperBound - $0.lowerBound > $1.upperBound - $1.lowerBound })
            where left >= 0.5 {
                let length = min(left, span.upperBound - span.lowerBound)
                chosen.append(span.lowerBound..<(span.lowerBound + length))
                left -= length
            }
            return chosen
        }
    }
}

/// Turns the model's answer, how likely each voice is talking in each 10 ms,
/// into stretches of speech. Keeps no probabilities: three hours of them
/// would take 35 MB.
struct VoiceActivity {
    private static let frame = 0.01
    private var since: [Int?]
    private var frames = 0
    private var stretches: [[Range<Int>]]

    init(voices: Int) {
        since = Array(repeating: nil, count: voices)
        stretches = Array(repeating: [], count: voices)
    }

    /// - Parameter probabilities: one value per voice for every frame.
    mutating func add(_ probabilities: [Float]) {
        let voices = since.count
        for start in stride(from: 0, to: probabilities.count - voices + 1, by: voices) {
            for voice in 0..<voices {
                let talking = probabilities[start + voice] > 0.5
                if talking, since[voice] == nil {
                    since[voice] = frames
                } else if !talking, let first = since[voice] {
                    stretches[voice].append(first..<frames)
                    since[voice] = nil
                }
            }
            frames += 1
        }
    }

    /// Voices are "S1", "S2", … in the order they were first heard.
    mutating func finish(leastSeconds: TimeInterval) -> [VoiceSegment] {
        for voice in since.indices {
            if let first = since[voice] { stretches[voice].append(first..<frames) }
            since[voice] = nil
        }
        return stretches
            .filter { Double($0.reduce(0) { $0 + $1.count }) * Self.frame >= leastSeconds }
            .sorted { $0[0].lowerBound < $1[0].lowerBound }
            .enumerated()
            .flatMap { index, ranges in
                ranges.map {
                    VoiceSegment(voice: "S\(index + 1)", start: Double($0.lowerBound) * Self.frame,
                                 end: Double($0.upperBound) * Self.frame)
                }
            }
            .sorted { $0.start < $1.start }
    }
}
