import Foundation
import SwiftData
import ArcaVoiceCore
import Store

/// Runs chat-spawned tasks side by side, each in its own Swift Task, so the
/// conversation never waits on one. Every step lands in the task's log
/// (`TaskStep`) as it happens; the inline card and the detail screen read it
/// live.
///
/// The one rule the desk owns: anything that leaves the device (mail,
/// message, payment, form) stops at `needsUser` with the full draft. Only
/// `approve` — the user's tap — hands it to `send`.
@MainActor
public final class TaskDesk {
    /// What a run produced: a finished report, or a draft waiting for 승인.
    public enum Outcome: Sendable {
        case done(String)
        case needsApproval(String)
    }

    /// Does the work. `draftOnly` is true for external actions — the work
    /// must prepare, never send. `log` appends a step to the task's log.
    public typealias Work = @MainActor (_ task: TodoTask, _ draftOnly: Bool,
                                        _ log: @escaping @MainActor (String) -> Void) async throws -> Outcome
    /// Performs the approved external action; returns evidence (message id…).
    public typealias Send = @MainActor (_ task: TodoTask) async throws -> String

    public let maxConcurrent: Int
    public private(set) var runningIDs: Set<UUID> = []
    public private(set) var waiting: [UUID] = []
    public var runningCount: Int { runningIDs.count }
    /// Called after every state change (relay sync, UI pokes).
    public var onChange: (@MainActor (TodoTask) -> Void)?

    private let context: ModelContext
    private let work: Work
    private let send: Send
    private var handles: [UUID: Task<Void, Never>] = [:]
    private var sending: Set<UUID> = []

    public init(context: ModelContext, maxConcurrent: Int = 4, work: @escaping Work, send: @escaping Send) {
        self.context = context
        self.maxConcurrent = maxConcurrent
        self.work = work
        self.send = send
    }

    /// Mail, messages, payments, forms — anything someone else will see.
    public static func isExternal(_ kind: TaskActionKind) -> Bool {
        kind == .send || kind == .broad
    }

    /// Starts the task now, or lines it up behind the running ones.
    public func start(_ task: TodoTask) {
        guard !task.isMacMiniHandoff, task.state == .open || task.state == .failed,
              !runningIDs.contains(task.uid), !waiting.contains(task.uid),
              !hasPendingOrUnconfirmedSend(task.uid) else { return }
        guard runningIDs.count < maxConcurrent else {
            waiting.append(task.uid)
            log(task.uid, L("앞의 일이 끝나면 바로 시작해요", "Starts as soon as a slot frees up"), .step)
            return
        }
        run(task)
    }

    /// Only a local, explicit approval can dispatch. Persist the attempt first:
    /// after a crash the provider may already have performed the action.
    public func approve(_ task: TodoTask) async {
        let uid = task.uid
        guard !task.isMacMiniHandoff, task.state == .needsUser, Self.isExternal(task.actionKind),
              !sending.contains(uid), !hasPendingOrUnconfirmedSend(uid) else { return }
        sending.insert(uid)
        defer { sending.remove(uid) }
        task.state = .running
        task.touch()
        let step = TaskStep(taskUID: uid, text: L("승인 받음 — 보내는 중", "Approved — sending"), kind: .sending)
        context.insert(step)
        do {
            try context.save()
        } catch {
            context.delete(step)
            task.state = .needsUser
            return
        }
        onChange?(task)
        do {
            let evidence = try await send(task)
            // iOS only. The Mac keeps its behaviour; the same guard would be valid there.
            #if os(iOS)
            guard task.state != .trashed else { return }
            #endif
            task.resultMarkdown = (task.resultMarkdown ?? "") + "\n\n✓ " + evidence
            task.state = .done
            log(task.uid, evidence, .done)
        } catch {
            // iOS only. The Mac keeps its behaviour; the same guard would be valid there.
            #if os(iOS)
            guard task.state != .done && task.state != .trashed else { return }
            #endif
            task.state = .failed
            log(uid, L("전송을 확인하지 못했어요. 같은 내용을 다시 보내기 전에 보낸 내역을 확인해 주세요.",
                       "Delivery couldn't be confirmed. Check your sent history before sending again."), .sendUnconfirmed)
        }
        commit(task)
    }

    public func cancel(_ task: TodoTask) {
        guard !task.isMacMiniHandoff, !sending.contains(task.uid),
              !hasPendingOrUnconfirmedSend(task.uid) else { return }
        stopWork(task, kind: .cancelled, message: L("취소했어요", "Cancelled"))
    }

    /// iOS expired the background allowance. Only preparation is stopped;
    /// an approved send is never restarted or marked as safely cancelled.
    public func interruptWork(_ task: TodoTask) {
        guard handles[task.uid] != nil else { return }
        stopWork(task, kind: .interrupted, message: L("중단됨 · 다시 실행", "Interrupted · run again"))
    }

    private func stopWork(_ task: TodoTask, kind: TaskStepKind, message: String) {
        handles[task.uid]?.cancel()
        handles[task.uid] = nil
        runningIDs.remove(task.uid)
        waiting.removeAll { $0 == task.uid }
        task.state = .failed
        log(task.uid, message, kind)
        commit(task)
        drain()
    }

    /// After a relaunch: a task that was mid-run here died with the process.
    /// Say so on its card instead of leaving a timer that never stops.
    public func recoverInterrupted() {
        let running = TaskState.running.rawValue
        let tasks = (try? context.fetch(FetchDescriptor<TodoTask>(
            predicate: #Predicate { $0.stateRaw == running }))) ?? []
        // Only tasks this device was logging; a relayed `running` belongs to the Mac.
        // A hand-off's `running` is the Mac mini's, even though this device logs its steps.
        for task in tasks where !runningIDs.contains(task.uid) && !sending.contains(task.uid) && !task.isMacMiniHandoff {
            guard let last = steps(for: task.uid).last else { continue }
            task.state = .failed
            if last.kind == .sending {
                log(task.uid, L("전송을 확인하지 못했어요. 같은 내용을 다시 보내기 전에 보낸 내역을 확인해 주세요.",
                                "Delivery couldn't be confirmed. Check your sent history before sending again."), .sendUnconfirmed)
            } else {
                log(task.uid, L("중단됨 · 다시 실행", "Interrupted · run again"), .interrupted)
            }
            commit(task)
        }
    }

    private func hasPendingOrUnconfirmedSend(_ uid: UUID) -> Bool {
        let kind = steps(for: uid).last?.kind
        return kind == .sending || kind == .sendUnconfirmed
    }

    public func steps(for uid: UUID) -> [TaskStep] {
        let descriptor = FetchDescriptor<TaskStep>(predicate: #Predicate { $0.taskUID == uid },
                                                   sortBy: [SortDescriptor(\.at)])
        return (try? context.fetch(descriptor)) ?? []
    }

    // MARK: -

    private func run(_ task: TodoTask) {
        let uid = task.uid
        let draftOnly = Self.isExternal(task.actionKind)
        runningIDs.insert(uid)
        task.state = .running
        // Each run opens with a `.plan` line — the card's timer counts from it.
        log(uid, L("시작", "Started"), .plan)
        commit(task)
        handles[uid] = Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let outcome = try await work(task, draftOnly) { [weak self] line in
                    guard !Task.isCancelled else { return }
                    self?.log(uid, line, .step)
                }
                guard !Task.isCancelled, runningIDs.contains(uid) else { return }
                switch outcome {
                case .done(let report) where !draftOnly:
                    task.resultMarkdown = report
                    task.state = .done
                    log(uid, L("완료", "Done"), .done)
                case .done(let draft), .needsApproval(let draft):
                    // An external action never finishes without the user's
                    // tap, whatever the work claims.
                    task.resultMarkdown = draft
                    task.state = .needsUser
                    log(uid, L("확인 필요 — 승인하면 보내요", "Needs you — approve to send"), .draft)
                }
            } catch {
                guard !Task.isCancelled, runningIDs.contains(uid) else { return }
                task.resultMarkdown = L("실패: ", "Failed: ") + error.localizedDescription
                task.state = .failed
                log(uid, error.localizedDescription, .failed)
            }
            runningIDs.remove(uid)
            handles[uid] = nil
            commit(task)
            drain()
        }
    }

    private func drain() {
        while runningIDs.count < maxConcurrent, !waiting.isEmpty {
            let uid = waiting.removeFirst()
            let descriptor = FetchDescriptor<TodoTask>(predicate: #Predicate { $0.uid == uid })
            if let next = try? context.fetch(descriptor).first { start(next) }
        }
    }

    private func log(_ uid: UUID, _ text: String, _ kind: TaskStepKind) {
        context.insert(TaskStep(taskUID: uid, text: text, kind: kind))
        try? context.save()
    }

    private func commit(_ task: TodoTask) {
        task.touch()
        try? context.save()
        onChange?(task)
    }
}
