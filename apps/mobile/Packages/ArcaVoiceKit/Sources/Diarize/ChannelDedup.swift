import Foundation
import ArcaVoiceCore

/// Drops the second copy of a line that both capture channels heard.
///
/// In a room, the Mac's microphone and the system-audio channel can both pick
/// up the same voice — a conference speakerphone, a second device in the
/// room, or the laptop speakers playing a call back into the mic. Each
/// channel is transcribed on its own, so the same sentence came back twice at
/// the same moment, once as "Me" and once as "Other".
///
/// A line is a copy when it overlaps the other channel's lines in time and
/// nearly all of its letters are theirs. Unlike `EchoFilter` the overlap must
/// be real, not "within a few seconds": two people saying "네" one after the
/// other are both kept.
public enum ChannelDedup {
    /// Share of a line's character bigrams that must appear in the other
    /// channel's overlapping text.
    public static let threshold = 0.85
    /// Slack on each side of the overlap test. Two engines place the same
    /// words a little apart, and the system copy of room audio lags the mic.
    public static let slack: TimeInterval = 0.75
    /// Above this share of system lines being copies, the system channel is
    /// another microphone in the room and the mic copy is the one to keep.
    public static let roomCopyShare = 0.3
    /// Once the system channel is known to be a room copy, every sound on it
    /// is also on the mic, so a looser match is safe: the two channels are
    /// transcribed separately and the same sentence comes back with
    /// different misrecognitions (measured: true copies at 0.65–0.85).
    public static let roomThreshold = 0.6
    public static let roomSlack: TimeInterval = 2

    /// Which channel's copy survives.
    public enum Keep: Sendable, Equatable {
        case microphone
        case systemAudio
    }

    /// Removes cross-channel copies. With `keep` nil the choice is made from
    /// the turns: a system channel that mostly repeats the mic is a room copy
    /// (keep the mic, which carries the voices); one that rarely does is the
    /// far end of a call (keep it — the mic line is its echo).
    public static func removingCopies(from turns: [SpeakerTurn], keep: Keep? = nil) -> [SpeakerTurn] {
        dedup(turns, keep: keep).turns
    }

    /// `removingCopies`, also saying which channel won. `.microphone` means
    /// the system channel was a room copy: what is left of it is room sound
    /// the mic's transcript missed, not a remote participant.
    public static func dedup(_ turns: [SpeakerTurn], keep: Keep? = nil) -> (turns: [SpeakerTurn], kept: Keep?) {
        let mic = turns.indices.filter { turns[$0].channel == .microphone }
        let system = turns.indices.filter { turns[$0].channel == .systemAudio }
        guard !mic.isEmpty, !system.isEmpty else { return (turns, nil) }
        let lineGrams = turns.map { grams($0.text) }

        let systemCopies = copies(of: system, in: mic, turns: turns, grams: lineGrams,
                                  threshold: threshold, slack: slack)
        let keep = keep ?? (Double(systemCopies.count) / Double(system.count) >= roomCopyShare
            ? .microphone : .systemAudio)
        let dropped = keep == .microphone
            ? copies(of: system, in: mic, turns: turns, grams: lineGrams,
                     threshold: roomThreshold, slack: roomSlack)
            : copies(of: mic, in: system, turns: turns, grams: lineGrams,
                     threshold: threshold, slack: slack)
        return (turns.indices.filter { !dropped.contains($0) }.map { turns[$0] }, keep)
    }

    /// Indices in `candidates` whose text is a copy of overlapping `others`.
    private static func copies(of candidates: [Int], in others: [Int],
                               turns: [SpeakerTurn], grams: [Set<String>],
                               threshold: Double, slack: TimeInterval) -> Set<Int> {
        var result = Set<Int>()
        // An hour is a few thousand lines a channel: sweep both in time order
        // instead of comparing every pair.
        let sortedOthers = others.sorted { turns[$0].start < turns[$1].start }
        var lower = 0
        for index in candidates.sorted(by: { turns[$0].start < turns[$1].start }) {
            let turn = turns[index]
            guard !grams[index].isEmpty else { continue }
            // Lines ending more than a minute earlier can't overlap this or
            // any later line; one long line keeps the window open, which is
            // slower but never wrong.
            while lower < sortedOthers.count, turns[sortedOthers[lower]].end + 60 < turn.start {
                lower += 1
            }
            var pooled = Set<String>()
            var cursor = lower
            while cursor < sortedOthers.count {
                let other = turns[sortedOthers[cursor]]
                if other.start > turn.end + slack { break }
                if overlaps(turn, other, slack: slack) { pooled.formUnion(grams[sortedOthers[cursor]]) }
                cursor += 1
            }
            guard !pooled.isEmpty else { continue }
            if similarity(grams[index], pooled) >= threshold { result.insert(index) }
        }
        return result
    }

    /// Share of `mine` found in `theirs`, in [0, 1].
    static func similarity(_ mine: Set<String>, _ theirs: Set<String>) -> Double {
        guard !mine.isEmpty else { return 0 }
        return Double(mine.filter(theirs.contains).count) / Double(mine.count)
    }

    /// Similarity of two lines after normalization (case, spacing,
    /// punctuation): the share of `a`'s character bigrams that `b` has.
    public static func similarity(_ a: String, _ b: String) -> Double {
        similarity(grams(a), grams(b))
    }

    /// Character bigrams of the text with case, spacing and punctuation
    /// removed — the same normalization as `EchoFilter`, so "검토할게요" and
    /// "검토 할게요." from two engines compare equal.
    static func grams(_ text: String) -> Set<String> {
        let letters = Array(text.lowercased().filter { $0.isLetter || $0.isNumber })
        guard letters.count >= 2 else { return letters.isEmpty ? [] : [String(letters)] }
        var out = Set<String>()
        for index in 0..<(letters.count - 1) {
            out.insert(String(letters[index...index + 1]))
        }
        return out
    }

    private static func overlaps(_ a: SpeakerTurn, _ b: SpeakerTurn, slack: TimeInterval) -> Bool {
        a.start < b.end + slack && b.start < a.end + slack
    }

    // MARK: - Live

    /// While recording: whether a just-finalized line repeats one the other
    /// channel already finalized. The first copy to arrive is the one shown.
    /// `recent` only needs the last minute or so of finalized lines.
    public static func isLiveCopy(text: String, channel: CaptureChannel,
                                  start: TimeInterval, end: TimeInterval,
                                  recent: [(text: String, channel: CaptureChannel,
                                            start: TimeInterval, end: TimeInterval)]) -> Bool {
        let mine = grams(text)
        guard !mine.isEmpty else { return false }
        var pooled = Set<String>()
        for line in recent where line.channel != channel
            && start < line.end + slack && line.start < end + slack {
            pooled.formUnion(grams(line.text))
        }
        return !pooled.isEmpty && similarity(mine, pooled) >= threshold
    }
}
