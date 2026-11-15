#if DEBUG && os(macOS)
import AppKit
import SwiftData
import SwiftUI
import ArcaVoiceKit

@MainActor
enum MacMarkdownAdvicePreviews {
    static func render(to directory: URL, container: ModelContainer) {
        let session = RecordingSession(title: "Literal **session title**", source: .voiceMemo,
                                       directoryName: "markdown-advice-synthetic")
        session.state = .ready
        let note = SessionNote()
        note.summaryMarkdown = """
        **Fictional recap:** Juniper reviews `draft.md` with [Rowan](https://example.com).

        ## Discussion
        > Keep **the quoted decision** with its context.

        - Review the **draft**.
        - Preserve \\(x_1 + x_2\\) literally.

        ```swift
        let marker = "**literal**"

            let path = "sample.md"
        ```
        """
        note.decisionsJSON = try! JSONEncoder().encode([
            "**결정 ‘확인’**을 기록하고 [source](https://example.com)를 읽어요.",
            "Keep `**code**` and \\(x_1\\) unchanged."
        ])
        note.actionItemsJSON = try! JSONEncoder().encode([
            MeetingNotes.ActionItem(text: "Review **the draft** and `sample.md`.",
                                    assigneeName: "Literal **Juniper**"),
            MeetingNotes.ActionItem(text: "Read [the source](https://example.com) before the fictional handoff.",
                                    assigneeName: "Fictional Rowan")
        ])
        session.note = note
        session.segments = [StoredSegment(text: "Original **transcript** and `code` stay literal.",
            start: 0, end: 4, channel: .microphone, speakerKey: "Literal **speaker**", isFinal: true)]
        container.mainContext.insert(session)

        let plain = RecordingSession(title: "Plain summary", source: .voiceMemo,
                                     directoryName: "markdown-advice-plain")
        let plainNote = SessionNote()
        plainNote.summaryMarkdown = "A plain fictional summary keeps its original visual role."
        plain.note = plainNote
        plain.state = .ready
        container.mainContext.insert(plain)
        let code = RecordingSession(title: "Code-only summary", source: .voiceMemo,
                                    directoryName: "markdown-advice-code")
        let codeNote = SessionNote()
        codeNote.summaryMarkdown = "```swift\nlet marker = \"**literal**\"\n```"
        code.note = codeNote
        code.state = .ready
        container.mainContext.insert(code)
        let coach = VitalsCoachResult(
            headline: "**Fictional advice:** keep a steady routine.",
            sleepAdvice: ["Try **a quiet evening**; keep `screen_off` literal."],
            focusAdvice: ["Read [the guide](https://example.com) before your **focus time**."],
            oneThing: "Protect **one break** and preserve \\(x_1\\).")
        let handled = [ZoneEngine.HandledItem(summary: "Original **mail subject**",
            action: "**Deferred** the fictional item; see [context](https://example.com).")]
        let attention = ZoneEngine.AttentionItem(title: "Original **inbound title**",
            context: "Original **body** and `source` remain literal.", choices: [
                ZoneEngine.Choice(label: "**Review** [the draft](https://example.com)",
                    explanation: "Keep **the decision** with `sample.md`; this button owns the action.",
                    isRecommended: false, executionPlan: nil),
                ZoneEngine.Choice(label: "Handle it myself", explanation: "Plain generated explanation.",
                    isRecommended: false, executionPlan: nil)
            ])
        for scheme in [ColorScheme.light, .dark] {
            let appearance = scheme == .light ? "light" : "dark"
            MacWindowPreviews.capture(
                SessionDetailView.previewMarkdown(session: session)
                    .padding(16).frame(width: 460, height: 1440, alignment: .topLeading)
                    .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
                    .modelContainer(container),
                size: NSSize(width: 460, height: 1440), scheme: scheme,
                to: directory.appendingPathComponent("md-session-notes-narrow-\(appearance).png"))
            MacWindowPreviews.capture(
                VStack(alignment: .leading, spacing: 16) {
                    VitalsView.previewMarkdownCoach(coach)
                        .allowsHitTesting(false)
                    ZoneReportView.previewMarkdown(handled: handled, attention: attention)
                }
                .padding(16).frame(width: 460, height: 1120, alignment: .topLeading)
                .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg),
                size: NSSize(width: 460, height: 1120), scheme: scheme,
                to: directory.appendingPathComponent("md-session-advice-narrow-\(appearance).png"))
            MacWindowPreviews.capture(
                VStack(alignment: .leading, spacing: 16) {
                    SessionListView.previewMarkdownRow(session)
                    SessionListView.previewMarkdownRow(plain)
                    SessionListView.previewMarkdownRow(code)
                    CompanionHomeView.previewMarkdownRemark("**Fictional remark:** read [the recap](https://example.com) and keep `sample.md` nearby. A longer ending verifies the existing three-line limit on this narrow surface.")
                    SessionDetailView.previewMarkdownNote("Plain fictional note.")
                    SessionDetailView.previewMarkdownNote("**Streaming thought** with `code`\n\n```swift\nlet marker = \"**unfinished**\"")
                }
                .padding(16).frame(width: 400, height: 920, alignment: .topLeading)
                .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
                .modelContainer(container),
                size: NSSize(width: 400, height: 920), scheme: scheme,
                to: directory.appendingPathComponent("md-session-previews-narrow-\(appearance).png"))
        }
    }
}
#endif
