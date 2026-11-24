#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

/// Before/after of the meeting speaker fix, rendered from a fixture of
/// `{start, end, channel, speaker, text}` rows (`-arcaRenderSpeakers <json> <dir>`).
/// The fixture carries timing and labels only; its text is placeholders, so
/// no meeting content ends up in a screenshot.
@MainActor
enum MacSpeakerPreviews {
    private struct Row: Decodable {
        var start: Double
        var end: Double
        var channel: String
        var speaker: String
        var text: String
    }

    private struct Fixture: Decodable {
        var before: [Row]
        var after: [Row]
    }

    static func render(fixture: URL, to directory: URL) {
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        guard let data = try? Data(contentsOf: fixture),
              let rows = try? JSONDecoder().decode(Fixture.self, from: data) else {
            print("[MacSpeakerPreviews] unreadable fixture")
            return
        }
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self, TodoTask.self, TaskStep.self,
                             ChatLogEntry.self, MemoryFact.self, ReplyProposal.self, ActionProposal.self])
        // One container: a second in-memory container of the same schema in
        // one process traps once views from the first are alive.
        let container = try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        let session = RecordingSession(title: "Recording Nov 23 23:40", source: .macMeeting,
            directoryName: "speakers-fixture",
            createdAt: Calendar.current.date(from: DateComponents(year: 2026, month: 11, day: 23, hour: 23, minute: 40))!)
        session.duration = 4828
        session.state = .ready
        let note = SessionNote()
        note.summaryMarkdown = "회의 내용은 비공개라 요약을 지웠어요. 화자와 시간만 실제 녹음 그대로예요."
        session.note = note
        container.mainContext.insert(session)
        for (key, list) in [("before", rows.before), ("after", rows.after)] {
            for segment in session.segments { container.mainContext.delete(segment) }
            session.segments.removeAll()
            for row in list {
                session.segments.append(StoredSegment(
                    text: row.text, start: row.start, end: row.end,
                    channel: CaptureChannel(rawValue: row.channel) ?? .microphone,
                    speakerKey: row.speaker, isFinal: true))
            }
            try? container.mainContext.save()
            for scheme in [ColorScheme.light, .dark] {
                MacWindowPreviews.capture(
                    CompanionHomeView.preview(initialSection: .library, selectedSession: session)
                        .modelContainer(container),
                    size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("mac-speakers-\(key)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(
                MacSettingsPage { VoiceEnrollmentSection() }.modelContainer(container),
                size: NSSize(width: 900, height: 520), scheme: scheme,
                to: directory.appendingPathComponent("mac-settings-my-voice-\(scheme == .light ? "light" : "dark").png"))
        }
    }
}
#endif
