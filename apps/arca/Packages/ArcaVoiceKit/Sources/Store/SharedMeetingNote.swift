import Foundation

/// Canonical engine output for shared notes. Date/time are already local strings;
/// renderers never consult the wall clock or infer facts. Schema v1 is shared
/// with notes-renderer.cjs; golden tests compare the UTF-8 output byte for byte.
public struct SharedMeetingNote: Codable, Sendable {
    public struct Evidence: Codable, Sendable {
        public var start: Double
        public var speaker: String
        public var text: String?
    }
    public struct Action: Codable, Sendable {
        public var text: String
        public var assignee: String?
        public var due: String?
        public var evidence: [Evidence]
    }
    public struct Turn: Codable, Sendable {
        public var start: Double
        public var end: Double
        public var speaker: String
        public var text: String
    }
    public var schemaVersion: Int
    public var title: String
    public var date: String
    public var time: String
    public var workspaceName: String?
    public var participants: [String]
    public var summary: [String]
    public var decisions: [String]
    public var actions: [Action]
    public var transcript: [Turn]
    public var durationSeconds: TimeInterval? = nil

    public func render(as format: MeetingNoteFormat) -> String {
        precondition(schemaVersion == 1, "unsupported_note_version")
        var lines = ["\(Self.day(date)) \(Self.clean(title)) 정리드려요", ""]
        lines += summary.map(Self.clean).filter { !$0.isEmpty }
        if !decisions.isEmpty { lines += ["", "결정사항"] + decisions.map(Self.clean).filter { !$0.isEmpty } }
        let ordered = actions.enumerated().sorted {
            let a = $0.element.assignee?.isEmpty != false ? 1 : 0
            let b = $1.element.assignee?.isEmpty != false ? 1 : 0
            return (a, $0.offset) < (b, $1.offset)
        }.map(\.element)
        if !ordered.isEmpty {
            lines += ["", "할 일"]
            lines += ordered.map { a in
                let name = Self.clean(a.assignee ?? "")
                let who = name.isEmpty ? "담당 확인 필요" : (name.hasSuffix("님") ? name : name + "님")
                return "\(who): \(Self.clean(a.text))" + (a.due.map { " (\(Self.day($0))까지)" } ?? "")
            }
        }
        let text = lines.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        if format != .markdown { return text }
        return text.components(separatedBy: "\n").enumerated().map { i, line in
            i == 0 ? "# " + line : (["결정사항", "할 일"].contains(line) ? "## " + line : line)
        }.joined(separator: "\n")
    }

    static func day(_ value: String) -> String {
        let p = value.split(separator: "-")
        if p.count == 3, p[0].count == 4, let m = Int(p[1]), let d = Int(p[2]) { return "\(m)/\(d)" }
        return clean(value)
    }

    static func clean(_ value: String) -> String {
        var s = value
        for (pattern, replacement) in [
            (#"\[([^\]]+)\]\(([^)]+)\)"#, "$1 ($2)"),
            (#"[#*`_\[\]-]"#, ""),
            (#"(?m)^\s*[-+]\s*"#, "")
        ] {
            if let re = try? NSRegularExpression(pattern: pattern) {
                s = re.stringByReplacingMatches(in: s, range: NSRange(s.startIndex..., in: s), withTemplate: replacement)
            }
        }
        return s.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
