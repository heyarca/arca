import Foundation
import ArcaVoiceCore

/// A text-only pass over a finished transcript: fixes spellings (English words
/// written in Hangul, names) without touching who spoke or when. The model
/// behind it is swappable — bench/asr picks it, `ClaudeTranscriptCorrector`
/// is the default.
public protocol TranscriptCorrector: Sendable {
    /// Same segments, same order, same times and speakers; only `text` changes.
    func correct(_ segments: [Transcript.Segment], context: CorrectionContext,
                 hints: TranscriptHints) async throws -> [Transcript.Segment]
}

/// What was said before the segments to correct. Only there to be understood.
public struct CorrectionContext: Equatable, Sendable {
    /// How the recording begins.
    public var opening: String
    /// The last lines before.
    public var previous: String

    public init(opening: String = "", previous: String = "") {
        self.opening = opening
        self.previous = previous
    }

    init(first: [Transcript.Segment], before: [Transcript.Segment]) {
        opening = String(first.map(\.text).joined(separator: " ").prefix(1500))
        previous = before.suffix(5).map(\.text).joined(separator: " ")
    }
}

/// The bench's per-segment guard (bench/asr/correct.py): a correction that
/// adds Hangul that wasn't heard, drops Hangul without putting the original
/// script in its place, or changes a number, is rejected for that segment.
public enum CorrectionGuard {
    public static func accepts(original: String, corrected: String) -> Bool {
        // "4시" → "5시" was the bench's one hallucination the Hangul ratio
        // let through: a number that was heard must survive.
        let heardNumbers = numbers(in: original)
        if !heardNumbers.isEmpty, !heardNumbers.isSubset(of: numbers(in: corrected)) { return false }

        let a = Array(original.unicodeScalars.filter(isHangul))
        let b = Array(corrected.unicodeScalars.filter(isHangul))
        guard !a.isEmpty else { return b.count <= 3 }
        let diff = b.difference(from: a)
        let inserted = diff.insertions.count
        let removed = diff.removals.count
        // Hangul that became Latin, kana or Han is the point of the pass
        // (테슬라 → Tesla), so it doesn't count as dropped.
        let restored = max(0, foreignCount(corrected) - foreignCount(original))
        let limitIn = max(3, 0.15 * Double(a.count))
        let limitOut = max(3, 0.35 * Double(a.count))
        return Double(inserted) <= limitIn && Double(max(0, removed - restored)) <= limitOut
    }

    private static func isHangul(_ s: Unicode.Scalar) -> Bool { (0xAC00...0xD7A3).contains(s.value) }

    private static func foreignCount(_ text: String) -> Int {
        text.unicodeScalars.filter {
            ("A"..."Z").contains($0) || ("a"..."z").contains($0)
                || (0x3040...0x30FF).contains($0.value) || (0x4E00...0x9FFF).contains($0.value)
        }.count
    }

    private static func numbers(in text: String) -> Set<String> {
        // "1,000" and "1000" are the same number.
        Set(text.replacingOccurrences(of: ",", with: "")
            .split(whereSeparator: { !$0.isASCII || !$0.isNumber }).map(String.init))
    }
}
