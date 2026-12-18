import Foundation
import ArcaVoiceCore

/// Checks an action item's owner and deadline against the transcript lines it
/// cites, so a model mistake can't put a to-do on the wrong person.
///
/// The model is asked who *took the task on*; this keeps its answer only when
/// the transcript backs it: the named owner speaks, or is named, in a cited
/// line or the line on either side ("○○님이 맡아 주세요" → "네, 제가 할게요").
/// Otherwise the item stays, marked `needsOwner`, with no guessed name. A
/// deadline survives only if a cited line says one. Same rules as the Teams
/// server (`lib/meeting-quality/actions.ts`).
public enum ActionEvidence {
    /// How far a cited time may sit from a turn's start and still be that turn.
    static let matchSlack: TimeInterval = 1.5

    static let dateWords = try! NSRegularExpression(pattern:
        "(\\d{1,2}\\s*월\\s*\\d{1,2}\\s*일|\\d{1,2}/\\d{1,2}|[월화수목금토일]요일|오늘|내일|모레|다음\\s*주|이번\\s*주|주말|월말|까지|tomorrow|today|monday|tuesday|wednesday|thursday|friday|next week|by )",
        options: [.caseInsensitive])

    public static func check(_ items: [MeetingNotes.ActionItem], transcript: AttributedTranscript,
                             ownerName: String) -> [MeetingNotes.ActionItem] {
        let turns = transcript.turns.sorted { $0.start < $1.start }
        guard !turns.isEmpty else { return items }
        let names = turns.map { speaker(of: $0, in: transcript) }
        return items.map { item in
            var item = item
            let cited = (item.evidence ?? []).compactMap { index(of: $0, in: turns) }
            // Notes without citations (older prompt, OpenAI fallback) are left
            // as they were: nothing to check them against.
            guard !cited.isEmpty else { return item }
            var near = Set<Int>()
            for i in cited { for d in -1...1 where turns.indices.contains(i + d) { near.insert(i + d) } }
            if let owner = item.assigneeName?.trimmingCharacters(in: .whitespaces), !owner.isEmpty {
                let speaks = near.contains { names[$0] == owner }
                let named = near.contains { mentions(turns[$0].text, owner) }
                if !(speaks || named) {
                    item.assigneeName = nil
                    item.needsOwner = true
                } else {
                    item.needsOwner = false
                }
            } else {
                item.needsOwner = true
            }
            let citedText = cited.map { turns[$0].text }.joined(separator: " ")
            let hasDate = dateWords.firstMatch(in: citedText, range: NSRange(citedText.startIndex..., in: citedText)) != nil
            if !hasDate {
                item.due = nil
                item.dueText = nil
            }
            return item
        }
    }

    static func speaker(of turn: SpeakerTurn, in transcript: AttributedTranscript) -> String {
        transcript.speakerNames[turn.speakerKey] ?? turn.speakerKey
    }

    /// The turn a cited time points at. The model cites a line's start, so the
    /// turn whose start is nearest wins; a time inside a turn's slack but closer
    /// to the next line's start is that next line.
    static func index(of time: TimeInterval, in turns: [SpeakerTurn]) -> Int? {
        turns.indices
            .filter { turns[$0].start - matchSlack <= time && time <= turns[$0].end + matchSlack }
            .min { abs(turns[$0].start - time) < abs(turns[$1].start - time) }
    }

    /// "김하늘" is mentioned by "하늘님" or "김하늘" — the given name of a
    /// three-syllable Korean name counts.
    static func mentions(_ text: String, _ name: String) -> Bool {
        let flat = text.replacingOccurrences(of: " ", with: "").lowercased()
        var forms = [name.replacingOccurrences(of: " ", with: "").lowercased()]
        if let only = forms.first, only.count == 3, only.allSatisfy({ ("가"..."힣").contains($0) }) {
            forms.append(String(only.dropFirst()))
        }
        return forms.contains { $0.count >= 2 && flat.contains($0) }
    }
}
