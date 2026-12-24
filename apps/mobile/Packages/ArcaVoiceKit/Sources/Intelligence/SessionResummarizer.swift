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
    public static func transcript(from record: RecordingSession) -> AttributedTranscript {
        let turns = orderedSegments(record)
            .map { segment -> SpeakerTurn in
                let channel = CaptureChannel(rawValue: segment.channelRaw) ?? .microphone
                let key = segment.speakerKey ?? (channel == .microphone ? "Me" : "Other")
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

    /// Regenerates this session's note in place, replacing the old one.
    @discardableResult
    public static func resummarize(
        _ record: RecordingSession,
        using summarizer: any Summarizer
    ) async throws -> MeetingNotes {
        let rebuilt = transcript(from: record), marks = record.speakerMarks
        guard !rebuilt.turns.isEmpty else { throw ResummarizeError.noStoredTranscript }

        let rough = record.note?.roughMarkdown ?? ""
        let userNotes = rough.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : rough
        let style: NoteStyle = userNotes == nil ? .meetingSummary : .enhancedNotes
        var notes = try await summarizer.summarize(rebuilt, userNotes: userNotes, style: style)
        // Cancelled can mean that the recording was deleted.
        try Task.checkCancellation()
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
        // The title is deliberately left alone: a backfill silently renaming a
        // library of past meetings is not what the user asked for.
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

    // MARK: - One-time bulk backfill

    public struct BackfillReport: Sendable, Equatable {
        public var regenerated: Int = 0
        /// Had a note but no stored transcript left to work from.
        public var skipped: Int = 0
        public var failures: [String] = []
    }

    /// Re-summarizes every session that already carries a note written by the
    /// old shallow schema.
    ///
    /// Sequential with a pause between sessions on purpose — a library of a
    /// hundred meetings fired concurrently would hit the provider's rate limit
    /// and stall behind retries. Each session is awaited, so the main thread is
    /// never blocked; failures are collected and the sweep keeps going.
    public static func backfillDetailedSummaries(
        context: ModelContext,
        summarizer: any Summarizer,
        throttle: Duration = .seconds(2),
        log: ((String) -> Void)? = nil
    ) async -> BackfillReport {
        var report = BackfillReport()
        let sessions = (try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []
        let candidates = sessions.filter { record in
            guard let note = record.note, let summary = note.summaryMarkdown else { return false }
            return !summary.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
        guard !candidates.isEmpty else { return report }
        log?("detailed-summary backfill: \(candidates.count) session(s) to redo")

        for record in candidates {
            guard canResummarize(record) else {
                report.skipped += 1
                log?("detailed-summary backfill: skipped \(record.directoryName) — no stored transcript")
                continue
            }
            do {
                _ = try await resummarize(record, using: summarizer)
                report.regenerated += 1
            } catch {
                report.failures.append("\(record.directoryName): \(error.localizedDescription)")
                log?("detailed-summary backfill: failed \(record.directoryName) — \(error.localizedDescription)")
            }
            try? await Task.sleep(for: throttle)
        }
        log?("detailed-summary backfill: \(report.regenerated) redone, \(report.skipped) skipped, \(report.failures.count) failed")
        return report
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

    public var errorDescription: String? {
        switch self {
        case .noStoredTranscript:
            return "이 녹음에는 다시 요약할 받아쓰기가 없어요."
        }
    }
}
