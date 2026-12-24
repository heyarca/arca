import ArcaVoiceCore
import Foundation

extension SpeakerRecord {
    /// Who a new name belongs to, among the people already remembered.
    ///
    /// Someone known by that name comes first. The record under the old label
    /// is reused only when the user edits that person, or when the label was a
    /// stand-in ("화자 2"). Otherwise correcting a wrong guess (지훈 → 서연)
    /// would turn the remembered 지훈, address included, into 서연.
    public static func known(as name: String, before old: String, editsPerson: Bool,
                             in records: [SpeakerRecord]) -> SpeakerRecord? {
        func find(_ wanted: String) -> SpeakerRecord? {
            records.first { $0.name.caseInsensitiveCompare(wanted) == .orderedSame }
        }
        return find(name) ?? (editsPerson || SpeakerLabel.needsName(old) ? find(old) : nil)
    }
}

extension RecordingSession {
    /// The label people see next to a transcript line.
    public func speakerLabel(for segment: StoredSegment) -> String {
        segment.relaySpeakerName ?? segment.speakerKey
            ?? (segment.channelRaw == CaptureChannel.microphone.rawValue ? L("나", "Me") : L("상대", "Other"))
    }

    /// Gives a voice its name everywhere: transcript, title, summary, topics,
    /// decisions and to-dos. The user's own typed notes stay as written.
    public func rename(speaker old: String, to new: String) {
        let new = new.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !new.isEmpty, new != old else { return }
        assign(segments.filter { speakerLabel(for: $0) == old }, to: new)
        renameInNotes(old, to: new)
    }

    private func renameInNotes(_ old: String, to new: String) {
        func renamed(_ text: String) -> String { SpeakerLabel.rename(old, to: new, in: text) }
        title = renamed(title)
        guard let note else { return }
        note.summaryMarkdown = note.summaryMarkdown.map(renamed)
        note.enhancedMarkdown = note.enhancedMarkdown.map(renamed)
        if note.relayTopicsJSON != nil {
            note.relayTopics = note.relayTopics.map {
                var topic = $0
                topic.title = renamed(topic.title)
                topic.body = renamed(topic.body)
                return topic
            }
        }
        if let data = note.decisionsJSON, let lines = try? JSONDecoder().decode([String].self, from: data) {
            let next = lines.map { SpeakerLabel.rename(old, to: new, inDecision: $0) }
            if next != lines { note.decisionsJSON = try? JSONEncoder().encode(next) }
        }
        if let data = note.actionItemsJSON,
           let items = try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data) {
            let next = items.map {
                var item = $0
                item.text = renamed(item.text)
                item.assigneeName = item.assigneeName.map { $0 == old ? new : renamed($0) }
                return item
            }
            if next != items { note.actionItemsJSON = try? JSONEncoder().encode(next) }
        }
    }

    /// Who says each line right now.
    public var speakerMarks: [SpeakerMark] { segments.map(SpeakerMark.init) }

    /// Notes say "Speaker 2" for a voice that got its name while they were
    /// being written. This lets them follow.
    /// - Parameter marks: from when their transcript was read.
    /// - Returns: what `text` has to say for it.
    @discardableResult
    public func renameNotes(since marks: [SpeakerMark], in text: String = "") -> String {
        // A single line of it can have gone to somebody else.
        let changes = Dictionary(grouping: marks, by: \.label).compactMap { old, lines -> (String, String)? in
            let names = Dictionary(grouping: lines) { $0.isUnchanged ? old : speakerLabel(for: $0.line) }
            guard let new = names.first(where: { 2 * $0.value.count > lines.count })?.key, new != old else { return nil }
            return (old, new)
        }.sorted { $0.0 < $1.0 }
        var text = text
        func write(_ old: String, _ new: String) {
            renameInNotes(old, to: new)
            text = SpeakerLabel.rename(old, to: new, in: text)
        }
        // Two people's names can change places. By way of numbers nobody has,
        // neither ends up as the other.
        let crosses = changes.contains { change in changes.contains { $0.0 == change.1 } }
        for (index, change) in changes.enumerated() { write(change.0, crosses ? "Speaker \(900 + index)" : change.1) }
        if crosses { for (index, change) in changes.enumerated() { write("Speaker \(900 + index)", change.1) } }
        return text
    }

    /// Moves only these lines to another speaker. A line that arrived from a
    /// paired device keeps its own label field, so the voice profile is untouched.
    public func assign(_ lines: [StoredSegment], to name: String) {
        for line in lines {
            if line.relaySpeakerName != nil { line.relaySpeakerName = name } else { line.speakerKey = name }
        }
    }
}

/// A line and who said it at one moment.
public struct SpeakerMark {
    let line: StoredSegment
    private let key: String?
    private let relayed: String?

    init(_ line: StoredSegment) {
        self.line = line
        key = line.speakerKey
        relayed = line.relaySpeakerName
    }

    /// How a transcript for the notes calls this speaker.
    var label: String { key ?? (line.channelRaw == CaptureChannel.microphone.rawValue ? "Me" : "Other") }
    var isUnchanged: Bool { line.speakerKey == key && line.relaySpeakerName == relayed }
}
