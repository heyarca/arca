import ArcaVoiceCore
import Foundation

/// Everything in a note that a person can change. A to-do's links and the
/// evidence behind it are the app's own.
///
/// `OwedPass.digest(of:)` is made from this and lies beside recordings: another
/// field or name here, and every note counts as edited.
public struct NoteContent: Encodable, Equatable, Sendable {
    private var summary: String
    private var decisions: [String]
    private var actionItems: [MeetingNotes.ActionItem]

    public init(_ note: SessionNote?) {
        summary = note?.summaryMarkdown ?? ""
        decisions = MeetingNoteMarkdown.decodeDecisions(from: note?.decisionsJSON)
        actionItems = (note?.actionItemsJSON
            .flatMap { try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: $0) } ?? []).map {
                MeetingNotes.ActionItem(text: $0.text, assigneeName: $0.assigneeName, due: $0.due,
                                        dueText: $0.dueText, dueDay: $0.dueDay, dueCleared: $0.dueCleared)
            }
    }

    fileprivate var isEmpty: Bool {
        summary.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && decisions.isEmpty && actionItems.isEmpty
    }

    fileprivate mutating func rename(_ old: String, to new: String) {
        summary = SpeakerLabel.rename(old, to: new, in: summary)
        decisions = decisions.map { SpeakerLabel.rename(old, to: new, inDecision: $0) }
        actionItems = actionItems.map { $0.renamed(old, to: new) }
    }
}

extension MeetingNotes.ActionItem {
    func renamed(_ old: String, to new: String) -> Self {
        var item = self
        item.text = SpeakerLabel.rename(old, to: new, in: text)
        item.assigneeName = assigneeName.map { $0 == old ? new : SpeakerLabel.rename(old, to: new, in: $0) }
        return item
    }
}

/// The notes of a recording at one moment. Writing new ones takes minutes, and
/// somebody can correct the old ones in the meantime.
public struct NotesMark {
    fileprivate let content: NoteContent
    fileprivate let renames: Int
}

extension RecordingSession {
    public var notesMark: NotesMark { NotesMark(content: NoteContent(note), renames: notesRenames.count) }

    /// Whether somebody has changed the notes since, here or on another device.
    /// A name for a voice is no such change: the notes follow it by themselves.
    /// Where there were none, there was nothing to change.
    public func notesChanged(since mark: NotesMark) -> Bool {
        guard !mark.content.isEmpty else { return false }
        var expected = mark.content
        for name in notesRenames.dropFirst(mark.renames) { expected.rename(name.old, to: name.new) }
        return NoteContent(note) != expected
    }
}
