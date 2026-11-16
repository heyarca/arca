#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacMarkdownTaskReaderPreviews {
    private static var containers: [ModelContainer] = []

    static func render(to directory: URL) {
        let (container, seeds) = ActionsCraftPreviews.seeded(sent: false)
        containers.append(container)
        let mixed = """
        ## Review **“초안”**을 확인해요
        A **clear decision** with `draft_file` and [source](https://example.invalid).

        - [x] Read the outline
        - [ ] Confirm the next step

        > Keep the source unchanged.

        ```swift
        let value = "**literal**"
        // [link](javascript:example)
        ```
        Escaped \\*literal\\*; math stays literal: $x_1 + y$.
        """
        let reply = ReplyProposal(source: "gmail", channel: "draft_user@example.invalid",
            author: "Avery_*", original: "Original **markers** and draft_file stay literal.", draft: mixed)
        reply.subject = "draft_file **literal subject**"
        reply.question = "Review **the draft** with `care`?"
        container.mainContext.insert(reply)
        let result = TodoTask(title: "result_file **literal title**", actionKind: .research, source: "preview")
        result.state = .done
        result.resultMarkdown = mixed
        let plain = TodoTask(title: "Plain result", actionKind: .research, source: "preview")
        plain.state = .done
        plain.resultMarkdown = "A plain sentence stays readable without Markdown."
        let streaming = TodoTask(title: "Partial result", actionKind: .research, source: "preview")
        streaming.state = .running
        streaming.resultMarkdown = "## Partial\nA **streaming\n```text\n**code stays literal**"
        let diagnostic = TodoTask(title: "Failed task", actionKind: .draft, source: "preview")
        diagnostic.state = .failed
        diagnostic.resultMarkdown = "Couldn't finish this. config_file *missing* at /tmp/a_b_c"
        [result, plain, streaming, diagnostic].forEach { container.mainContext.insert($0) }
        let proposal = ActionProposal(kind: "task", source: "paste", sender: "Avery_*",
            subject: "subject_file **literal**", summary: "Review **the outline** and `file_name`.",
            question: "### Suggested next steps\n- Read **the outline**\n- Check [source](https://example.invalid)", payloadJSON: "{}")
        let fallback = ActionProposal(kind: "task", source: "paste", sender: "Avery_*",
            subject: "subject_file **literal**", summary: "", question: "Plain generated question.", payloadJSON: "{}")
        container.mainContext.insert(proposal)
        container.mainContext.insert(fallback)
        var literalStep = PlanStep(kind: .todo, title: "draft_file **literal title**")
        literalStep.begin(); literalStep.finish(ref: "fixture")
        var reason = PlanStep(kind: .calendar, title: "Calendar title")
        reason.skip("No **time** supplied. Read [context](https://example.invalid).")
        seeds.seedMeeting.title = "meeting_file **literal title**"
        seeds.seedMeeting.note?.decisionsJSON = try? JSONEncoder().encode(["Review **the decision** with `care`."])
        seeds.followUp.title = "task_file **literal title**"
        let project = ActionsBoard.Project(session: seeds.seedMeeting, primary: seeds.followUp,
            openTasks: [], others: [MeetingNotes.ActionItem(text: "Review **the action**", assigneeName: "Avery_*")])
        let waiting = ActionsBoard.Project(session: seeds.betaMeeting, primary: nil, openTasks: [],
            others: [MeetingNotes.ActionItem(text: "Send **the revised plan**", assigneeName: "Avery_*")])
        let report = """
        ## Kept result
        A **generated** report with `report_file` and a [source](https://example.invalid).

        - [x] Read the outline
        - [ ] Confirm the dates
        """
        let now = Date.now
        // Step logs the engine writes: a desk run is .plan, three .step lines, then
        // .draft (send/broad) or a report .done (research/draft); approval adds a
        // .step. A quick run (TaskEngine.toss) writes the result and logs nothing.
        let deskRun: [TaskStepKind] = [.plan, .step, .step, .step]
        func keptResult(_ title: String, _ kind: TaskActionKind, _ text: String, _ steps: [TaskStepKind]) -> TodoTask {
            let task = TodoTask(title: title, actionKind: kind, source: "preview")
            task.state = .failed
            task.resultMarkdown = text
            container.mainContext.insert(task)
            for (offset, step) in steps.enumerated() {
                container.mainContext.insert(TaskStep(taskUID: task.uid, text: "Fixture \(step.rawValue)", kind: step,
                    at: now.addingTimeInterval(Double(offset - steps.count) * 60)))
            }
            return task
        }
        let keptCases = [
            keptResult("Draft, then cancelled", .send, report, deskRun + [.draft, .cancelled]),
            keptResult("Draft approved, then interrupted", .send, report, deskRun + [.draft, .step, .interrupted]),
            keptResult("Report, then a desk run interrupted", .research, report,
                       deskRun + [.done] + deskRun.prefix(2) + [.interrupted]),
            keptResult("Report, then a quick run interrupted", .research, "▸ Started",
                       deskRun + [.done, .interrupted]),
            keptResult("Run failure, then a rerun cancelled", .send, "Failed: config_file *missing* at /tmp/a_b_c",
                       deskRun.prefix(2) + [.failed] + deskRun.prefix(2) + [.cancelled]),
        ]
        let linkPreview = TodoTask(title: "Draft preview with an address", actionKind: .research, source: "preview")
        linkPreview.state = .done
        linkPreview.resultMarkdown = "Hi **Rowan**, the outline is attached. Reply to rowan@example.invalid or [the thread](https://example.invalid)."
        container.mainContext.insert(linkPreview)
        container.mainContext.processPendingChanges()

        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            func capture<V: View>(_ name: String, _ view: V) {
                MacWindowPreviews.capture(view.modelContainer(container)
                    .padding(16).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .background(ArcaTheme.bg).allowsHitTesting(false), size: NSSize(width: 1210, height: 1000), scheme: scheme,
                    settleNativeLayout: true,
                    to: directory.appendingPathComponent("md-task-readers-\(name)-\(suffix).png"))
            }
            capture("review", HStack(alignment: .top, spacing: 16) {
                column("Read-only draft") { ActionsReviewBody.previewDraft(subject: .proposal(reply)) }
                column("Editable source") { ActionsReviewBody.previewDraft(subject: .proposal(reply), editing: true) }
                column("Original evidence and task draft") {
                    ActionsReviewBody.previewSource(subject: .proposal(reply))
                    ActionsReviewBody.previewBody(subject: .task(result))
                }
            })
            capture("results", HStack(alignment: .top, spacing: 16) {
                column("Collapsed result") { ActionsTaskSheet.preview(task: result, expanded: false) }
                column("Expanded result") { ActionsTaskSheet.preview(task: result, expanded: true) }
                column("Plain, running and failed results") {
                    ActionsTaskSheet.preview(task: plain, expanded: true)
                    ActionsTaskSheet.preview(task: streaming, expanded: true)
                    ActionsTaskSheet.preview(task: diagnostic, expanded: true)
                }
            })
            capture("kept-drafts", HStack(alignment: .top, spacing: 16) {
                column("Kept draft, cancelled or interrupted") {
                    ForEach(keptCases.prefix(3)) { TodoTaskRow(task: $0, level: .readOnly, adaptiveStyle: true) }
                }
                column("Quick run and run failure") {
                    ForEach(keptCases.suffix(2)) { TodoTaskRow(task: $0, level: .readOnly, adaptiveStyle: true) }
                }
                column("Collapsed and expanded links") {
                    ActionsTaskSheet.preview(task: linkPreview, expanded: false)
                    ActionsTaskSheet.preview(task: linkPreview, expanded: true)
                }
            })
            capture("proposals", HStack(alignment: .top, spacing: 16) {
                column("Full question") { ProposalCard(proposal: proposal) }
                column("Compact and literal fallbacks") {
                    ProposalCard(proposal: proposal, compact: true)
                    ProposalCard(proposal: fallback, compact: true)
                    PlanStepList(steps: [literalStep, reason], adaptiveStyle: true, rerun: {})
                }
                column("Timeline source roles") {
                    ActionsProjectCard(project: project, onEvent: { _ in })
                    ActionsProjectCard(project: waiting, onEvent: { _ in })
                }
            })
        }
    }

    private static func column<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title).arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
            content()
        }
        .foregroundStyle(ArcaTheme.ink)
        .frame(width: 380, alignment: .topLeading)
    }
}
#endif
