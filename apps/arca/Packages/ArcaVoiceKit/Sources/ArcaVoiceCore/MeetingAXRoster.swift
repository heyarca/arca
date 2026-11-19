import Foundation

/// Reads who is in a call, and who is talking, from a meeting app's
/// accessibility tree instead of a screenshot.
///
/// The tree comes in as plain `Node`s so the rules below are testable without
/// a live Zoom or Chrome; `MeetingAXReader` in the app walks the real
/// AXUIElements into this shape.
public enum MeetingAXRoster {
    public struct Node: Sendable, Equatable {
        public var role: String
        public var title: String?
        public var value: String?
        public var label: String?
        public var children: [Node]

        public init(role: String, title: String? = nil, value: String? = nil, label: String? = nil,
                    children: [Node] = []) {
            self.role = role
            self.title = title
            self.value = value
            self.label = label
            self.children = children
        }

        var texts: [String] {
            [title, value, label].compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { !$0.isEmpty }
        }
    }

    public struct Reading: Sendable, Equatable {
        public var participants: [String]
        public var activeSpeaker: String?
        /// Meet's live captions, newest last: (speaker, text).
        public var captions: [Caption]
    }

    public struct Caption: Sendable, Equatable {
        public var speaker: String
        public var text: String
    }

    public enum App: Sendable { case zoom, meet }

    public static func read(_ root: Node, app: App) -> Reading {
        switch app {
        case .zoom: zoom(root)
        case .meet: meet(root)
        }
    }

    // MARK: Zoom

    /// Zoom's participants panel lists rows labelled "Rowan Kim, (Host), Mute
    /// audio, Video on"; video tiles say "Rowan Kim, talking" or carry the
    /// "Active speaker" description on the main view.
    static func zoom(_ root: Node) -> Reading {
        var names: [String] = []
        var active: String?
        walk(root) { node in
            for text in node.texts {
                let lower = text.lowercased()
                if lower.hasPrefix("active speaker") || lower.contains(", talking") || lower.contains("is talking")
                    || lower.contains("말하는 중") {
                    if let name = zoomName(text), active == nil { active = name }
                }
                if node.role == "AXRow" || node.role == "AXCell" || lower.contains("audio") || lower.contains("video")
                    || lower.contains("talking") || lower.contains("오디오") {
                    if let name = zoomName(text) { append(name, to: &names) }
                }
            }
        }
        return Reading(participants: names, activeSpeaker: active, captions: [])
    }

    /// The display name out of a Zoom row or tile description.
    static func zoomName(_ text: String) -> String? {
        var rest = text
        for prefix in ["Active speaker:", "Active speaker", "Active Speaker,"] where rest.hasPrefix(prefix) {
            rest = String(rest.dropFirst(prefix.count))
        }
        let first = rest.split(separator: ",").first.map(String.init) ?? rest
        var name = first
        for marker in [" is talking", " talking", " 말하는 중", "(Host)", "(Co-host)", "(Me)", "(나)", "(호스트)"] {
            name = name.replacingOccurrences(of: marker, with: "")
        }
        name = name.trimmingCharacters(in: .whitespacesAndNewlines.union(CharacterSet(charactersIn: ":-")))
        return plausibleName(name) ? name : nil
    }

    // MARK: Google Meet

    /// Meet's caption region is a group labelled "Captions"; each entry holds
    /// the speaker's name, then what they said. Participant tiles carry the
    /// name as their label, and the people panel is a list of the same.
    static func meet(_ root: Node) -> Reading {
        var names: [String] = []
        var captions: [Caption] = []
        var active: String?
        walk(root) { node in
            let label = node.texts.joined(separator: " ").lowercased()
            if label.contains("captions") || label.contains("자막") {
                captions += meetCaptions(node)
            }
            if node.role == "AXList", label.contains("participant") || label.contains("참여자") {
                for child in node.children {
                    if let name = child.texts.first.flatMap(meetName) { append(name, to: &names) }
                }
            }
        }
        for caption in captions { append(caption.speaker, to: &names) }
        active = captions.last?.speaker
        return Reading(participants: names, activeSpeaker: active, captions: captions)
    }

    /// Each child of the caption region is one speaker's block: a name
    /// element (often wrapping an image) then one or more text runs.
    static func meetCaptions(_ region: Node) -> [Caption] {
        region.children.compactMap { block in
            var texts: [String] = []
            walk(block) { node in texts += node.texts }
            guard texts.count >= 2, let name = meetName(texts[0]) else { return nil }
            let said = texts.dropFirst().filter { $0 != texts[0] }.joined(separator: " ")
            return said.isEmpty ? nil : Caption(speaker: name, text: said)
        }
    }

    static func meetName(_ text: String) -> String? {
        let name = text.replacingOccurrences(of: "(You)", with: "")
            .replacingOccurrences(of: "(나)", with: "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !["you", "나", "captions", "자막"].contains(name.lowercased()) else { return nil }
        return plausibleName(name) ? name : nil
    }

    // MARK: Shared

    /// A name, not a control: short, a few words, no UI verbs.
    static func plausibleName(_ name: String) -> Bool {
        guard (1...40).contains(name.count), name.split(separator: " ").count <= 4,
              name.contains(where: \.isLetter) else { return false }
        let lower = name.lowercased()
        let ui = ["mute", "unmute", "video", "audio", "share", "participants", "chat", "record", "leave",
                  "more", "reactions", "settings", "you", "me", "invite", "음소거", "비디오", "공유", "참가자",
                  "채팅", "나가기", "녹화", "더보기", "turn on", "turn off", "meeting", "zoom", "google meet"]
        return !ui.contains(where: { lower == $0 || lower.hasPrefix($0 + " ") })
    }

    static func append(_ name: String, to names: inout [String]) {
        if !names.contains(where: { $0.caseInsensitiveCompare(name) == .orderedSame }) { names.append(name) }
    }

    static func walk(_ node: Node, depth: Int = 0, _ visit: (Node) -> Void) {
        guard depth < 40 else { return }
        visit(node)
        for child in node.children { walk(child, depth: depth + 1, visit) }
    }
}
