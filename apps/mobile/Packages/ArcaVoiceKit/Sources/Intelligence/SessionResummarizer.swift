import Foundation
import SwiftData
import ArcaVoiceCore
import Store

/// Re-runs the summarizer over a session that is already stored.
///
/// No audio is touched and nothing is re-uploaded for transcription: the
/// transcript is rebuilt from the `StoredSegment`s already on disk (the same
/// rebuild `NotionDBAutoSync` does for its manual path) and only the notes are
/// regenerated. That is what makes it cheap enough to run over a whole library
/// after the summarizer's prompt and schema change.
@MainActor
public enum SessionResummarizer {
    /// Rebuilds the attributed transcript from stored segments.
    ///
    /// Segment `speakerKey` already holds the resolved display name once the
    /// quality pass has run, so it is used directly; a segment with no key
    /// falls back to the channel label used everywhere else ("Me"/"Other").
    /// On lines from the Mac the key can be an identifier. Their name comes with them.
    public static func transcript(from record: RecordingSession) -> AttributedTranscript {
        let turns = orderedSegments(record)
            .map { segment -> SpeakerTurn in
                let channel = CaptureChannel(rawValue: segment.channelRaw) ?? .microphone
                let key = segment.relaySpeakerName ?? segment.speakerKey ?? (channel == .microphone ? "Me" : "Other")
                return SpeakerTurn(
                    speakerKey: key,
                    text: segment.text,
                    start: segment.start,
                    end: segment.end,
                    channel: channel)
            }
        return AttributedTranscript(turns: turns, recordedAt: record.createdAt)
    }

    /// The session's segments in transcript order. SwiftData hands a
    /// relationship back in no particular order, so ties on `start` are broken
    /// on `end` and text — anything that maps a transcript's turns back onto
    /// these rows by index needs both reads to agree.
    public static func orderedSegments(_ record: RecordingSession) -> [StoredSegment] {
        record.segments.sorted { ($0.start, $0.end, $0.text) < ($1.start, $1.end, $1.text) }
    }

    /// True when there is stored transcript text worth re-summarizing.
    public static func canResummarize(_ record: RecordingSession) -> Bool {
        record.segments.contains { !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }

    /// Regenerates this session's note in place, replacing the old one. Throws
    /// `notesChanged` when somebody has corrected the old one meanwhile: that stays.
    /// - Parameter before: the notes that may be replaced. The ones there now, if nil.
    @discardableResult
    public static func resummarize(
        _ record: RecordingSession,
        using summarizer: any Summarizer,
        replacing before: NotesMark? = nil
    ) async throws -> MeetingNotes {
        let before = before ?? record.notesMark
        let rebuilt = transcript(from: record), marks = record.speakerMarks
        guard !rebuilt.turns.isEmpty else { throw ResummarizeError.noStoredTranscript }
        guard !record.notesChanged(since: before) else { throw ResummarizeError.notesChanged }

        let rough = record.note?.roughMarkdown ?? ""
        let userNotes = rough.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : rough
        let style: NoteStyle = userNotes == nil ? .meetingSummary : .enhancedNotes
        var notes = try await summarizer.summarize(rebuilt, userNotes: userNotes, style: style)
        // Cancelled can mean that the recording was deleted.
        try Task.checkCancellation()
        guard !record.notesChanged(since: before) else { throw ResummarizeError.notesChanged }
        notes.actionItems = ActionEvidence.check(notes.actionItems, transcript: rebuilt, ownerName: "")

        let note = record.note ?? SessionNote(roughMarkdown: rough)
        let relinked = relinked(notes.actionItems, to: note.actionItemsJSON)

        note.summaryMarkdown = notes.summaryMarkdown
        note.enhancedMarkdown = notes.enhancedNotesMarkdown ?? note.enhancedMarkdown
        note.decisionsJSON = try? JSONEncoder().encode(notes.decisions)
        note.actionItemsJSON = try? JSONEncoder().encode(relinked)
        record.note = note
        notes.title = record.renameNotes(since: marks, in: notes.title)
        notes.summaryMarkdown = note.summaryMarkdown ?? ""
        // The title is deliberately left alone: whoever asks for new notes
        // hasn't asked for another name for the meeting.
        record.touch()
        try record.modelContext?.save()
        return notes
    }

    /// Action items are rewritten wholesale, so anything the user had already
    /// pushed to their todo list or calendar would come back unlinked and get
    /// pushed a second time. Carries the links across by task text, each to one
    /// item: two people can have the same task.
    public static func relinked(_ items: [MeetingNotes.ActionItem], to previous: Data?) -> [MeetingNotes.ActionItem] {
        var links = decodeActionItems(previous).filter(\.isLinked)
        var relinked = items
        // The same person's first. A better transcript can also change whose it is.
        for sameOwner in [true, false] {
            for index in relinked.indices where !relinked[index].isLinked {
                guard let match = links.firstIndex(where: {
                    $0.text == relinked[index].text
                        && (!sameOwner || $0.assigneeName == relinked[index].assigneeName)
                }) else { continue }
                let link = links.remove(at: match)
                relinked[index].id = link.id
                relinked[index].todoTaskUID = link.todoTaskUID
                relinked[index].calendarEventID = link.calendarEventID
            }
        }
        return relinked
    }

    private static func decodeActionItems(_ data: Data?) -> [MeetingNotes.ActionItem] {
        guard let data,
              let items = try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data) else {
            return []
        }
        return items
    }
}

public enum ResummarizeError: Error, LocalizedError {
    case noStoredTranscript
    /// Somebody corrected the notes while new ones were being written.
    case notesChanged

    public var errorDescription: String? {
        switch self {
        case .noStoredTranscript:
            return L("이 녹음에는 다시 요약할 받아쓰기가 없어요.", "This recording has no transcript to summarize.")
        case .notesChanged:
            return L("쓰는 동안 회의록이 바뀌어서, 고친 내용을 그대로 뒀어요. 새로 쓰려면 다시 눌러 주세요.",
                     "The notes changed while I was writing, so I kept those changes. Try again if you want new ones.")
        }
    }
}
