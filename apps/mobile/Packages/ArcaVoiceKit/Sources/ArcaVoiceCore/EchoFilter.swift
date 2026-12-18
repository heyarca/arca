import Foundation

/// Drops microphone lines that are the speakers playing back through the room.
///
/// Without headphones the mic hears the other side too, so the same sentence
/// is transcribed twice: once on the system-audio channel (the clean copy)
/// and once on the mic, where it gets filed under the owner. A mic line is an
/// echo when its words are mostly the words of a system-audio line spoken at
/// about the same time. The system-audio copy always wins — it is the source.
///
/// Not applied by `TranscriptMerger` yet. With these rules it also drops what
/// the user really said when it repeats the other side ("감사합니다." after
/// "감사합니다.", "Monday works for me."), and a dropped line cannot be brought
/// back once the final pass has stored its result.
public enum EchoFilter {
    /// How close in time the two copies must be. Echo is near-instant, but
    /// segment boundaries from two independent transcriptions drift.
    public static let window: TimeInterval = 4
    /// Share of the mic line's words that must also appear in the system line.
    public static let threshold = 0.6

    public static func removingEcho(from turns: [SpeakerTurn]) -> [SpeakerTurn] {
        let remote = turns.filter { $0.channel == .systemAudio }
        guard !remote.isEmpty else { return turns }
        let remoteGrams = remote.map { (turn: $0, grams: grams($0.text)) }
        return turns.filter { turn in
            guard turn.channel == .microphone else { return true }
            let mine = grams(turn.text)
            guard !mine.isEmpty else { return true }
            // A mic turn can straddle two remote turns, so pool every remote
            // line it overlaps in time.
            var nearby = Set<String>()
            for candidate in remoteGrams where overlaps(turn, candidate.turn) {
                nearby.formUnion(candidate.grams)
            }
            guard !nearby.isEmpty else { return true }
            let shared = mine.filter(nearby.contains).count
            return Double(shared) / Double(mine.count) < threshold
        }
    }

    /// Similarity of two lines in [0, 1]: the share of `a`'s character
    /// bigrams found in `b`. Exposed for tests and tuning.
    public static func containment(_ a: String, in b: String) -> Double {
        let mine = grams(a)
        guard !mine.isEmpty else { return 0 }
        let theirs = grams(b)
        return Double(mine.filter(theirs.contains).count) / Double(mine.count)
    }

    private static func overlaps(_ a: SpeakerTurn, _ b: SpeakerTurn) -> Bool {
        a.start <= b.end + window && b.start <= a.end + window
    }

    /// Character bigrams with spacing and punctuation removed. Words would
    /// fail Korean, where two engines split "검토할게요" and "검토 할게요"
    /// differently; bigrams survive that and small misrecognitions alike.
    static func grams(_ text: String) -> Set<String> {
        let letters = Array(text.lowercased().filter { $0.isLetter || $0.isNumber })
        guard letters.count >= 2 else { return letters.isEmpty ? [] : [String(letters)] }
        var out = Set<String>()
        for index in 0..<(letters.count - 1) {
            out.insert(String(letters[index...index + 1]))
        }
        return out
    }
}
