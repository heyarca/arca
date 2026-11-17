import Foundation

/// A Zoom transcript file (cloud or local recording, WebVTT) read into named
/// lines. Zoom writes the speaker's display name before the text:
///
///     1
///     00:00:01.230 --> 00:00:04.560
///     Rowan Kim: Thanks for joining.
///
/// Zoom knows who was talking from its own audio routing, so when the file is
/// there its names beat anything ARCA inferred.
public enum ZoomTranscript {
    public struct Cue: Equatable, Sendable {
        public var speaker: String?
        public var text: String
        public var start: TimeInterval
        public var end: TimeInterval
    }

    public static func parse(_ vtt: String) -> [Cue] {
        var cues: [Cue] = []
        let blocks = vtt.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n\n")
        for block in blocks {
            let lines = block.split(separator: "\n", omittingEmptySubsequences: true).map(String.init)
            guard let timing = lines.firstIndex(where: { $0.contains("-->") }) else { continue }
            let parts = lines[timing].components(separatedBy: "-->")
            guard parts.count == 2,
                  let start = seconds(parts[0]),
                  let end = seconds(parts[1].split(separator: " ").first.map(String.init) ?? "") else { continue }
            let body = lines[(timing + 1)...].joined(separator: " ").trimmingCharacters(in: .whitespaces)
            guard !body.isEmpty else { continue }
            let (speaker, text) = splitSpeaker(body)
            cues.append(Cue(speaker: speaker, text: text, start: start, end: end))
        }
        return cues
    }

    /// "Rowan Kim: Thanks" → ("Rowan Kim", "Thanks"). A colon late in a
    /// sentence ("Agenda: three items") is only a name when it's short and
    /// early — Zoom names are never sentences.
    static func splitSpeaker(_ body: String) -> (String?, String) {
        guard let colon = body.firstIndex(of: ":") else { return (nil, body) }
        let name = body[..<colon].trimmingCharacters(in: .whitespaces)
        let rest = body[body.index(after: colon)...].trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty, name.count <= 40, !rest.isEmpty,
              name.split(separator: " ").count <= 4,
              !name.contains(where: { ".?!,".contains($0) }) else { return (nil, body) }
        return (name, rest)
    }

    /// "00:01:02.500", "01:02.500" or "00:01:02,500".
    static func seconds(_ raw: String) -> TimeInterval? {
        let fields = raw.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: ",", with: ".")
            .split(separator: ":")
        guard (2...3).contains(fields.count) else { return nil }
        var total = 0.0
        for field in fields {
            guard let value = Double(field) else { return nil }
            total = total * 60 + value
        }
        return total
    }

    /// Who spoke at `time` (seconds from the recording's start), when a cue
    /// covers it or ends within `slack`.
    public static func speaker(at time: TimeInterval, in cues: [Cue], slack: TimeInterval = 1.5) -> String? {
        cues.filter { $0.speaker != nil && $0.start - slack <= time && time <= $0.end + slack }
            .min { abs(($0.start + $0.end) / 2 - time) < abs(($1.start + $1.end) / 2 - time) }?
            .speaker
    }

    /// Renames remote lines by majority over each line's span. Lines no cue
    /// covers keep their name. `offset` is the Zoom file's zero on ARCA's
    /// clock (Zoom starts counting when its recording starts, not ARCA's).
    public static func names(for turns: [(start: TimeInterval, end: TimeInterval)], cues: [Cue],
                             offset: TimeInterval = 0) -> [String?] {
        turns.map { turn in
            var votes: [String: Double] = [:]
            for cue in cues {
                guard let speaker = cue.speaker else { continue }
                let overlap = min(turn.end, cue.end + offset) - max(turn.start, cue.start + offset)
                if overlap > 0 { votes[speaker, default: 0] += overlap }
            }
            return votes.max { $0.value < $1.value }?.key
        }
    }

    /// Zoom's local recordings land in ~/Documents/Zoom/<date time topic>/;
    /// the transcript is the only .vtt there. Newest folder that started
    /// within `tolerance` of the meeting wins.
    public static func localFile(near start: Date, root: URL, tolerance: TimeInterval = 30 * 60) -> URL? {
        let fm = FileManager.default
        guard let folders = try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: [.creationDateKey]) else {
            return nil
        }
        let candidates = folders.compactMap { folder -> (URL, TimeInterval)? in
            guard let created = (try? folder.resourceValues(forKeys: [.creationDateKey]))?.creationDate,
                  abs(created.timeIntervalSince(start)) <= tolerance,
                  let vtt = (try? fm.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil))?
                    .first(where: { $0.pathExtension.lowercased() == "vtt" }) else { return nil }
            return (vtt, abs(created.timeIntervalSince(start)))
        }
        return candidates.min { $0.1 < $1.1 }?.0
    }
}
