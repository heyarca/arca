#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacActionsPreviews {
    static func render(to dir: URL) {
        let (container, seeds) = ActionsCraftPreviews.seeded(sent: false)
        let reply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid", threadTs: "fixture-only",
                                  author: "Rowan", original: "Please share the notes from our fictional planning call.",
                                  draft: "Hi Rowan,\nThanks for the planning call.\nThe revised outline is attached.\nPlease share your feedback by Friday.\n\nBest,\nAvery")
        reply.subject = "Planning call: recap and next steps"
        reply.question = "Email to Rowan"
        reply.attachmentName = "planning-outline.pdf"
        container.mainContext.insert(reply)
        let task = seeds.followUp
        task.title = "Planning call follow-up"
        task.resultMarkdown = reply.draft + "\nrowan@example.invalid"
        seeds.seedMeeting.title = "Planning call"
        let suggestion = TodoTask(title: "Book a room for Friday", actionKind: .broad,
                                  autonomyRationale: "I can look for a room, then ask before booking.", source: "preview")
        let running = TodoTask(title: "Prepare the planning recap", actionKind: .draft, source: "preview")
        running.state = .running
        var step = PlanStep(kind: .todo, title: "Read the planning notes")
        step.begin()
        running.planJSON = ActionPlan.encode([step])
        let done = TodoTask(title: "Summarized the planning notes", actionKind: .draft, source: "preview")
        done.state = .done
        done.resultMarkdown = "Fictional recap. No recording, sending, or real task execution occurred."
        let proposal = ActionProposal(kind: "task", source: "paste", sender: "Rowan", subject: "Review the planning outline",
                                      summary: "A fictional outline is ready to review.", question: "Add a review task?", payloadJSON: "{}")
        [suggestion, running, done].forEach { container.mainContext.insert($0) }
        container.mainContext.insert(proposal)
        container.mainContext.processPendingChanges()
        let tasks = [task, suggestion, running, done]
        let sessions = [seeds.seedMeeting]
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            func capture(_ name: String, _ view: some View, size: NSSize = NSSize(width: 1208, height: 900)) {
                MacWindowPreviews.capture(view.modelContainer(container), size: size, scheme: scheme,
                                          to: dir.appendingPathComponent("mac-actions-\(name)-\(suffix).png"))
            }
            capture("review", MacActionsContent(tasks: tasks, replies: [reply], proposals: [], sessions: sessions))
            capture("project", MacActionsContent(tasks: tasks, replies: [], proposals: [], sessions: sessions))
            capture("running", MacActionsContent(tasks: tasks, replies: [], proposals: [], sessions: sessions, segment: .running))
            capture("done", MacActionsContent(tasks: tasks, replies: [], proposals: [], sessions: sessions, segment: .done))
            capture("empty", MacActionsContent(tasks: [], replies: [], proposals: [], sessions: []))
            capture("proposal", MacActionsContent(tasks: [], replies: [], proposals: [proposal], sessions: []))
            capture("narrow", MacActionsContent(tasks: tasks, replies: [reply], proposals: [], sessions: sessions),
                    size: NSSize(width: 822, height: 700))
            capture("reply-edit", ReplyApprovalRow(proposal: reply).padding(20).background(ArcaTheme.bg),
                    size: NSSize(width: 460, height: 700))
        }
        reply.stateRaw = "failed"
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(MacActionsContent(tasks: tasks, replies: [reply], proposals: [], sessions: sessions)
                .modelContainer(container), size: NSSize(width: 1208, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-actions-failed-\(scheme == .light ? "light" : "dark").png"))
        }
        reply.stateRaw = "proposed"
        reply.question = "A very long draft title that must wrap without losing the send controls or covering the source column"
        reply.draft = "안녕하세요. 오늘 논의한 내용을 정리했어요.\n검토할 문서와 다음 단계를 확인해 주세요.\n\n이 메시지는 렌더 검사용 가상 초안이에요."
        var many: [TodoTask] = []
        for index in 1...30 {
            let item = TodoTask(title: "Planning item \(index): a longer title for the task list")
            container.mainContext.insert(item)
            many.append(item)
        }
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(MacActionsContent(tasks: many, replies: [reply], proposals: [], sessions: [])
                .modelContainer(container), size: NSSize(width: 1208, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-actions-long-korean-many-\(scheme == .light ? "light" : "dark").png"))
        }
    }
}
#endif
