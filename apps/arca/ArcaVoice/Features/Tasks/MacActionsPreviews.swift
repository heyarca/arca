#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacActionsPreviews {
    private static var containers: [ModelContainer] = []

    static func render(to dir: URL) {
        let (container, seeds) = ActionsCraftPreviews.seeded(sent: false)
        containers.append(container)
        container.mainContext.delete(seeds.kimProposal)
        container.mainContext.delete(seeds.betaTask)
        let suite = "arca.preview.actions.\(UUID().uuidString)"
        guard let defaults = UserDefaults(suiteName: suite) else { return }
        defaults.set(AutonomyLevel.fullDelegate.rawValue, forKey: "autonomyLevel")
        defer { defaults.removePersistentDomain(forName: suite) }
        let reply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid", threadTs: "fixture-only",
                                  author: "Rowan", original: "Please share the notes from our fictional planning call.",
                                  draft: "Hi Rowan,\nThanks for the planning call.\nThe revised outline is attached.\nPlease share your feedback by Friday.\n\nBest,\nAvery")
        reply.subject = "Planning call: recap and next steps"
        reply.question = "Email to Rowan"
        let attachment = dir.appendingPathComponent("fictional-planning-outline.pdf")
        let page = NSTextView(frame: NSRect(x: 0, y: 0, width: 360, height: 480))
        page.string = "Fictional planning outline. Render fixture only."
        try? page.dataWithPDF(inside: page.bounds).write(to: attachment)
        reply.attachmentName = attachment.lastPathComponent
        reply.attachmentPath = attachment.path
        container.mainContext.insert(reply)
        let task = seeds.followUp
        task.title = "Planning call follow-up"
        task.resultMarkdown = reply.draft + "\nrowan@example.invalid"
        seeds.seedMeeting.title = "Planning call"
        let suggestion = TodoTask(title: "Book a room for Friday", actionKind: .broad,
                                  autonomyRationale: "I can look for a room, then ask before booking.", source: "preview")
        let running = TodoTask(title: "Prepare the planning recap", actionKind: .draft, source: "preview")
        running.state = .running
        running.urgency = .now
        running.dueAt = Calendar.current.startOfDay(for: .now)
        var step = PlanStep(kind: .todo, title: "Read the planning notes")
        step.begin()
        running.planJSON = ActionPlan.encode([step])
        let done = TodoTask(title: "Summarized the planning notes", actionKind: .draft, source: "preview")
        done.state = .done
        done.resultMarkdown = "Fictional recap. No recording, sending, or real task execution occurred."
        let proposal = ActionProposal(kind: "task", source: "paste", sender: "Rowan", subject: "Review the planning outline",
                                      summary: "A fictional outline is ready to review.", question: "Add a review task?", payloadJSON: "{}")
        [suggestion, running, done].forEach { container.mainContext.insert($0) }
        proposal.createdAt = .now.addingTimeInterval(-120)
        container.mainContext.processPendingChanges()
        let tasks = [task, suggestion, running, done]
        let sessions = [seeds.seedMeeting]
        let sentReply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid", threadTs: "fixture-sent",
                                      author: "Rowan", original: "Fictional received message", draft: "Fictional sent reply")
        sentReply.stateRaw = "sent"
        sentReply.sentAt = .now.addingTimeInterval(-2700)
        let missingReply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid", author: "Rowan",
                                         original: reply.original, draft: reply.draft)
        missingReply.attachmentName = "missing-fixture.pdf"
        missingReply.attachmentPath = dir.appendingPathComponent("missing-fixture.pdf").path
        let failedTask = TodoTask(title: "Prepare a fictional outline", actionKind: .draft, source: "preview")
        failedTask.state = .failed
        failedTask.resultMarkdown = "The fictional preparation could not finish. No draft was created."
        let noSource = TodoTask(title: "Draft without a linked source", actionKind: .draft, source: "user")
        noSource.state = .needsUser
        noSource.resultMarkdown = "Fictional draft for rowan@example.invalid. No source note is linked."
        let sourceWithoutProject = RecordingSession(title: "Planning source without notes", source: .macMeeting,
                                                    directoryName: "fixture-source-without-project")
        let taskWithoutProject = TodoTask(title: "Follow-up without a project", actionKind: .draft,
                                          source: "meeting:fixture-source-without-project")
        taskWithoutProject.state = .needsUser
        taskWithoutProject.resultMarkdown = "Fictional follow-up for rowan@example.invalid."
        let started = TodoTask(title: "Research fictional planning rooms", actionKind: .research, source: "user")
        started.state = .running
        started.resultMarkdown = "▸ Started"
        let planReply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid", threadTs: "fixture-plan",
                                      author: "Rowan", original: reply.original, draft: reply.draft)
        var finishedStep = PlanStep(kind: .todo, title: "Saved fictional planning notes")
        finishedStep.status = .done
        var failedStep = PlanStep(kind: .calendar, title: "Check a fictional planning time")
        failedStep.status = .failed
        failedStep.error = "Fictional calendar failure"
        planReply.planJSON = ActionPlan.encode([finishedStep, failedStep])
        let sendingReply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid", author: "Rowan",
                                         original: reply.original, draft: reply.draft)
        sendingReply.stateRaw = "sending"
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            func capture(_ name: String, _ view: some View, size: NSSize = NSSize(width: 1208, height: 900),
                         settleNativeLayout: Bool = false) {
                MacWindowPreviews.capture(view.modelContainer(container).defaultAppStorage(defaults), size: size, scheme: scheme,
                                          settleNativeLayout: settleNativeLayout,
                                          to: dir.appendingPathComponent("mac-actions-\(name)-\(suffix).png"))
            }
            MacWindowPreviews.capture(CompanionHomeView.preview(initialSection: .tasks, showingRightRail: true)
                .modelContainer(container).defaultAppStorage(defaults), size: NSSize(width: 1440, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-actions-\(suffix).png"))
            MacWindowPreviews.capture(CompanionHomeView.preview(initialSection: .tasks, showingRightRail: true)
                .modelContainer(container).defaultAppStorage(defaults), size: NSSize(width: 900, height: 700), scheme: scheme,
                to: dir.appendingPathComponent("mac-actions-narrow-window-\(suffix).png"))
            capture("review", MacActionsContent.preview(tasks: tasks, replies: [reply], proposals: [], sessions: sessions))
            capture("project", MacActionsContent.preview(tasks: tasks, replies: [], proposals: [], sessions: sessions))
            capture("running", MacActionsContent.preview(tasks: tasks, replies: [], proposals: [], sessions: sessions, segment: .running))
            capture("done", MacActionsContent.preview(tasks: tasks, replies: [], proposals: [], sessions: sessions, segment: .done))
            capture("empty", MacActionsContent.preview(tasks: [], replies: [], proposals: [], sessions: []))
            capture("quick-add", ActionsQuickAddSheet(), size: NSSize(width: 460, height: 300))
            capture("proposal", MacActionsContent.preview(tasks: [], replies: [], proposals: [proposal], sessions: []))
            capture("narrow", MacActionsContent.preview(tasks: tasks, replies: [reply], proposals: [], sessions: sessions),
                    size: NSSize(width: 822, height: 700))
            // The native multiline draft field clamps its height in a deferred layout.
            capture("reply-edit", ReplyApprovalRow(proposal: reply, adaptiveStyle: true).padding(20)
                .frame(maxWidth: .infinity, maxHeight: .infinity).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg),
                    size: NSSize(width: 460, height: 700), settleNativeLayout: true)
            capture("sent-reply", MacActionsContent.preview(tasks: [], replies: [sentReply], proposals: [], sessions: [], segment: .done))
            capture("missing-attachment", MacActionsContent.preview(tasks: [], replies: [missingReply], proposals: [], sessions: []))
            capture("failed-task", MacActionsContent.preview(tasks: [failedTask], replies: [], proposals: [], sessions: []))
            capture("source-none", MacActionsContent.preview(tasks: [noSource], replies: [], proposals: [], sessions: []))
            capture("meeting-no-project", MacActionsContent.preview(tasks: [taskWithoutProject], replies: [], proposals: [], sessions: [sourceWithoutProject]))
            capture("toss-running", MacActionsContent.preview(tasks: [started], replies: [], proposals: [], sessions: [], selection: .task(started)))
            capture("reply-plan", MacActionsContent.preview(tasks: [], replies: [planReply], proposals: [], sessions: []))
            capture("change", ActionsReviewBody.preview(subject: .proposal(reply), direction: "Use a shorter opening."),
                    size: NSSize(width: 833, height: 900))
            capture("review-edit", ActionsReviewBody.preview(subject: .proposal(reply), editing: true),
                    size: NSSize(width: 833, height: 900))
            capture("sending", ActionsReviewBody.preview(subject: .proposal(sendingReply), sending: true),
                    size: NSSize(width: 833, height: 900))
            capture("details", ActionsTaskSheet(task: task, onReview: { _ in }), size: NSSize(width: 460, height: 640))
            capture("result", TaskResultSheet(task: done), size: NSSize(width: 540, height: 640))
        }
        reply.stateRaw = "failed"
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(MacActionsContent.preview(tasks: tasks, replies: [reply], proposals: [], sessions: sessions)
                .modelContainer(container).defaultAppStorage(defaults), size: NSSize(width: 1208, height: 900), scheme: scheme,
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
            MacWindowPreviews.capture(MacActionsContent.preview(tasks: many, replies: [reply], proposals: [], sessions: [])
                .modelContainer(container).defaultAppStorage(defaults), size: NSSize(width: 1208, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-actions-long-korean-many-\(scheme == .light ? "light" : "dark").png"))
        }
        renderAttentionCoverage(to: dir)
        MacActionDialogPreviews.render(to: dir)
        MacMarkdownTaskReaderPreviews.render(to: dir)
        MacTabHitAreaPreviews.render(to: dir)
    }

    private static func renderAttentionCoverage(to dir: URL) {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self,
                             SessionNote.self, TodoTask.self, TaskStep.self, ChatLogEntry.self, MemoryFact.self,
                             ReplyProposal.self, ActionProposal.self])
        guard let container = try? ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true)) else { return }
        containers.append(container)
        let context = container.mainContext
        context.autosaveEnabled = false
        let now = Date.now
        let failedReply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid", author: "Rowan",
                                        original: "Please share the fictional recap.", draft: "Fictional recap draft.")
        failedReply.stateRaw = "failed"
        failedReply.createdAt = now.addingTimeInterval(-900)
        let proposedReply = ReplyProposal(source: "gmail", channel: "casey@example.invalid", author: "Casey",
                                          original: "Please confirm the fictional agenda.", draft: "Fictional agenda draft.")
        proposedReply.createdAt = now.addingTimeInterval(-1800)
        let failedTask = TodoTask(title: "Prepare the fictional outline", actionKind: .draft, source: "preview")
        failedTask.state = .failed
        failedTask.resultMarkdown = "Fictional failure. No outline was created."
        let doneTask = TodoTask(title: "Saved the fictional recap", actionKind: .draft, source: "preview")
        doneTask.state = .done
        doneTask.updatedAt = now.addingTimeInterval(-3600)
        doneTask.resultMarkdown = "Fictional completed recap."
        context.insert(failedReply)
        context.insert(proposedReply)
        context.insert(failedTask)
        context.insert(doneTask)
        context.processPendingChanges()

        let proposal = ActionProposal(kind: "calendar", source: "paste", sender: "Rowan",
                                      subject: "Fictional planning reminder", summary: "Add a reminder for the planning call.",
                                      question: "Add a fictional calendar reminder?", payloadJSON: "{}")
        var calendar = PlanStep(kind: .calendar, title: "Fictional planning call")
        calendar.status = .needsConnection
        var todo = PlanStep(kind: .todo, title: "Saved the fictional agenda")
        todo.status = .done
        var reply = PlanStep(kind: .reply, title: "Confirm the fictional time")
        reply.status = .planned
        proposal.planJSON = ActionPlan.encode([calendar, todo, reply])
        proposal.createdAt = now.addingTimeInterval(-7200)

        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            MacWindowPreviews.capture(CompanionTodoRail(onHide: {}).modelContainer(container),
                                     size: NSSize(width: 374, height: 900), scheme: scheme,
                                     to: dir.appendingPathComponent("mac-inspector-failures-\(suffix).png"))
            MacWindowPreviews.capture(ProposalCard(proposal: proposal).padding(16)
                .frame(width: 420, height: 400, alignment: .topLeading)
                .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg).modelContainer(container),
                                     size: NSSize(width: 420, height: 400), scheme: scheme,
                                     to: dir.appendingPathComponent("mac-proposal-plan-\(suffix).png"))
        }
    }

}
#endif
