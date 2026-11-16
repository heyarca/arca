#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

@MainActor
enum MacLibraryPreviews {
    private static let container: ModelContainer = {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self, TodoTask.self, TaskStep.self,
                             ChatLogEntry.self, MemoryFact.self, ReplyProposal.self, ActionProposal.self])
        return try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }()

    static func render(to directory: URL) {
        MacRecordingLayoutPreviews.render(to: directory)
        let session = LibraryCraftPreviews.seed(in: container.mainContext)
        session.title = "Juniper project review"
        session.createdAt = Calendar.current.date(bySettingHour: 14, minute: 0, second: 0, of: .now)!
        session.note?.summaryMarkdown = "Rowan will review the fictional contract draft by Friday. Juniper will send the recap after the call."
        session.note?.decisionsJSON = try! JSONEncoder().encode([
            "Rowan reviews the fictional contract draft by Friday.",
            "Juniper sends the recap and revised deck after the call."])
        session.segments[0].speakerKey = "Rowan"
        session.segments[1].speakerKey = "Juniper"
        let task = TodoTask(title: "Email to Rowan", actionKind: .send, source: "meeting:\(session.directoryName)")
        task.state = .needsUser
        task.resultMarkdown = "Fictional project recap. Nothing has been sent."
        container.mainContext.insert(task)
        session.note?.actionItemsJSON = try! JSONEncoder().encode([
            MeetingNotes.ActionItem(text: "Send the recap and revised deck", assigneeName: "Juniper", todoTaskUID: task.uid.uuidString),
            MeetingNotes.ActionItem(text: "Review the contract draft", assigneeName: "Rowan")])
        for (title, hours) in [("Design review", -3), ("Weekly standup", -25), ("Day wrap-up", -29)] {
            let item = RecordingSession(title: title, source: .voiceMemo,
                directoryName: "fictional-\(hours)", createdAt: session.createdAt.addingTimeInterval(Double(hours * 3600)))
            item.duration = 24 * 60
            item.state = .ready
            let note = SessionNote()
            note.summaryMarkdown = "A fictional project planning discussion."
            item.note = note
            container.mainContext.insert(item)
        }
        try? container.mainContext.save()
        for scheme in [ColorScheme.light, .dark] {
            capture(session, container: container, key: "note", scheme: scheme, directory: directory)
            session.title = "가상의 주니퍼 프로젝트 회의에서 논의한 다음 분기 제품 계획과 고객 인터뷰 결과 및 후속 작업 담당자 확인"
            capture(session, container: container, key: "note-long-korean", scheme: scheme, directory: directory)
            session.title = "Juniper project review"
            session.state = .processing
            capture(session, container: container, key: "note-processing", scheme: scheme, directory: directory)
            session.state = .ready
            session.processingError = "Fictional preview: summary could not be completed. Retry from More."
            capture(session, container: container, key: "note-error", scheme: scheme, directory: directory)
            session.processingError = nil
            let originalSummary = session.note?.summaryMarkdown
            session.note?.summaryMarkdown = "# Fictional discussion\n\n- Review the sample project timeline.\n- Confirm the next steps."
            session.note?.roughMarkdown = "Ask Rowan about the fictional handoff."
            capture(session, container: container, key: "note-no-lead", scheme: scheme, directory: directory)
            session.note?.summaryMarkdown = originalSummary
            session.note?.roughMarkdown = ""
            MacWindowPreviews.capture(
                ArcaHeaderRoundMenu(label: "More") { Button("Fictional item") {} }
                    .padding(20).background(ArcaTheme.bg),
                size: NSSize(width: 83, height: 83), scheme: scheme,
                to: directory.appendingPathComponent("mac-library-header-menu-\(scheme == .light ? "light" : "dark").png"))
        }
        for index in 0..<40 {
            let item = RecordingSession(title: "Fictional archived meeting \(index + 1)", source: .voiceMemo,
                directoryName: "many-fixture-\(index)", createdAt: .now.addingTimeInterval(Double(-(index + 3) * 86400)))
            item.state = .ready
            container.mainContext.insert(item)
        }
        try? container.mainContext.save()
        for scheme in [ColorScheme.light, .dark] {
            capture(session, container: container, key: "note-many-items", scheme: scheme, directory: directory)
            MacWindowPreviews.capture(CompanionLibraryView(selectedSession: .constant(nil),
                showRecorder: .constant(false), mode: .constant(.wiki))
                .environment(AppServices.shared.coordinator).modelContainer(container),
                size: NSSize(width: 1206, height: 900), scheme: scheme,
                to: directory.appendingPathComponent("mac-library-wiki-\(scheme == .light ? "light" : "dark").png"))
        }
        let coordinator = AppServices.shared.coordinator
        let previousNotes = coordinator.roughNotes
        coordinator.prepareInertRecordingPreview()
        defer {
            coordinator.resetInertRecordingPreview()
            coordinator.roughNotes = previousNotes
        }
        coordinator.roughNotes = "Ask about the timeline for the fictional project."
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(
                CompanionHomeView.preview(initialSection: .library, showingRecorder: true).modelContainer(container),
                size: NSSize(width: 1440, height: 900), scheme: scheme,
                to: directory.appendingPathComponent("mac-record-\(scheme == .light ? "light" : "dark").png"))
            capture(session, container: container, key: "note-while-recording", scheme: scheme, directory: directory)
        }
        MacParticipantsPreviews.render(to: directory)
        MacMarkdownAdvicePreviews.render(to: directory, container: container)
        MacLibraryRestPreviews.render(to: directory, container: container)
        MacMeetingNoteEditPreviews.render(to: directory)
    }

    private static func capture(_ session: RecordingSession, container: ModelContainer,
                                key: String, scheme: ColorScheme, directory: URL) {
        MacWindowPreviews.capture(
            CompanionHomeView.preview(initialSection: .library, selectedSession: session).modelContainer(container),
            size: NSSize(width: 1440, height: 900), scheme: scheme,
            to: directory.appendingPathComponent("mac-\(key)-\(scheme == .light ? "light" : "dark").png"))
    }
}
#endif
