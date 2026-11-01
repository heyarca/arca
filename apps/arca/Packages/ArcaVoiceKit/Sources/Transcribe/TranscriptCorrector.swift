import Foundation
import ArcaVoiceCore

/// A text-only pass over a finished transcript: fixes spellings (English words
/// written in Hangul, names) without touching who spoke or when. The model
/// behind it is swappable — bench/asr picks it, `ClaudeTranscriptCorrector`
/// is the default.
public protocol TranscriptCorrector: Sendable {
    /// Same segments, same order, same times and speakers; only `text` changes.
    func correct(_ transcript: Transcript, hints: TranscriptHints) async throws -> Transcript
}

/// Runs `corrector` over `base`'s output. Correction is polish, never a
/// reason to lose the words: if it fails, the uncorrected transcript stands.
public struct CorrectingTranscriber: FinalTranscriber {
    private let base: any FinalTranscriber
    private let corrector: any TranscriptCorrector
    private let log: (@Sendable (String) -> Void)?

    public init(base: any FinalTranscriber, corrector: any TranscriptCorrector,
                log: (@Sendable (String) -> Void)? = nil) {
        self.base = base
        self.corrector = corrector
        self.log = log
    }

    public func transcribe(fileURL: URL, channel: CaptureChannel,
                           hints: TranscriptHints) async throws -> Transcript {
        let transcript = try await base.transcribe(fileURL: fileURL, channel: channel, hints: hints)
        guard !transcript.segments.isEmpty else { return transcript }
        do {
            let corrected = try await corrector.correct(transcript, hints: hints)
            guard corrected.segments.count == transcript.segments.count else {
                log?("correct: \(corrected.segments.count) segments back for \(transcript.segments.count), keeping original")
                return transcript
            }
            return corrected
        } catch {
            log?("correct: failed on \(channel.rawValue) — \(error.localizedDescription), keeping original")
            return transcript
        }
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
