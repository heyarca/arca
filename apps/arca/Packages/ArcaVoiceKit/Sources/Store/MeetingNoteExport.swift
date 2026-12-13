import Foundation
import ArcaVoiceCore

/// The stable way to get a recording's meeting note out of ARCA — for the
/// copy menu, the share sheet, Slack posting and company sharing alike.
///
/// Callers pass a session and a format; everything about how the note is
/// assembled (summary, decisions, per-person action items with their
/// evidence time, "담당 확인 필요") stays behind this API, so a sharing UI
/// never re-implements it or reaches into `SessionNote`'s JSON blobs.
///
///     MeetingNoteExport.text(for: session, as: .slack)   // Slack mrkdwn
///     MeetingNoteExport.text(for: session, as: .plain)   // no markup symbols
///     MeetingNoteExport.text(for: session, as: .markdown)
///     MeetingNoteExport.pdf(for: session)                // A4 PDF bytes
///     MeetingNoteExport.pdfFile(for: session)            // temp .pdf URL for a share sheet
///
/// All are nil when the session has no summary yet. Pure and synchronous;
/// call on the main actor (sessions are SwiftData models).
public enum MeetingNoteExport {
    /// The note as structured content, or nil before a summary exists.
    @MainActor
    public static func content(for session: RecordingSession) -> MeetingNoteMarkdown.Content? {
        guard let note = session.note,
              let summary = note.summaryMarkdown?.trimmingCharacters(in: .whitespacesAndNewlines),
              !summary.isEmpty else { return nil }
        let topics = note.relayTopics.map { "## \($0.title)\n\($0.body)" }
        var content = MeetingNoteMarkdown.Content(
            title: session.title,
            date: session.createdAt,
            summary: ([summary] + topics).joined(separator: "\n\n"),
            decisions: MeetingNoteMarkdown.decodeDecisions(from: note.decisionsJSON),
            actionItems: MeetingNoteMarkdown.decodeActionItems(from: note.actionItemsJSON),
            durationSeconds: session.duration)
        content.actionItemDetails = MeetingNoteMarkdown.decodeActionItemDetails(from: note.actionItemsJSON)
        return content
    }

    @MainActor
    public static func text(for session: RecordingSession, as format: MeetingNoteFormat,
                            calendar: Calendar = .current) -> String? {
        canonical(for: session, calendar: calendar)?.render(as: format)
    }

    /// Canonical JSON payload, shared by phone, Mac and Teams renderers.
    @MainActor
    public static func canonical(for session: RecordingSession, workspaceName: String? = nil,
                                 calendar: Calendar = .current) -> SharedMeetingNote? {
        guard let content = content(for: session) else { return nil }
        let day = DateFormatter()
        day.calendar = calendar
        day.timeZone = calendar.timeZone
        day.locale = Locale(identifier: "en_US_POSIX")
        day.dateFormat = "yyyy-MM-dd"
        let date = day.string(from: session.createdAt)
        day.dateFormat = "HH:mm"
        let time = day.string(from: session.createdAt)
        let turns = session.segments.sorted { $0.start < $1.start }
        var names: [String] = []
        for turn in turns {
            if let name = turn.relaySpeakerName ?? turn.speakerKey, !name.isEmpty, !names.contains(name) { names.append(name) }
        }
        return SharedMeetingNote(
            schemaVersion: 1, title: content.title, date: date, time: time,
            workspaceName: workspaceName, participants: names,
            summary: content.summary.components(separatedBy: "\n").filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty },
            decisions: content.decisions,
            actions: (content.actionItemDetails ?? []).map { item in
                let due = item.due.map { d -> String in
                    day.dateFormat = "yyyy-MM-dd"
                    return day.string(from: d)
                } ?? item.dueText
                return SharedMeetingNote.Action(text: item.text, assignee: item.assigneeName, due: due,
                    evidence: (item.evidence ?? []).map { .init(start: $0, speaker: item.assigneeName ?? "", text: nil) })
            },
            transcript: turns.map { .init(start: $0.start, end: $0.end, speaker: $0.relaySpeakerName ?? $0.speakerKey ?? "참석자", text: $0.text) },
            durationSeconds: content.durationSeconds)
    }

    @MainActor
    public static func pdf(for session: RecordingSession, calendar: Calendar = .current,
                           approvedSummary: String? = nil) -> Data? {
        guard var note = canonical(for: session, calendar: calendar) else { return nil }
        if let approvedSummary { note.summary = approvedSummary.components(separatedBy: "\n") }
        return MeetingNotePDF.data(note, includeTranscript: false)
    }

    /// Writes a snapshot in its own directory so another export cannot overwrite it.
    /// An approved summary edit can replace the stored summary for this delivery.
    @MainActor
    public static func pdfFile(for session: RecordingSession, calendar: Calendar = .current,
                               approvedSummary: String? = nil) -> URL? {
        guard let data = pdf(for: session, calendar: calendar, approvedSummary: approvedSummary),
              !data.isEmpty else { return nil }
        let manager = FileManager.default
        let directory = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let url = directory.appendingPathComponent("\(session.transcriptFileStem) \(L("회의록", "notes")).pdf")
        do {
            try manager.createDirectory(at: directory, withIntermediateDirectories: false)
            try data.write(to: url, options: .atomic)
            return url
        } catch {
            try? manager.removeItem(at: directory)
            return nil
        }
    }
}
