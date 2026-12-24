import Foundation
import ArcaVoiceCore
import FluidAudio

/// Who spoke when on one channel, from the voices alone.
public struct VoiceSegment: Sendable, Equatable {
    /// Cluster id local to this recording ("S1", "S2", …).
    public var voice: String
    public var start: TimeInterval
    public var end: TimeInterval

    public init(voice: String, start: TimeInterval, end: TimeInterval) {
        self.voice = voice
        self.start = start
        self.end = end
    }
}

public struct VoiceDiarization: Sendable {
    public var segments: [VoiceSegment]
    /// One voice print per cluster, L2-normalized.
    public var prints: [String: [Float]]

    public init(segments: [VoiceSegment], prints: [String: [Float]]) {
        self.segments = segments
        self.prints = prints
    }
}

/// Splits a channel into voices and embeds clips of speech.
public protocol VoiceDiarizer: Sendable {
    /// Whether it may run while the words are still being written. One that
    /// takes minutes of processor time would slow that down.
    var worksAlongside: Bool { get }
    func diarize(fileURL: URL) async throws -> VoiceDiarization
    /// - Parameter started: called when the work begins. That can be a while
    ///   after the call, because recordings take turns.
    func diarize(fileURL: URL, started: @escaping @Sendable () -> Void) async throws -> VoiceDiarization
    /// One normalized voice print for all of `spans` together.
    func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float]
}

extension VoiceDiarizer {
    public var worksAlongside: Bool { false }

    public func diarize(fileURL: URL, started: @escaping @Sendable () -> Void) async throws -> VoiceDiarization {
        started()
        return try await diarize(fileURL: fileURL)
    }
}

/// On-device diarization (FluidAudio's port of pyannote community-1, Core ML).
/// Free, offline, and no cap on the number of voices. Models (~20 MB) are
/// fetched once on first use.
@available(macOS 14.0, iOS 17.0, *)
public final class LocalVoiceDiarizer: VoiceDiarizer, @unchecked Sendable {
    // The manager holds Core ML models that are only written while loading;
    // whatever runs them goes through `gate`.
    private let manager = OfflineDiarizerManager(config: OfflineDiarizerConfig())
    private let gate = AsyncGate()

    public init() {}

    public func diarize(fileURL: URL) async throws -> VoiceDiarization {
        try await diarize(fileURL: fileURL, started: {})
    }

    public func diarize(fileURL: URL, started: @escaping @Sendable () -> Void) async throws -> VoiceDiarization {
        let (source, prepared) = try await gate.run {
            started()
            let (source, loading) = try AudioSourceFactory().makeDiskBackedSource(from: fileURL, targetSampleRate: 16_000)
            do {
                return (source, try await self.manager.prepare(audioSource: source, audioLoadingSeconds: loading))
            } catch {
                source.cleanup()
                throw error
            }
        }
        defer { source.cleanup() }
        // Outside the gate: this step runs no model, takes the longest on a
        // long recording and doesn't notice being cancelled. Inside, one that
        // its caller had given up on held up every recording after it.
        let result = try manager.cluster(prepared)
        let segments = result.segments.map {
            VoiceSegment(voice: $0.speakerId, start: TimeInterval($0.startTimeSeconds),
                         end: TimeInterval($0.endTimeSeconds))
        }.sorted { $0.start < $1.start }
        let prints = (result.speakerDatabase ?? [:]).mapValues(VoicePrint.normalized)
        return VoiceDiarization(segments: segments, prints: prints)
    }

    public func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] {
        guard !spans.isEmpty else { throw VoicePrintError.noSpeech }
        return try await gate.run {
            let (source, _) = try AudioSourceFactory().makeDiskBackedSource(from: fileURL, targetSampleRate: 16_000)
            defer { source.cleanup() }
            let duration = Double(source.sampleCount) / 16_000
            let usable = spans.compactMap { span -> Range<TimeInterval>? in
                let clipped = max(0, span.lowerBound)..<min(duration, span.upperBound)
                return clipped.upperBound - clipped.lowerBound >= 0.5 ? clipped : nil
            }
            guard !usable.isEmpty else { throw VoicePrintError.noSpeech }
            let vectors = try await self.manager.embedSpans(audioSource: source, spans: usable)
            let weights = usable.map { $0.upperBound - $0.lowerBound }
            return VoicePrint.weightedMean(vectors, weights: weights)
        }
    }
}

public enum VoicePrintError: Error, LocalizedError {
    case noSpeech

    public var errorDescription: String? {
        L("목소리를 찾지 못했어요. 조용한 곳에서 다시 녹음해 주세요.",
          "No voice was found. Try again somewhere quieter.")
    }
}

/// Runs async work one call at a time.
actor AsyncGate {
    private var busy = false
    private var waiters: [CheckedContinuation<Void, Never>] = []

    func run<T: Sendable>(_ work: @Sendable () async throws -> T) async throws -> T {
        while busy { await withCheckedContinuation { waiters.append($0) } }
        busy = true
        defer {
            busy = false
            if !waiters.isEmpty { waiters.removeFirst().resume() }
        }
        // Its caller may have given up while it stood in line.
        try Task.checkCancellation()
        return try await work()
    }
}

/// Voice-print arithmetic. Pure, so it is unit-tested without models.
public enum VoicePrint {
    /// Cosine similarity at or above which a voice is the enrolled owner.
    /// Measured on an 80-minute five-person room recording: the owner's own
    /// cluster scored 0.94–0.97 against an enrollment from another part of
    /// the meeting; the closest other voice 0.59.
    public static let ownerThreshold: Float = 0.75

    public static func normalized(_ vector: [Float]) -> [Float] {
        let norm = vector.reduce(0) { $0 + $1 * $1 }.squareRoot()
        return norm > 0 ? vector.map { $0 / norm } : vector
    }

    public static func cosine(_ a: [Float], _ b: [Float]) -> Float {
        guard a.count == b.count, !a.isEmpty else { return 0 }
        return zip(normalized(a), normalized(b)).reduce(0) { $0 + $1.0 * $1.1 }
    }

    public static func weightedMean(_ vectors: [[Float]], weights: [Double]) -> [Float] {
        guard let first = vectors.first else { return [] }
        var sum = [Float](repeating: 0, count: first.count)
        for (vector, weight) in zip(vectors, weights) where vector.count == sum.count {
            let unit = normalized(vector)
            for index in sum.indices { sum[index] += unit[index] * Float(weight) }
        }
        return normalized(sum)
    }

    /// The cluster that is the owner: the best match at or over the threshold.
    public static func ownerVoice(in prints: [String: [Float]], enrolled: [Float]?,
                                  threshold: Float = ownerThreshold) -> String? {
        guard let enrolled, !enrolled.isEmpty else { return nil }
        let best = prints.map { ($0.key, cosine($0.value, enrolled)) }.max { $0.1 < $1.1 }
        guard let best, best.1 >= threshold else { return nil }
        return best.0
    }
}

/// Finds who was talking at a time. An hour has thousands of words and of
/// stretches of speech, so this keeps its place instead of searching anew.
/// Ask in the order of time.
struct VoiceTimeline {
    private let segments: [VoiceSegment]
    /// Every segment before this one ended a while ago.
    private var first = 0
    private var asked = -TimeInterval.infinity

    init(_ segments: [VoiceSegment]) { self.segments = segments.sorted { $0.start < $1.start } }

    /// - Parameter staying: keeps the word when it was talking as much as anyone.
    mutating func voice(_ start: TimeInterval, _ end: TimeInterval, staying: String? = nil) -> String? {
        if start < asked { first = 0 }
        asked = start
        // Lines can overlap a little and a gap has a voice on both sides.
        while first < segments.count, segments[first].end < start - 30 { first += 1 }
        let near = segments[first...].prefix { $0.start < end + 30 }
        let cover = SpeakerLabeler.cover(start, end, by: near)
        if let staying, let most = cover.values.max(), (cover[staying] ?? 0) >= most - 1e-6 { return staying }
        return SpeakerLabeler.most(cover)
            ?? SpeakerLabeler.nearestVoice(to: start, end, in: near.isEmpty ? segments : Array(near))
    }
}

/// Puts voices onto transcript lines and names them.
public enum SpeakerLabeler {
    /// The voice that covers most of `start..<end`, if any covers it at all.
    public static func voice(for start: TimeInterval, _ end: TimeInterval,
                             in segments: [VoiceSegment]) -> String? {
        most(cover(start, end, by: segments))
    }

    /// Seconds each voice talks in `start..<end`.
    static func cover(_ start: TimeInterval, _ end: TimeInterval,
                      by segments: some Sequence<VoiceSegment>) -> [String: TimeInterval] {
        var cover: [String: TimeInterval] = [:]
        let end = max(end, start + 0.01)
        for segment in segments where segment.start < end && start < segment.end {
            cover[segment.voice, default: 0] += min(end, segment.end) - max(start, segment.start)
        }
        return cover
    }

    static func most(_ cover: [String: TimeInterval]) -> String? {
        // Ties break on the id so the result does not depend on hash order.
        cover.max { ($0.value, $1.key) < ($1.value, $0.key) }?.key
    }

    /// For a line no voice covers (a short filler the segmenter skipped):
    /// the voice closest in time on either side. Carrying the previous voice
    /// forward gave the owner every "네" that followed them.
    static func nearestVoice(to start: TimeInterval, _ end: TimeInterval,
                             in segments: [VoiceSegment]) -> String? {
        segments.min { gap($0, start, end) < gap($1, start, end) }?.voice
    }

    private static func gap(_ segment: VoiceSegment, _ start: TimeInterval, _ end: TimeInterval) -> TimeInterval {
        max(0, segment.start - end, start - segment.end)
    }

    /// One display name per voice: the owner's voice gets `ownerName`, the
    /// rest "Speaker 2", "Speaker 3", … in order of first speaking. Without an
    /// owner match the numbering starts at 1 — nobody is guessed to be "Me".
    public static func names(voicesInOrder: [String], ownerVoice: String?, ownerName: String) -> [String: String] {
        var names: [String: String] = [:]
        var next = ownerVoice == nil ? 1 : 2
        for voice in voicesInOrder where names[voice] == nil {
            if voice == ownerVoice {
                names[voice] = ownerName
            } else {
                names[voice] = "Speaker \(next)"
                next += 1
            }
        }
        if let ownerVoice, names[ownerVoice] == nil { names[ownerVoice] = ownerName }
        return names
    }

    /// Splits a channel's turns by voice and names each one, returned in
    /// start order. Turns no voice covers go to the nearest voice in time.
    public static func label(_ turns: [SpeakerTurn], diarization: VoiceDiarization,
                             ownerVoice: String?, ownerName: String) -> [SpeakerTurn] {
        let order = turns.indices.sorted { (turns[$0].start, $0) < (turns[$1].start, $1) }
        let pieces = split(turns, diarization: diarization, ownerVoice: ownerVoice, ownerName: ownerName)
        return order.flatMap { pieces[$0] }
    }

    /// The same for each turn on its own, in the order given. A turn whose
    /// word times are known becomes several where the voice changes inside it.
    static func split(_ turns: [SpeakerTurn], diarization: VoiceDiarization,
                      ownerVoice: String?, ownerName: String) -> [[SpeakerTurn]] {
        var voices = VoiceTimeline(diarization.segments)
        var pieces = [[SpeakerTurn]](repeating: [], count: turns.count)
        var heard: [String] = []
        for index in turns.indices.sorted(by: { (turns[$0].start, $0) < (turns[$1].start, $1) }) {
            pieces[index] = Self.pieces(of: turns[index], voices: &voices)
            heard += pieces[index].compactMap(\.voice)
        }
        let names = Self.names(voicesInOrder: heard, ownerVoice: ownerVoice, ownerName: ownerName)
        for index in pieces.indices {
            for part in pieces[index].indices {
                if let voice = pieces[index][part].voice, let name = names[voice] {
                    pieces[index][part].speakerKey = name
                }
            }
        }
        return pieces
    }

    private static func pieces(of turn: SpeakerTurn, voices: inout VoiceTimeline) -> [SpeakerTurn] {
        guard !turn.words.isEmpty else {
            var turn = turn
            turn.voice = voices.voice(turn.start, turn.end) ?? turn.voice
            return [turn]
        }
        var pieces: [SpeakerTurn] = []
        for word in turn.words {
            let voice = voices.voice(word.start, word.end, staying: pieces.last?.voice)
            if var last = pieces.last, last.voice == voice {
                last.text += " " + word.text
                last.end = max(last.end, word.end)
                last.words.append(word)
                pieces[pieces.count - 1] = last
            } else {
                var piece = turn
                piece.voice = voice
                piece.text = word.text
                piece.start = word.start
                piece.end = word.end
                piece.words = [word]
                pieces.append(piece)
            }
        }
        return pieces
    }
}

/// The speaker step of a meeting: drop lines both channels heard, then split
/// the microphone by voice. Shared by the final pass and "화자 다시 나누기",
/// which runs it over a stored transcript without transcribing again.
public struct MeetingSpeakerPass: Sendable {
    public struct Result: Sendable {
        /// One entry per input turn, in input order: none where the turn was
        /// the other channel's copy, several where voices shared it.
        public var turns: [[SpeakerTurn]]
        public var droppedCopies: Int
        /// Voices heard on the microphone (0 when diarization didn't run).
        public var micVoices: Int
        /// Whether one of them matched the enrolled owner.
        public var ownerMatched: Bool
        /// Channels whose turns were named by voice. The system channel is
        /// among them when it turned out to be a copy of the room.
        public var voicedChannels: Set<CaptureChannel> = []
        public var diarizationError: String?

        public var kept: [SpeakerTurn] { turns.flatMap { $0 } }
    }

    public var diarizer: (any VoiceDiarizer)?
    /// The owner's enrolled voice print; nil until they enroll.
    public var ownerPrint: [Float]?
    /// Seconds before the notes are written without it, counted anew once this
    /// recording's turn has come. A three-hour recording took a Mac a minute
    /// and a half; its clustering step doesn't notice being cancelled, so a
    /// time limit has to walk away from it.
    public var timeLimit: Int

    public init(diarizer: (any VoiceDiarizer)?, ownerPrint: [Float]?, timeLimit: Int = 300) {
        self.diarizer = diarizer
        self.ownerPrint = ownerPrint
        self.timeLimit = timeLimit
    }

    /// The microphone's voices, being told apart while the words are written.
    public struct Head: Sendable {
        fileprivate let task: Task<VoiceDiarization, any Error>
        fileprivate let begun: AsyncStream<Void>
        public func cancel() { task.cancel() }
    }

    /// Nil when the diarizer had better wait for the words.
    public func headStart(micFile: URL?) -> Head? {
        guard let diarizer, diarizer.worksAlongside, let micFile else { return nil }
        let (begun, begin) = AsyncStream.makeStream(of: Void.self, bufferingPolicy: .bufferingNewest(1))
        let task = Task {
            defer { begin.finish() }
            return try await diarizer.diarize(fileURL: micFile, started: { begin.yield() })
        }
        return Head(task: task, begun: begun)
    }

    /// - Parameter head: what `headStart` gave for the same file.
    public func run(_ turns: [SpeakerTurn], micFile: URL?, ownerName: String, head: Head? = nil) async -> Result {
        // Dedup keeps order, so the survivors map back by walking both lists.
        let (survivors, kept) = ChannelDedup.dedup(turns)
        var output: [[SpeakerTurn]] = []
        var cursor = 0
        for turn in turns {
            if cursor < survivors.count, Self.same(survivors[cursor], turn) {
                output.append([turn])
                cursor += 1
            } else {
                output.append([])
            }
        }
        var result = Result(turns: output, droppedCopies: turns.count - survivors.count,
                            micVoices: 0, ownerMatched: false)

        // A room copy's leftovers are room sound the mic transcript missed:
        // they belong to whichever voice the mic heard then, not to "Other".
        let channels: Set<CaptureChannel> = kept == .microphone ? [.microphone, .systemAudio] : [.microphone]
        let micIndices = output.indices.filter { output[$0].contains { channels.contains($0.channel) } }
        guard let diarizer, let micFile, !micIndices.isEmpty else { return result }
        let diarization: VoiceDiarization
        do {
            diarization = try await withDeadline(seconds: timeLimit) { restart in
                guard let head else { return try await diarizer.diarize(fileURL: micFile, started: restart) }
                for await _ in head.begun { break }
                restart()
                return try await withTaskCancellationHandler { try await head.task.value } onCancel: { head.cancel() }
            }
        } catch {
            result.diarizationError = error.localizedDescription
            return result
        }
        let voices = Set(diarization.segments.map(\.voice))
        result.micVoices = voices.count
        // One voice on the mic is the owner alone: the channel label is right.
        guard voices.count >= 2 else { return result }
        let owner = VoicePrint.ownerVoice(in: diarization.prints, enrolled: ownerPrint)
        result.ownerMatched = owner != nil
        let pieces = SpeakerLabeler.split(micIndices.flatMap { output[$0] }, diarization: diarization,
                                          ownerVoice: owner, ownerName: ownerName)
        for (index, piece) in zip(micIndices, pieces) { output[index] = piece }
        result.turns = output
        result.voicedChannels = channels
        return result
    }

    private static func same(_ a: SpeakerTurn, _ b: SpeakerTurn) -> Bool {
        a.channel == b.channel && a.start == b.start && a.end == b.end && a.text == b.text
    }
}
