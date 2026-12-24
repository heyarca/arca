import Foundation

/// A stored note, read back as the parts of a report.
///
/// Notes are saved as one Markdown text because every other surface (export,
/// mail, relay, chat) reads that. The notetaker page shows topics, decisions
/// and open questions separately, so this turns the text back into parts. It
/// reads `MeetingNotes.composeSummaryMarkdown`, the older layout with bold
/// headings, and free text. A line it does not recognize stays in the part it
/// was written under; nothing is dropped.
public struct NotetakerReport: Sendable, Equatable {
    /// Everything before the first topic: the short summary.
    public var gist = ""
    public var topics: [MeetingNotes.Topic] = []
    public var decisions: [MeetingNotes.Decision] = []
    public var openQuestions: [String] = []

    private static let topicSections: Set<String> = ["주제별 상세", "topics"]
    private static let questionSections: Set<String> = ["미해결 질문", "open questions"]

    public init(summary: String, decisions: [String] = []) {
        self.decisions = decisions.map(MeetingNotes.Decision.init(line:))
        enum Part { case gist, topics, questions }
        var part = Part.gist
        var topicIsOpen = false
        var gistLines: [String] = []

        for raw in summary.components(separatedBy: .newlines) {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if let heading = Self.heading(line) {
                let name = heading.lowercased()
                if Self.questionSections.contains(name) {
                    part = .questions
                } else if Self.topicSections.contains(name) {
                    (part, topicIsOpen) = (.topics, false)
                } else {
                    topics.append(Self.topic(heading: heading))
                    (part, topicIsOpen) = (.topics, true)
                }
                continue
            }
            if part == .gist { gistLines.append(raw); continue }
            guard !line.isEmpty else { continue }
            let quoted = line.hasPrefix("> ")
            let text = quoted || line.hasPrefix("- ") || line.hasPrefix("* ")
                ? line.dropFirst(2).trimmingCharacters(in: .whitespaces) : line
            guard !text.isEmpty else { continue }
            if part == .questions { openQuestions.append(text); continue }
            if !topicIsOpen {
                topics.append(MeetingNotes.Topic(title: ""))
                topicIsOpen = true
            }
            if quoted { topics[topics.count - 1].quotes.append(text) }
            else { topics[topics.count - 1].keyPoints.append(text) }
        }
        gist = gistLines.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public var isEmpty: Bool {
        gist.isEmpty && topics.isEmpty && decisions.isEmpty && openQuestions.isEmpty
    }

    /// `## Title` or a line that is nothing but `**Title**`.
    private static func heading(_ line: String) -> String? {
        var text: Substring
        if line.hasPrefix("#") {
            text = line.drop { $0 == "#" }
            guard text.first == " ", line.count - text.count <= 6 else { return nil }
        } else if line.hasPrefix("**"), line.hasSuffix("**"), line.count > 4 {
            text = line.dropFirst(2).dropLast(2)
            guard !text.contains("**") else { return nil }
        } else {
            return nil
        }
        text = text.trimmingCharacters(in: .whitespaces)[...]
        if text.hasSuffix(":") { text = text.dropLast() }
        return text.isEmpty ? nil : String(text)
    }

    private static func topic(heading: String) -> MeetingNotes.Topic {
        guard let separator = heading.range(of: " · ") else { return MeetingNotes.Topic(title: heading) }
        let range = String(heading[..<separator.lowerBound])
        guard seconds(range) != nil,
              range.allSatisfy({ $0.isNumber || $0.isWhitespace || ":–—-~".contains($0) }) else {
            return MeetingNotes.Topic(title: heading)
        }
        return MeetingNotes.Topic(title: String(heading[separator.upperBound...]), timeRange: range)
    }

    /// Where a range such as "00:03:12–00:21:40" or "3:12" starts, in seconds.
    public static func seconds(_ timeRange: String) -> TimeInterval? {
        let first = timeRange.trimmingCharacters(in: .whitespaces)
            .prefix { $0.isASCII && ($0.isNumber || $0 == ":") }
        let fields = first.split(separator: ":", omittingEmptySubsequences: false).map { Int($0) }
        guard (2...3).contains(fields.count), !fields.contains(nil) else { return nil }
        return TimeInterval(fields.reduce(0) { $0 * 60 + $1! })
    }
}

extension MeetingNotes.Decision {
    /// The reverse of `line`. Text that has no reason or name stays whole.
    public init(line: String) {
        var text = line
        var decidedBy: String?
        var rationale: String?
        if text.hasSuffix(")"), let mark = text.range(of: " (결정: ", options: .backwards) {
            let name = String(text[mark.upperBound...].dropLast())
            if !name.isEmpty {
                decidedBy = name
                text = String(text[..<mark.lowerBound])
            }
        }
        if let mark = text.range(of: " — 근거: "), mark.upperBound < text.endIndex {
            rationale = String(text[mark.upperBound...])
            text = String(text[..<mark.lowerBound])
        }
        self.init(decision: text, rationale: rationale, decidedBy: decidedBy)
    }
}

/// Names and stand-in labels ("화자 2", "Speaker B") for the voices of a recording.
public enum SpeakerLabel {
    /// True for a voice nobody has named yet. The owner's own "Me" is not one.
    public static func needsName(_ label: String) -> Bool {
        LibraryCard.isGenericSpeaker(label) && !["me", "나"].contains(label.lowercased())
    }

    /// False for "Me", "Other" and every other label that stands in for a name.
    public static func isName(_ label: String) -> Bool { !LibraryCard.isGenericSpeaker(label) }

    /// Puts a name where written notes say "화자 2" or "Speaker 2".
    ///
    /// Only numbered or lettered labels are replaced: they cannot be part of
    /// another word. A real name can ("민" in "국민"), so prose keeps it.
    /// "화자 2(지훈)" and "지훈(화자 2)", from notes that heard the name in the
    /// talk, become one 지훈.
    public static func rename(_ old: String, to new: String, in text: String) -> String {
        let label = old.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !new.isEmpty, let match = label.wholeMatch(of: /(?i)(speaker|화자|참석자|guest)\s*(\d+|[a-z])/)
        else { return text }
        let name = NSRegularExpression.escapedPattern(for: new)
        let number = #"\#(match.1)\s*\#(match.2)(?![\p{N}a-zA-Z])"#
        let voice = #"(?<![\p{L}\p{N}])(?:\#(name)\s*\(\#(number)\)|\#(number)(?:\s*\(\#(name)\))?+)"#
        guard let pattern = try? NSRegularExpression(
            pattern: voice + "(이랑|랑|으로|로|[이가은는을를과와])?(?![가-힣])|" + voice,
            options: .caseInsensitive) else { return text }
        var result = text
        for found in pattern.matches(in: text, range: NSRange(text.startIndex..., in: text)).reversed() {
            guard let range = Range(found.range, in: result) else { continue }
            let particle = Range(found.range(at: 1), in: text).map { String(text[$0]) }
            result.replaceSubrange(range, with: new + (particle.map { Self.particle($0, after: new) } ?? ""))
        }
        return result
    }

    /// The same for one stored decision line, whose "(결정: …)" may be a plain name.
    public static func rename(_ old: String, to new: String, inDecision line: String) -> String {
        var decision = MeetingNotes.Decision(line: line)
        decision.decision = rename(old, to: new, in: decision.decision)
        decision.rationale = decision.rationale.map { rename(old, to: new, in: $0) }
        decision.decidedBy = decision.decidedBy.map { $0 == old ? new : rename(old, to: new, in: $0) }
        return decision.line
    }

    /// 화자 2가 → 지훈이: the particle follows the last sound of the new name.
    private static func particle(_ particle: String, after name: String) -> String {
        guard let last = name.unicodeScalars.last?.value, (0xAC00...0xD7A3).contains(last) else { return particle }
        let final = (last - 0xAC00) % 28
        switch particle {
        case "이", "가": return final == 0 ? "가" : "이"
        case "은", "는": return final == 0 ? "는" : "은"
        case "을", "를": return final == 0 ? "를" : "을"
        case "과", "와": return final == 0 ? "와" : "과"
        case "이랑", "랑": return final == 0 ? "랑" : "이랑"
        case "으로", "로": return final == 0 || final == 8 ? "로" : "으로"
        default: return particle
        }
    }
}
