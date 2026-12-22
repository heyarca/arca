import Accelerate
import Foundation

/// Cohere decodes complete clips. Revisit only the unfinished phrase and give
/// its successive drafts one identity. Keep the capture clock across gaps.
struct CohereSpeechWindow {
    struct Clip {
        let id: UUID
        let start: Double
        let samples: [Float]
        let draft: Bool
        var end: Double { start + Double(samples.count) / 16_000 }
    }

    private static let frame = 320  // 20 ms of mono audio at 16 kHz
    private static let interval = 60 * frame
    private static let limit = 16 * 16_000
    private var id = UUID()
    private var samples = [Float]()
    private var start = 0.0
    private var nextDraft = interval
    private var quiet = 0
    private var peakRMS: Float = 0
    private var hasSignal = false
    private let live: Bool

    init(live: Bool) { self.live = live }

    mutating func push(_ input: UnsafeBufferPointer<Float>, at time: Double) -> [Clip] {
        var clips = [Clip]()
        let expected = start + Double(samples.count) / 16_000
        if !samples.isEmpty, abs(time - expected) > 0.002, let clip = finish() {
            clips.append(clip)
        }
        if samples.isEmpty { start = time }
        var offset = 0
        while offset < input.count {
            let take = min(input.count - offset, Self.frame - samples.count % Self.frame)
            samples.append(contentsOf: input[offset..<(offset + take)])
            offset += take
            guard samples.count.isMultiple(of: Self.frame) else { continue }
            let level = vDSP.rootMeanSquare(samples.suffix(Self.frame))
            peakRMS = max(level, peakRMS)
            // Keep quiet voices, but never boost digital silence into speech.
            if level >= 0.00013 { hasSignal = true }
            quiet = level < max(0.00013, min(0.004, peakRMS * 0.055)) ? quiet + 1 : 0
            if !hasSignal, samples.count >= 16_000 {
                let keep = 8 * Self.frame
                start += Double(samples.count - keep) / 16_000
                samples = Array(samples.suffix(keep))
                continue
            }
            let pause = quiet >= (samples.count >= 32_000 ? 18 : 32)
            if samples.count == Self.limit || (hasSignal && pause) {
                let end = start + Double(samples.count) / 16_000
                if let clip = finish() { clips.append(clip) }
                start = end
            } else if live, hasSignal, samples.count >= nextDraft {
                clips.append(Clip(id: id, start: start, samples: samples, draft: true))
                nextDraft = samples.count + Self.interval
            }
        }
        return clips
    }

    mutating func finish() -> Clip? {
        defer { self = Self(live: live) }
        guard !samples.isEmpty, hasSignal || vDSP.rootMeanSquare(samples) >= 0.00013 else { return nil }
        return Clip(id: id, start: start, samples: samples, draft: false)
    }

    private static func levels(_ samples: [Float]) -> [Float] {
        stride(from: 0, to: samples.count, by: frame).map {
            vDSP.rootMeanSquare(samples[$0..<min($0 + frame, samples.count)])
        }
    }

    /// Seconds of a leveled clip with a voice in them.
    static func voiced(_ leveled: [Float]) -> Double {
        Double(levels(leveled).count { $0 > 0.02 } * frame) / 16_000
    }

    /// Roughly how many seconds it takes to say this.
    static func secondsToSay(_ text: String) -> Double {
        text.unicodeScalars.reduce(0) { total, character in
            switch character.properties.generalCategory {
            case .decimalNumber: total + 0.25
            // From here on, writing by the syllable, as in Korean, or by the
            // word. Letters without a case before it are Arabic's.
            case .otherLetter where character.value >= 0x1100:
                total + (character.properties.isIdeographic ? 0.2 : 0.15)
            case .otherLetter, .lowercaseLetter, .uppercaseLetter, .titlecaseLetter: total + 0.065
            default: total
            }
        }
    }

    /// Where a clip can be cut in two: its quietest points, a second or more
    /// from its ends and from each other.
    static func quietPoints(_ samples: [Float], count: Int) -> [Int] {
        let levels = Self.levels(samples), margin = 50
        guard levels.count > 2 * margin else { return [] }
        let around = levels.indices.map { vDSP.sum(levels[max(0, $0 - 2)...min($0 + 2, levels.count - 1)]) }
        var points = [Int]()
        for i in (margin..<(levels.count - margin)).sorted(by: { around[$0] < around[$1] })
        where points.count < count && points.allSatisfy({ abs($0 - i) >= margin }) {
            points.append(i)
        }
        return points.map { $0 * frame }
    }

    /// Apply gain to the decoder's copy only. A loud speaker must not set the
    /// level for a quiet speaker several seconds away in the same phrase.
    static func leveled(_ input: [Float]) -> [Float] {
        let blocks = stride(from: 0, to: input.count, by: frame).map {
            input[$0..<min($0 + frame, input.count)]
        }
        let rms = blocks.map { vDSP.rootMeanSquare($0) }
        let peaks = blocks.map { vDSP.maximumMagnitude($0) }
        var output = input
        var previous: Float?
        for i in blocks.indices {
            let local = rms[max(0, i - 22)...min(i + 22, rms.count - 1)].max() ?? 0
            let peak = peaks[max(0, i - 2)...min(i + 2, peaks.count - 1)].max() ?? 0
            let gain = local < 0.00013 ? 1 : min(100, 0.095 / local, 0.9 / max(peak, 0.00001))
            let from = previous ?? gain
            let step = (gain - from) / Float(blocks[i].count)
            for (offset, index) in blocks[i].indices.enumerated() {
                output[index] = min(0.995, max(-0.995, input[index] * (from + Float(offset) * step)))
            }
            previous = gain
        }
        return output
    }
}
