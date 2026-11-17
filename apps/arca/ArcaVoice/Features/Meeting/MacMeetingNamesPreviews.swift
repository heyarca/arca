#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

/// A fictional Meet call run through the real merge and the real roster
/// mapper (active-speaker sightings → names), shown in the note page before and
/// after. The merge keeps every microphone line, so the echoed lines stay.
/// No call, account or network involved.
@MainActor
enum MacMeetingNamesPreviews {
    private static let container: ModelContainer = {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self, TodoTask.self, TaskStep.self,
                             ChatLogEntry.self, MemoryFact.self, ReplyProposal.self, ActionProposal.self])
        return try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }()

    static let lines: [(String, Double, Double, CaptureChannel)] = [
        ("사전에 엄청 자세히 준비해 주셔서 감사해요.", 0, 3.2, .systemAudio),
        ("사전에 엄청 자세히 준비해주셔서 감사해요", 0.4, 3.6, .microphone),
        ("네, 그럼 바로 시작할게요.", 4.5, 6, .microphone),
        ("첫 번째 안건은 베타 일정이에요.", 7, 10, .systemAudio),
        ("첫 번째 안건은 베타 일정이에요", 7.3, 10.2, .microphone),
        ("저는 디자인 쪽 피드백을 먼저 드릴게요.", 12, 15, .systemAudio),
        ("저는 디자인 쪽 피드백을 먼저 드릴게요", 12.2, 15.4, .microphone),
        ("좋아요, 월요일까지 정리해서 보낼게요.", 17, 19.5, .microphone),
    ]

    static func render(to directory: URL) {
        RecordingCoordinator.assertCalendarLookupLifetime()
        let startedAt = Calendar.current.date(bySettingHour: 15, minute: 0, second: 0, of: .now)!
        let turns = lines.map { text, start, end, channel in
            SpeakerTurn(speakerKey: channel == .microphone ? "owner" : "systemAudio:S1", text: text,
                        start: start, end: end, channel: channel,
                        voice: channel == .systemAudio ? (start < 11 ? "0/speaker_0" : "0/speaker_1") : nil)
        }
        // Before: today's output — every line kept, remote voices filed as "Other".
        let before = make("before", startedAt: startedAt, segments: turns.map {
            ($0.text, $0.start, $0.end, $0.channel, $0.channel == .microphone ? "Me" : "Other")
        })
        // After: synthetic active-speaker sightings name the voices.
        let merged = TranscriptMerger.merge(ownerName: "Me", channelTurns: Dictionary(grouping: turns, by: \.channel))
        let keyed = merged.turns.map { turn -> SpeakerTurn in
            var turn = turn
            if turn.channel == .systemAudio { turn.speakerKey = turn.voice == "0/speaker_0" ? "Speaker 1" : "Speaker 2" }
            return turn
        }
        let sightings = [(1.5, "Rowan Kim"), (8.0, "Rowan Kim"), (13.0, "Juniper Lee")].map {
            RosterSnapshot(capturedAt: startedAt.addingTimeInterval($0.0),
                           roster: MeetingRoster(participants: ["Rowan Kim", "Juniper Lee"], activeSpeaker: $0.1))
        }
        let renames = RosterNameMapper.renames(
            snapshots: sightings, startedAt: startedAt,
            remoteTurns: keyed.filter { $0.channel == .systemAudio }
                .map { .init(key: $0.speakerKey, start: $0.start, end: $0.end) },
            ownerName: "Me")
        let after = make("after", startedAt: startedAt, segments: keyed.map {
            ($0.text, $0.start, $0.end, $0.channel,
             $0.channel == .microphone ? "Me" : renames[$0.speakerKey] ?? $0.speakerKey)
        })
        after.participants = [MeetingParticipant(name: "Rowan Kim", email: "rowan@example.com", origin: .screen),
                              MeetingParticipant(name: "Juniper Lee", origin: .screen)]
        try? container.mainContext.save()
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for (key, session) in [("before", before), ("after", after)] {
                MacWindowPreviews.capture(
                    CompanionHomeView.preview(initialSection: .library, selectedSession: session)
                        .modelContainer(container),
                    size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("mac-meeting-names-\(key)-\(suffix).png"))
            }
        }
    }

    private static func make(_ key: String, startedAt: Date,
                             segments: [(String, Double, Double, CaptureChannel, String)]) -> RecordingSession {
        let session = RecordingSession(title: key == "before" ? "가상 베타 일정 회의 (전)" : "가상 베타 일정 회의 (후)",
                                       source: .macMeeting, directoryName: "meeting-names-\(key)", createdAt: startedAt)
        session.state = .ready
        session.duration = 20
        session.meetingApp = "Google Meet"
        session.segments = segments.map {
            StoredSegment(text: $0.0, start: $0.1, end: $0.2, channel: $0.3, speakerKey: $0.4, isFinal: true)
        }
        container.mainContext.insert(session)
        return session
    }
}
#endif
