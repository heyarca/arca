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
        var content = MeetingNoteMarkdown.Content(
            title: session.title,
            date: session.createdAt,
            summary: summary,
            decisions: MeetingNoteMarkdown.decodeDecisions(from: note.decisionsJSON),
            actionItems: MeetingNoteMarkdown.decodeActionItems(from: note.actionItemsJSON),
            durationSeconds: session.duration)
        content.actionItemDetails = MeetingNoteMarkdown.decodeActionItemDetails(from: note.actionItemsJSON)
        return content
    }

    @MainActor
    public static func text(for session: RecordingSession, as format: MeetingNoteFormat,
                            calendar: Calendar = .current) -> String? {
        content(for: session).map { MeetingNoteMarkdown.render($0, as: format, calendar: calendar) }
    }

    @MainActor
    public static func pdf(for session: RecordingSession, calendar: Calendar = .current) -> Data? {
        content(for: session).map { MeetingNotePDF.data($0, calendar: calendar) }
    }

    /// Writes the PDF to a temporary file named after the recording.
    @MainActor
    public static func pdfFile(for session: RecordingSession, calendar: Calendar = .current) -> URL? {
        guard let data = pdf(for: session, calendar: calendar) else { return nil }
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(session.transcriptFileStem) \(L("회의록", "notes")).pdf")
        return (try? data.write(to: url, options: .atomic)).map { url }
    }
}
