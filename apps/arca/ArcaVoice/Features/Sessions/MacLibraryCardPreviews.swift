#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

/// Library cards (topic tile, two-to-three-line summary, faces) and the chat
/// composer right after an image paste. Every name and photo is fictional.
@MainActor
enum MacLibraryCardPreviews {
    private static let container: ModelContainer = {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self, TodoTask.self, TaskStep.self,
                             ChatLogEntry.self, MemoryFact.self, ReplyProposal.self, ActionProposal.self])
        return try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }()

    static func render(to directory: URL) {
        let context = container.mainContext
        // Portraits are drawn locally so the render needs no network.
        let rowan = "https://example.com/fictional/rowan.png", juniper = "https://example.com/fictional/juniper.png"
        LibraryPeopleDirectory.shared.setPreviewPeople([
            LibraryCard.KnownPerson(id: "p-rowan", name: "Rowan Kim", emails: ["rowan@example.com"], photoURL: rowan),
            LibraryCard.KnownPerson(id: "p-juniper", name: "Juniper Lee", photoURL: juniper),
        ], photos: [rowan: portrait(0xE8590C), juniper: portrait(0x2A5FC4)])
        let base = Calendar.current.date(bySettingHour: 16, minute: 30, second: 0, of: .now)!
        let fixtures: [(String, String, [String], [MeetingParticipant], SessionSource, Double)] = [
            ("📸 Fictional seed round call", "Rowan and Juniper walked a fictional investor through the seed round. The investor asked for the cap table and will send a term sheet next week; pricing stays open.",
             ["Rowan", "Juniper", "화자 3", "Me"], [MeetingParticipant(name: "Rowan Kim", email: "rowan@example.com")], .macMeeting, 0),
            ("가상 펌웨어 점검", "배터리 센서 값이 튀는 문제를 주니퍼와 확인했어요. 펌웨어 0.9.2에서 샘플링 주기를 늘리고, 금요일까지 양산 샘플 20개로 다시 재기로 했어요.\n\n## 주제별 상세\n\n- 센서 보정",
             ["Juniper Lee", "Me"], [], .voiceMemo, -2),
            ("Fictional design review", "**Summary**\n- skipped\n\nThe team reviewed the onboarding mockups in Figma. Five fictional guests agreed to cut the second screen and ship the simpler flow to beta on Monday.",
             ["Rowan Kim", "Juniper Lee", "Avery", "Sam Park", "Noa"], [], .macMeeting, -4),
            ("Fictional customer meeting", "Rowan reviewed the customer contract. The team will send a proposal tomorrow.", ["Rowan"], [], .macMeeting, -5),
            ("📸 Fictional receipt", "A fictional receipt captured for later reference.", [], [], .screenshot, -6),
            ("Fictional standup", "Fixed the deploy bug in the relay and moved the release to Thursday.", ["Speaker 1", "Speaker 2"], [], .voiceMemo, -26),
            ("가상 정산 메모", "11월 세금계산서 발행 일정과 비용 정산을 정리했어요.", [], [], .voiceMemo, -28),
            ("Recording Nov 6, 08:56", "", [], [], .voiceMemo, -30),
        ]
        var first: RecordingSession?
        for (index, fixture) in fixtures.enumerated() {
            let (title, summary, speakers, participants, source, hours) = fixture
            let session = RecordingSession(title: title, source: source, directoryName: "card-fixture-\(index)",
                                           createdAt: base.addingTimeInterval(hours * 3600))
            session.state = .ready
            session.duration = Double(12 + index * 7) * 60
            if source == .macMeeting { session.meetingApp = index == 0 ? "Zoom" : "Google Meet" }
            session.participants = participants
            if !summary.isEmpty {
                let note = SessionNote()
                note.summaryMarkdown = summary
                session.note = note
            }
            session.segments = speakers.enumerated().map { offset, name in
                StoredSegment(text: "Fictional line.", start: Double(offset * 5), end: Double(offset * 5 + 4),
                              channel: .microphone, speakerKey: name, isFinal: true)
            }
            context.insert(session)
            if first == nil { first = session }
        }
        try? context.save()
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            MacWindowPreviews.capture(
                CompanionHomeView.preview(initialSection: .library, selectedSession: first).modelContainer(container),
                size: NSSize(width: 1440, height: 900), scheme: scheme,
                to: directory.appendingPathComponent("mac-library-cards-\(suffix).png"))
            MacWindowPreviews.capture(
                SessionListView(selection: .constant(first), showRecorder: .constant(false))
                    .environment(AppServices.shared.coordinator)
                    .modelContainer(container)
                    .padding(.vertical, 12).background(ArcaTheme.bg),
                size: NSSize(width: 380, height: 900), scheme: scheme,
                to: directory.appendingPathComponent("mac-library-cards-list-\(suffix).png"))
            MacWindowPreviews.capture(
                VStack(alignment: .leading, spacing: 14) {
                    Text(L("⌘V로 붙여넣은 스크린샷", "Screenshot pasted with ⌘V"))
                        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold).foregroundStyle(ArcaTheme.mute)
                    CompanionChatInput(text: .constant(L("이 화면에서 뭐가 문제야?", "What's wrong on this screen?")),
                                       onSend: {}, onSendImage: { _ in })
                        .previewAttachment(screenshotFixture())
                    Spacer(minLength: 0)
                }
                .padding(20).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(ArcaTheme.bg),
                size: NSSize(width: 640, height: 220), scheme: scheme,
                to: directory.appendingPathComponent("mac-chat-paste-chip-\(suffix).png"))
        }
    }

    /// A fictional "screenshot": a window with a title bar and a red error banner,
    /// run through the same pasteboard→JPEG path a real ⌘V takes.
    static func screenshotFixture() -> Data {
        let size = NSSize(width: 1200, height: 800)
        let image = NSImage(size: size, flipped: true) { rect in
            NSColor(white: 0.97, alpha: 1).setFill(); rect.fill()
            NSColor(white: 0.88, alpha: 1).setFill(); NSRect(x: 0, y: 0, width: rect.width, height: 70).fill()
            for (i, color) in [NSColor.systemRed, .systemYellow, .systemGreen].enumerated() {
                color.setFill(); NSBezierPath(ovalIn: NSRect(x: 24 + i * 34, y: 24, width: 22, height: 22)).fill()
            }
            NSColor.systemRed.withAlphaComponent(0.85).setFill()
            NSBezierPath(roundedRect: NSRect(x: 80, y: 140, width: 1040, height: 120), xRadius: 18, yRadius: 18).fill()
            NSColor(white: 0.8, alpha: 1).setFill()
            for row in 0..<5 {
                NSBezierPath(roundedRect: NSRect(x: 80, y: 320 + row * 80, width: 1040 - row * 120, height: 36),
                             xRadius: 8, yRadius: 8).fill()
            }
            return true
        }
        let png = NSBitmapImageRep(data: image.tiffRepresentation!)!.representation(using: .png, properties: [:])!
        return ChatImagePaste.Contents(imageData: [png]).jpeg!
    }

    private static func portrait(_ hex: UInt32) -> Data {
        let image = NSImage(size: NSSize(width: 96, height: 96), flipped: false) { rect in
            NSColor(ArcaTheme.surface3).setFill(); rect.fill()
            let tone = NSColor(Color(hex: hex))
            tone.withAlphaComponent(0.35).setFill(); rect.fill()
            tone.setFill()
            NSBezierPath(ovalIn: NSRect(x: 30, y: 46, width: 36, height: 36)).fill()
            NSBezierPath(ovalIn: NSRect(x: 14, y: -30, width: 68, height: 70)).fill()
            return true
        }
        return NSBitmapImageRep(data: image.tiffRepresentation!)!.representation(using: .png, properties: [:])!
    }
}
#endif
