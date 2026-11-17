import Foundation
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// Classifies tasks (autonomy judgment) and runs the ones ARCA is allowed to
/// "toss" — research/draft via Claude anywhere; send/broad via Codex on the
/// Mac. On iPhone, send/broad tosses queue through the relay and the Mac
/// agent picks them up.
@MainActor
@Observable
final class TaskEngine {
    static let shared = TaskEngine()

    /// How many tosses are executing right now — surfaces drive the
    /// "ARCA is hard at work" states (notch eyes, row faces) off this.
    /// Chat tasks on the desk count too.
    var runningCount: Int { tossCount + deskRunning }
    private var tossCount = 0
    private var deskRunning = 0
    /// A chat task just finished — the pet celebrates once.
    private(set) var lastFinishedAt: Date?

    /// Chat-spawned tasks: each runs on its own, up to four at once, and
    /// anything external stops at 확인 필요 until the user taps 승인.
    private(set) var desk: TaskDesk?

    func configureDesk(context: ModelContext) {
        guard desk == nil else { return }
        let desk = TaskDesk(context: context, work: { [weak self] task, draftOnly, log in
            guard let self else { throw TaskError.noKey }
            #if os(iOS)
            // A task started from the shortcut runs with the app in the
            // background; ask iOS for the extra minute it allows.
            // ponytail: ~30s of background time; longer work finishes when the app is next opened.
            let bg = UIApplication.shared.beginBackgroundTask(withName: "arca-task")
            defer { UIApplication.shared.endBackgroundTask(bg) }
            #endif
            return try await self.work(task, draftOnly: draftOnly, log: log)
        }, send: { [weak self] task in
            guard let self else { throw TaskError.noKey }
            return try await self.sendApproved(task)
        })
        desk.onChange = { [weak self] task in
            guard let self else { return }
            if self.deskRunning > desk.runningCount, task.state == .done || task.state == .needsUser {
                self.lastFinishedAt = .now
                #if os(iOS)
                // A task asked for by voice: the shortcut already said "맡겼어요",
                // so the finish (or the draft waiting for 승인) is a notification.
                if task.sourceRaw == ChatSession.voiceTaskSource {
                    SummaryNotifier.taskHandled(title: task.title, needsReview: task.state == .needsUser)
                }
                #endif
            }
            self.deskRunning = desk.runningCount
            RelaySync.shared.scheduleSync()
        }
        self.desk = desk
        desk.recoverInterrupted()
    }

    /// Starts (or restarts) a chat task on the desk.
    func start(_ task: TodoTask) {
        guard !task.isMacMiniHandoff else { return }   // the Mac mini runs these
        // 맡기기 on something ARCA judged "yours" is the user's say-so — run
        // it, but as a draft that waits for them.
        if task.actionKind == .manual { task.actionKind = .broad }
        desk?.start(task)
    }

    func approve(_ task: TodoTask) {
        Task { @MainActor in await desk?.approve(task) }
    }

    func cancel(_ task: TodoTask) {
        desk?.cancel(task)
    }

    struct MeetingProposal {
        let meeting: String
        let taskIDs: [UUID]
    }
    private var meetingProposals: [MeetingProposal] = []

    /// A finished meeting's to-dos, waiting for a chat to offer them.
    func proposeFromMeeting(_ title: String, tasks: [TodoTask]) {
        meetingProposals.append(MeetingProposal(meeting: title, taskIDs: tasks.map(\.uid)))
        NotificationCenter.default.post(name: .arcaMeetingTasks, object: nil)
    }

    /// Hands the pending proposals to exactly one chat.
    func takeMeetingProposals() -> [MeetingProposal] {
        defer { meetingProposals = [] }
        return meetingProposals
    }

    private var anthropicKey: String? {
        let k = ArcaCloud.anthropicKey; return (k?.isEmpty == false) ? k : nil
    }
    private var model: String {
        UserDefaults.standard.string(forKey: "chatModel") ?? "claude-sonnet-5"
    }

    /// Runs ARCA's autonomy judgment for a task and stores the verdict.
    func classify(_ task: TodoTask) async {
        // A hand-off is already decided: the Mac mini does it. Its rationale is
        // what keeps the Mac app's agent off it, so never overwrite it.
        guard !task.isMacMiniHandoff else { return }
        guard let key = anthropicKey else {
            task.autonomyRationale = L("Anthropic 키가 없어요. 설정에서 키를 넣어 주세요",
                                       "No Anthropic key. Add one in Settings")
            return
        }
        do {
            let j = try await AutonomyClassifier(apiKey: key, model: model)
                .classify(title: task.title, detail: task.detail)
            guard !task.isMacMiniHandoff else { return }   // handed off while judging
            task.actionKind = j.actionKind
            task.urgency = j.urgency
            task.autonomyRationale = j.rationale
            if task.dueAt == nil { task.dueAt = j.dueAt }
            if task.detail.isEmpty { task.detail = j.executionPlan }
            task.touch()
            try? task.modelContext?.save()
            RelaySync.shared.scheduleSync()
        } catch {
            guard !task.isMacMiniHandoff else { return }
            task.autonomyRationale = L("분류 실패: \(Self.friendlyMessage(for: error))",
                                       "Couldn't classify: \(Self.friendlyMessage(for: error))")
        }
    }

    /// Executes a tossable task in the background, streaming progress into its result.
    /// `approved` is the user's explicit "네" to "대신 처리할까요?" — that yes is
    /// the permission, so the global autonomy level doesn't gate it.
    func toss(_ task: TodoTask, approved: Bool = false) {
        guard !task.isMacMiniHandoff else { return }   // the Mac mini runs these
        guard approved ? !task.actionKind.isManual : task.isTossable() else { return }
        task.state = .running
        task.resultMarkdown = L("▸ 시작했어요", "▸ Started")
        task.touch()
        try? task.modelContext?.save()
        // Push the running state now, not just the outcome — the other
        // device gets to watch ARCA actually working.
        RelaySync.shared.scheduleSync()

        Task { @MainActor in
            tossCount += 1
            defer { tossCount -= 1 }
            do {
                switch task.actionKind {
                case .research, .draft:
                    let result = try await runWithClaude(task)
                    // iOS only. The Mac keeps its behaviour; the same guard would be valid there.
                    #if os(iOS)
                    guard task.state != .done && task.state != .trashed else { return }
                    #endif
                    task.resultMarkdown = result
                    task.state = .done
                    BrainClient.track("task_tossed")
                    BrainClient.track("loop_closed")
                    CompanionProgress.shared.award(.todoDone)
                case .send, .broad:
                    #if os(macOS)
                    var log = ""
                    for await line in CodexBridge.run(task: task.detail.isEmpty ? task.title : task.detail) {
                        log += (log.isEmpty ? "" : "\n") + line
                        task.resultMarkdown = String(log.suffix(1500))
                    }
                    task.state = .done
                    BrainClient.track("task_tossed")
                    BrainClient.track("loop_closed")
                    #else
                    if GitHubRelay() != nil {
                        // The phone can't drive Codex — relay it to the Mac agent.
                        task.state = .tossed
                        task.resultMarkdown = L("맥으로 보냈어요. 맥의 Arca가 처리해요.",
                                                "Sent to your Mac. Arca will run it there.")
                    } else {
                        // No Mac to hand it to: do the part ARCA can do here —
                        // the ready-to-send draft — and leave the send to the user.
                        let draft = try await runWithClaude(task, asDraft: true)
                        guard task.state != .done && task.state != .trashed else { return }
                        task.resultMarkdown = L("초안을 준비했어요. 확인하고 보내 주세요.\n\n",
                                                "Draft's ready. Check it and send it.\n\n") + draft
                        task.state = .needsUser
                        BrainClient.track("task_tossed")
                    }
                    #endif
                case .manual:
                    task.state = .needsUser
                }
            } catch {
                // iOS only. The Mac keeps its behaviour; the same guard would be valid there.
                #if os(iOS)
                guard task.state != .done && task.state != .trashed else { return }
                #endif
                task.resultMarkdown = L("처리하지 못했어요. \(Self.friendlyMessage(for: error))",
                                        "Couldn't finish this. \(Self.friendlyMessage(for: error))")
                task.state = .failed
                BrainClient.track("execution_failed")
            }
            task.touch()
            try? task.modelContext?.save()
            RelaySync.shared.scheduleSync()
            #if os(macOS)
            if task.state == .done {
                AppServices.shared.notch.celebrate(task.title)
            }
            #else
            if task.state == .done || task.state == .needsUser {
                SummaryNotifier.taskHandled(title: task.title, needsReview: task.state == .needsUser)
            }
            #endif
        }
    }

    /// One chat task's work: a plan line, then the deliverable, each step
    /// logged as it happens. External actions come back as a ready draft.
    private func work(_ task: TodoTask, draftOnly: Bool,
                      log: @escaping @MainActor (String) -> Void) async throws -> TaskDesk.Outcome {
        log(L("요청 읽기: ", "Reading the ask: ") + String((task.detail.isEmpty ? task.title : task.detail).prefix(140)))
        log(draftOnly ? L("초안 쓰는 중", "Writing the draft")
                      : task.actionKind == .research ? L("찾아보는 중", "Looking it up")
                                                     : L("작성하는 중", "Writing"))
        let result = try await runWithClaude(task, asDraft: draftOnly)
        log(L("결과 확인", "Checking the result"))
        return draftOnly ? .needsApproval(result) : .done(result)
    }

    /// Performs an approved external action. Mail goes out through the
    /// user's connected Gmail; anything else is handed back as a ready draft
    /// for the user to send — ARCA never claims a send it didn't make.
    private func sendApproved(_ task: TodoTask) async throws -> String {
        let draft = task.resultMarkdown ?? ""
        if let to = Self.firstEmail(in: task.title + "\n" + task.detail + "\n" + draft),
           let sender = ComposioEmailSender.fromArcaConfig() {
            let email = EmailActionDraft(to: to, subject: task.title, body: draft)
            try await sender.send(to: to, subject: email.subject, htmlBody: email.htmlBody)
            BrainClient.track("task_tossed")
            return L("보냈어요 — \(to)", "Sent — \(to)")
        }
        #if os(macOS)
        var log = ""
        for await line in CodexBridge.run(task: task.title + "\n\n" + draft) {
            log += (log.isEmpty ? "" : "\n") + line
        }
        return String(log.suffix(400))
        #else
        if GitHubRelay() != nil {
            return L("Mac으로 보냈어요. Arca가 거기서 보낼 거예요.", "Sent to your Mac — Arca will send it there.")
        }
        throw SendError.noChannel
        #endif
    }

    static func firstEmail(in text: String) -> String? {
        guard let range = text.range(of: #"[A-Z0-9a-z._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}"#,
                                     options: .regularExpression) else { return nil }
        return String(text[range])
    }

    enum SendError: LocalizedError {
        case noChannel
        var errorDescription: String? {
            L("보낼 연결이 없어요 — 초안을 복사해서 직접 보내 주세요.",
              "No way to send from here — copy the draft and send it yourself.")
        }
    }

    private func runWithClaude(_ task: TodoTask, asDraft: Bool = false) async throws -> String {
        guard let key = anthropicKey else { throw TaskError.noKey }
        let language = ArcaLanguageResolver.isKorean ? "In Korean." : "In English."
        let prompt = task.actionKind == .draft || asDraft
            ? "Write the deliverable for the following task (email/message/document draft) so it's ready to use as-is. First line: one plain sentence saying what this draft is and who it's for. Then a blank line, then the draft itself. \(language) Title: \(task.title). Description: \(task.detail)"
            : "Research the following task. First line: the answer in one sentence (under 60 characters). Then at most three short bullets with the key facts. Then a 'Details' section and the sources. People read the first line, some read the bullets, few read on — write for that. \(language) Title: \(task.title). Description: \(task.detail)"
        let messages = [ChatMessage(role: .user, parts: [.text(prompt)])]
        guard task.actionKind == .research, !asDraft else {
            return try await ClaudeChat(apiKey: key, model: model).reply(to: messages, maxTokens: 1200)
        }
        // Research means looking things up, not restating the task: the same
        // server-side web search the chat uses, sources linked in the answer.
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "yyyy-MM-dd"
        let system = ClaudeChat.systemPrompt
            + "\nToday is \(formatter.string(from: .now)). Search the web for current facts before answering, "
            + "and link each source you used. Be concise: key findings first, then sources."
        return try await ClaudeAgent(apiKey: key, model: model).turn(
            system: system, history: messages, tools: [], webSearch: true,
            execute: { _, _ in (summary: "", result: "", ok: false) },
            onEvent: { _ in })
    }

    /// Re-runs autonomy judgment for tasks whose last classification failed
    /// (e.g. the API was down or out of credits) so stale error text heals
    /// itself on launch once the underlying problem is fixed.
    func retryFailedClassifications(context: ModelContext) {
        let open = TaskState.open.rawValue
        let descriptor = FetchDescriptor<TodoTask>(
            predicate: #Predicate { $0.stateRaw == open })
        guard let tasks = try? context.fetch(descriptor) else { return }
        let failed = tasks.filter {
            $0.autonomyRationale.hasPrefix("Couldn't classify")
                || $0.autonomyRationale.hasPrefix("분류 실패")
                || $0.autonomyRationale.hasPrefix("No Anthropic key")
                || $0.autonomyRationale.hasPrefix("Anthropic 키가 없어요")
        }
        guard !failed.isEmpty else { return }
        Task { @MainActor in
            for task in failed { await classify(task) }
        }
    }

    /// Turns a raw error into a short, user-friendly message.
    private static func friendlyMessage(for error: Error) -> String {
        let description = error.localizedDescription
        if description.lowercased().contains("credit balance") {
            return L("Anthropic 크레딧이 떨어졌어요. 크레딧을 채우면 다시 쓸 수 있어요.",
                     "Your Anthropic credits ran out. Add credits to keep going.")
        }
        return String(description.prefix(140))
    }

    enum TaskError: Error { case noKey }
}

extension Notification.Name {
    static let arcaMeetingTasks = Notification.Name("arca.meetingTasks")
}
