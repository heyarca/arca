import Foundation
import SwiftData
import Testing
@testable import ArcaVoiceKit
@testable import Intelligence

/// The Nonblocking chat contract: a message never waits on a running task,
/// tasks run side by side, and nothing external leaves without 승인.
@Suite @MainActor struct TaskDeskTests {
    private func makeContext() throws -> ModelContext {
        let schema = Schema([TodoTask.self, TaskStep.self])
        let container = try ModelContainer(
            for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        return ModelContext(container)
    }

    /// Holds each task's work open until the test releases it.
    @MainActor final class Gate {
        var waiters: [String: CheckedContinuation<Void, Never>] = [:]
        var started: [String] = []
        func wait(_ title: String) async {
            started.append(title)
            await withCheckedContinuation { waiters[title] = $0 }
        }
        func open(_ title: String) { waiters.removeValue(forKey: title)?.resume() }
    }

    private func task(_ context: ModelContext, _ title: String, _ kind: TaskActionKind = .research) -> TodoTask {
        let task = TodoTask(title: title, actionKind: kind, source: "chat")
        context.insert(task)
        return task
    }

    private func settle() async {
        for _ in 0..<20 { await Task.yield() }
    }

    private func until(_ condition: () -> Bool) async {
        for _ in 0..<200 where !condition() { try? await Task.sleep(for: .milliseconds(5)) }
    }

    @Test func messageWhileTaskRunsIsRoutedAndSpawnsASecondTask() async throws {
        let context = try makeContext()
        let gate = Gate()
        let desk = TaskDesk(context: context, work: { task, _, log in
            log("읽는 중: \(task.title)")
            await gate.wait(task.title)
            return .done("ok")
        }, send: { _ in "" })

        let first = task(context, "PRAX 회신")
        desk.start(first)
        await settle()
        #expect(first.state == .running)

        // Second message arrives while the first is still running: the router
        // is asked (with the running task listed) and a new task starts.
        let routed = RouterProbe()
        let router = ChatRouter(transport: { body in
            let text = (body["messages"] as? [[String: Any]])?.first?["content"] as? String ?? ""
            await routed.record(text)
            return Data(#"{"content":[{"type":"tool_use","input":{"mode":"task","title":"메타아이앤씨 회신","actionKind":"draft","ack":"이것도 할게요!"}}]}"#.utf8)
        })
        let decision = try await router.route("메타아이앤씨도 회신해", running: [first.title])
        #expect(await routed.count == 1)
        #expect(await routed.lastText.contains("0: PRAX 회신"))
        guard case .task(let title, let kind, _, _) = decision else {
            Issue.record("expected a task"); return
        }
        let second = task(context, title, kind)
        desk.start(second)
        await settle()
        #expect(desk.runningCount == 2)
        #expect(gate.started == ["PRAX 회신", "메타아이앤씨 회신"])

        gate.open("메타아이앤씨 회신")
        gate.open("PRAX 회신")
        await until { desk.runningCount == 0 }
        #expect(first.state == .done)
        #expect(second.state == .done)
    }

    @Test func threeTasksProgressIndependently() async throws {
        let context = try makeContext()
        let gate = Gate()
        let desk = TaskDesk(context: context, work: { task, _, log in
            log("1단계")
            await gate.wait(task.title)
            log("2단계")
            return .done(task.title + " 끝")
        }, send: { _ in "" })
        let tasks = ["A", "B", "C"].map { task(context, $0) }
        tasks.forEach(desk.start)
        await settle()
        #expect(desk.runningCount == 3)

        gate.open("B")
        await until { tasks[1].state == .done }
        #expect(tasks[0].state == .running)
        #expect(tasks[2].state == .running)
        #expect(tasks[1].resultMarkdown == "B 끝")
        #expect(desk.steps(for: tasks[1].uid).map(\.text).contains("2단계"))
        #expect(!desk.steps(for: tasks[0].uid).map(\.text).contains("2단계"))

        gate.open("A"); gate.open("C")
        await until { desk.runningCount == 0 }
        #expect(tasks.allSatisfy { $0.state == .done })
    }

    @Test func fifthTaskWaitsForASlot() async throws {
        let context = try makeContext()
        let gate = Gate()
        let desk = TaskDesk(context: context, work: { task, _, _ in
            await gate.wait(task.title)
            return .done("")
        }, send: { _ in "" })
        let tasks = (1...5).map { task(context, "T\($0)") }
        tasks.forEach(desk.start)
        await settle()
        #expect(desk.runningCount == 4)
        #expect(desk.waiting == [tasks[4].uid])
        gate.open("T1")
        await until { gate.started.contains("T5") }
        #expect(tasks[4].state == .running)
        for name in ["T2", "T3", "T4", "T5"] { gate.open(name) }
        await until { desk.runningCount == 0 }
    }

    @Test func externalSendStopsForApprovalEvenIfWorkClaimsDone() async throws {
        let context = try makeContext()
        var sent: [String] = []
        var sawDraftOnly = false
        let desk = TaskDesk(context: context, work: { _, draftOnly, _ in
            sawDraftOnly = draftOnly
            return .done("안녕하세요, 합격을 축하드립니다…")
        }, send: { task in
            sent.append(task.title)
            return "Gmail 보낸편지함 확인 · id 18c2"
        })
        let mail = task(context, "PRAX 합격 회신", .send)
        desk.start(mail)
        await until { mail.state != .running }

        #expect(sawDraftOnly)
        #expect(mail.state == .needsUser)
        #expect(sent.isEmpty)
        #expect(mail.resultMarkdown?.contains("합격을 축하") == true)

        await desk.approve(mail)
        #expect(sent == ["PRAX 합격 회신"])
        #expect(mail.state == .done)
        #expect(desk.steps(for: mail.uid).last?.text.contains("id 18c2") == true)

        // A second tap can't send twice.
        await desk.approve(mail)
        #expect(sent.count == 1)
    }

    @Test func relaunchMarksInterruptedTasks() async throws {
        let context = try makeContext()
        let gate = Gate()
        let before = TaskDesk(context: context, work: { task, _, log in
            log("초안 확인")
            await gate.wait(task.title)
            return .done("")
        }, send: { _ in "" })
        let inFlight = task(context, "견적서 정리")
        let relayed = task(context, "Mac에서 도는 일")
        relayed.state = .running   // came over the relay; never logged here
        before.start(inFlight)
        await settle()

        // The process dies; a fresh desk on the same store looks around.
        let after = TaskDesk(context: context, work: { _, _, _ in .done("") }, send: { _ in "" })
        after.recoverInterrupted()
        #expect(inFlight.state == .failed)
        #expect(after.steps(for: inFlight.uid).last?.kind == .interrupted)
        #expect(relayed.state == .running)

        // 다시 실행 works off the same record.
        after.start(inFlight)
        await until { inFlight.state == .done }
        #expect(inFlight.state == .done)
        gate.open("견적서 정리")
    }

    @Test(arguments: [TaskState.done, .trashed], [false, true])
    func cancelledWorkerPreservesTerminalState(terminal: TaskState, fails: Bool) async throws {
        let context = try makeContext()
        let gate = Gate()
        var finished = false
        let desk = TaskDesk(context: context, work: { task, _, _ in
            await gate.wait(task.title)
            defer { finished = true }
            if fails { throw NSError(domain: "FictionalWorker", code: 1) }
            return .done("Late result")
        }, send: { _ in "" })
        let item = task(context, "Fictional Juniper task")
        desk.start(item)
        await until { gate.waiters[item.title] != nil }
        desk.cancel(item)
        item.state = terminal
        gate.open(item.title)
        await until { finished }
        await settle()
        #expect(item.state == terminal)
        #expect(item.resultMarkdown == nil)
        #expect(desk.runningCount == 0)
    }

    @Test(arguments: [TaskState.done, .trashed])
    func cancelledQueuedTaskNeverStarts(terminal: TaskState) async throws {
        let context = try makeContext()
        let gate = Gate()
        let desk = TaskDesk(context: context, maxConcurrent: 1, work: { task, _, _ in
            await gate.wait(task.title)
            return .done("Finished")
        }, send: { _ in "" })
        let running = task(context, "Fictional current task")
        let queued = task(context, "Fictional queued task")
        desk.start(running)
        desk.start(queued)
        await until { gate.waiters[running.title] != nil }
        desk.cancel(queued)
        queued.state = terminal
        gate.open(running.title)
        await until { desk.runningCount == 0 }
        #expect(queued.state == terminal)
        #expect(!gate.started.contains(queued.title))
        #expect(desk.waiting.isEmpty)
    }

    @Test func successfulSendKeepsEvidenceAfterManualCompletion() async throws {
        let context = try makeContext()
        let gate = Gate()
        let desk = TaskDesk(context: context, work: { _, _, _ in .needsApproval("Fictional draft") }, send: { task in
            await gate.wait(task.title)
            return "Fictional delivery accepted"
        })
        let item = task(context, "Fictional Juniper message", .send)
        item.state = .needsUser
        item.resultMarkdown = "Reviewed fictional draft"
        let sending = Task { await desk.approve(item) }
        await until { gate.waiters[item.title] != nil }
        item.state = .done
        gate.open(item.title)
        await sending.value
        #expect(item.state == .done)
        #expect(item.resultMarkdown?.contains("Fictional delivery accepted") == true)
        #expect(desk.steps(for: item.uid).last?.kind == .done)
    }

    @Test func remoteTaskNeverRunsOrSendsLocally() async throws {
        let context = try makeContext()
        let desk = TaskDesk(context: context, work: { _, _, _ in
            Issue.record("A remote task ran on the local desk"); return .done("")
        }, send: { _ in
            Issue.record("A remote approval dispatched a local send"); return ""
        })
        let item = task(context, "Remote fixture", .broad)
        item.handToMacMini()
        item.state = .needsUser
        await desk.approve(item)
        desk.cancel(item)
        #expect(item.state == .needsUser)
        item.state = .failed
        desk.start(item)
        #expect(desk.runningCount == 0)
        #expect(desk.steps(for: item.uid).isEmpty)
    }

    @Test func expirationOfPreparationLeavesAManualRetry() async throws {
        let context = try makeContext()
        let gate = Gate()
        let desk = TaskDesk(context: context, work: { item, _, log in
            await gate.wait(item.title)
            log("Late step")
            return .needsApproval("Late draft")
        }, send: { _ in
            Issue.record("Interrupted preparation dispatched a send"); return ""
        })
        let item = task(context, "Prepare fixture", .send)
        desk.start(item)
        await until { gate.waiters[item.title] != nil }
        desk.interruptWork(item)
        desk.interruptWork(item)
        gate.open(item.title)
        await settle()
        #expect(desk.runningCount == 0)
        #expect(item.state == .failed)
        #expect(item.resultMarkdown == nil)
        #expect(desk.steps(for: item.uid).map(\.kind) == [.plan, .interrupted])
    }

    @Test func ambiguousApprovedSendCannotBeRetriedByTheDesk() async throws {
        let context = try makeContext()
        var calls = 0
        let desk = TaskDesk(context: context, work: { _, _, _ in .needsApproval("Synthetic draft") }, send: { _ in
            calls += 1
            throw URLError(.timedOut)
        })
        let item = task(context, "Approved fixture", .send)
        desk.start(item)
        await until { item.state == .needsUser }
        await desk.approve(item)
        #expect(item.state == .failed)
        #expect(item.resultMarkdown == "Synthetic draft")
        #expect(desk.steps(for: item.uid).last?.kind == .sendUnconfirmed)
        desk.start(item)
        #expect(desk.runningCount == 0)
        item.state = .needsUser // A legacy caller can restore review after failure.
        await desk.approve(item)
        #expect(desk.steps(for: item.uid).last?.kind == .sendUnconfirmed)
        #expect(calls == 1)
    }

    @Test func recoveryOfPendingSendDoesNotReplay() async throws {
        let context = try makeContext()
        let desk = TaskDesk(context: context, work: { _, _, _ in
            Issue.record("Ambiguous send was offered a work retry"); return .done("")
        }, send: { _ in
            Issue.record("Ambiguous send was replayed"); return ""
        })
        let item = task(context, "Pending send fixture", .send)
        item.state = .running
        context.insert(TaskStep(taskUID: item.uid, text: "Synthetic approval", kind: .sending))
        try context.save()
        desk.recoverInterrupted()
        desk.start(item)
        await desk.approve(item)
        #expect(item.state == .failed)
        #expect(desk.steps(for: item.uid).last?.kind == .sendUnconfirmed)
        #expect(desk.runningCount == 0)
    }

    @Test func routerFallsBackToAnswerAndClampsAttach() {
        let bad = Data("{}".utf8)
        #expect(ChatRouter.parse(bad, runningCount: 0) == .answer)
        let attach = Data(#"{"content":[{"type":"tool_use","input":{"mode":"task","title":"x","actionKind":"send","attachTo":3}}]}"#.utf8)
        #expect(ChatRouter.parse(attach, runningCount: 1)
                == .task(title: "x", kind: .send, ack: L("바로 할게요!", "On it!"), attachTo: nil))
    }
}

private actor RouterProbe {
    var count = 0
    var lastText = ""
    func record(_ text: String) {
        count += 1
        lastText = text
    }
}
