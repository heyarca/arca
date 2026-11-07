import Foundation
import SwiftData
import SwiftUI
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// "ARCA한테 시키기": the phone is the remote, the always-on Mac mini (Hermes
/// ARCA) does the work — code, terminal, browser, things iOS can't run.
///
/// The phone marks a to-do with the `arca:` source and a non-empty rationale
/// (`TodoTask.handToMacMini`) and pushes it through the arca-brain relay. The
/// Mac mini pickup takes it within a minute, writes `running`, then `done`,
/// `needsUser` or `failed` with the report in `resultMarkdown`. While a
/// hand-off is out, the phone re-reads tasks.json every few seconds so the card
/// moves on its own: 보냄 → 하는 중 → 완료 / 확인 필요.
@MainActor
enum MacMiniHandoff {
    /// Sends an existing to-do to the Mac mini. One tap, no dialog.
    static func send(_ task: TodoTask) {
        guard !task.isHandoffInFlight else { return }
        task.handToMacMini()
        task.resultMarkdown = L("▸ Mac mini ARCA에게 보냈어요", "▸ Sent to ARCA on the Mac mini")
        guard let context = task.modelContext ?? AppServices.shared.container?.mainContext else { return }
        // The card's timer counts from the last `.plan` step.
        context.insert(TaskStep(taskUID: task.uid, text: L("Mac mini ARCA에게 보냈어요", "Sent to ARCA on the Mac mini"),
                                kind: .plan))
        try? context.save()
        BrainClient.track("handoff_mac_mini")
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        #endif
        RelaySync.shared.scheduleSync(after: 0.3)
        watch()
    }

    /// Makes a new to-do and sends it. `origin` is what it came from
    /// (`meeting:<session>`, `chat:<id>`…); the relay source becomes `arca:<origin>`.
    @discardableResult
    static func create(title: String, detail: String, origin: String, dueAt: Date? = nil,
                       urgency: TaskUrgency = .soon, context: ModelContext) -> TodoTask {
        let task = TodoTask(title: title, detail: detail, actionKind: .broad,
                            source: TodoTask.macMiniHandoffPrefix + origin)
        task.dueAt = dueAt
        task.urgency = urgency
        context.insert(task)
        send(task)
        return task
    }

    /// The Mac mini stopped for Min (approval or input) or failed: close this
    /// round and send a follow-up that carries its result. A new task, because
    /// an older state can never win the relay merge back from `needsUser`/`failed`.
    @discardableResult
    static func followUp(_ task: TodoTask) -> TodoTask? {
        guard let context = task.modelContext else { return nil }
        let approved = task.state == .needsUser
        let previous = String((task.resultMarkdown ?? "").prefix(2000))
        var detail = task.detail
        if !previous.isEmpty { detail += L("\n\n직전 결과:\n", "\n\nLast result:\n") + previous }
        detail += approved
            ? L("\n\nMin이 승인했어요. 이어서 진행해 주세요.", "\n\nMin approved. Go ahead.")
            : L("\n\n다시 해 주세요.", "\n\nPlease try again.")
        task.state = .done
        task.resultMarkdown = (task.resultMarkdown ?? "")
            + (approved ? L("\n\n→ 승인해서 다시 맡겼어요", "\n\n→ Approved and handed back")
                        : L("\n\n→ 다시 맡겼어요", "\n\n→ Handed back"))
        task.touch()
        context.insert(TaskStep(taskUID: task.uid,
                                text: approved ? L("승인해서 다시 맡겼어요", "Approved and handed back")
                                               : L("다시 맡겼어요", "Handed back"), kind: .done))
        let next = TodoTask(title: task.title, detail: detail, actionKind: .broad,
                            source: followUpSource(of: task.uid))
        next.dueAt = task.dueAt
        next.urgency = task.urgency
        context.insert(next)
        send(next)
        return next
    }

    static func followUpSource(of uid: UUID) -> String {
        TodoTask.macMiniHandoffPrefix + "followup:" + uid.uuidString
    }

    /// Called by the relay merge when the Mac mini moved a hand-off along:
    /// logs the step the card shows and, on the phone, says it landed.
    static func noteTransition(_ task: TodoTask, from old: TaskState) {
        guard task.isMacMiniHandoff, task.state != old, let context = task.modelContext else { return }
        let line: (String, TaskStepKind)?
        switch task.state {
        case .running: line = (L("Mac mini ARCA가 시작했어요", "ARCA on the Mac mini started"), .step)
        case .done: line = (L("끝났어요", "Done"), .done)
        case .needsUser: line = (L("확인이 필요해요", "Needs you"), .draft)
        case .failed: line = (L("하지 못했어요 · 다시 시키기", "Couldn't finish · send again"), .failed)
        default: line = nil
        }
        guard let line else { return }
        context.insert(TaskStep(taskUID: task.uid, text: line.0, kind: line.1))
        #if os(iOS)
        if task.state == .done || task.state == .needsUser {
            SummaryNotifier.taskHandled(title: task.title, needsReview: task.state == .needsUser)
        }
        #endif
    }

    // MARK: - Live progress

    private static var watcher: Task<Void, Never>?

    /// Re-reads the relay every few seconds while any hand-off is out, so the
    /// card moves without the user doing anything. Stops when none are left
    /// (or after two hours, the Mac mini's own job limit).
    static func watch() {
        guard watcher == nil, inFlightCount() > 0 else { return }
        watcher = Task { @MainActor in
            defer { watcher = nil }
            let deadline = Date.now.addingTimeInterval(2 * 3600)
            try? await Task.sleep(for: .seconds(4))
            while !Task.isCancelled, Date.now < deadline, inFlightCount() > 0 {
                // Not on the relay yet (still `.open` here) → full sync pushes it;
                // otherwise a cheap tasks.json read is enough.
                if unacknowledgedCount() > 0 {
                    await RelaySync.shared.syncNow()
                } else {
                    await RelaySync.shared.refreshTasks()
                }
                try? await Task.sleep(for: .seconds(12))
            }
        }
    }

    private static func inFlight() -> [TodoTask] {
        guard let context = AppServices.shared.container?.mainContext else { return [] }
        let tasks = (try? context.fetch(FetchDescriptor<TodoTask>())) ?? []
        return tasks.filter(\.isHandoffInFlight)
    }

    private static func inFlightCount() -> Int { inFlight().count }
    private static func unacknowledgedCount() -> Int { inFlight().filter { $0.state == .open }.count }
}

// MARK: - Look

/// State word for a hand-off, in the card's voice.
extension TodoTask {
    var handoffStateText: String {
        switch state {
        case .open, .tossed: return L("보냄 · Mac mini", "Sent · Mac mini")
        case .running: return L("하는 중 · Mac mini", "Working · Mac mini")
        case .done: return L("완료", "Done")
        case .needsUser: return L("확인 필요", "Needs you")
        case .failed: return L("못 했어요", "Couldn't finish")
        case .trashed: return L("삭제됨", "Deleted")
        }
    }
}

/// The one-tap action: "ARCA한테 시키기". Burnt orange on a soft fill — the
/// accent, never blue.
struct HandToArcaButton: View {
    var compact = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                Image(systemName: "arrow.up.forward.circle.fill")
                    .font(.system(size: compact ? 11 : 12, weight: .semibold))
                Text(L("ARCA한테 시키기", "Hand to ARCA"))
                    .font(.system(size: compact ? 12 : 13, weight: .semibold))
                    .lineLimit(1)
            }
            .padding(.horizontal, compact ? 10 : 12).padding(.vertical, compact ? 5 : 7)
            .background(ChatInk.accent.opacity(0.16), in: Capsule())
            .foregroundStyle(ChatInk.accent)
        }
        .buttonStyle(.arcaPress)
        .accessibilityHint(L("Mac mini의 ARCA가 이 일을 처리해요", "ARCA on the Mac mini will do this"))
    }
}

/// A hand-off's live line: pulsing dot + state + timer while it's out, the
/// first line of the report once it lands. Tap opens the step log and result.
struct HandoffStatusLine: View {
    let taskID: UUID
    @Query private var tasks: [TodoTask]
    @Query private var steps: [TaskStep]
    @Query private var followUps: [TodoTask]
    @State private var showDetail = false

    init(taskID: UUID) {
        self.taskID = taskID
        _tasks = Query(filter: #Predicate<TodoTask> { $0.uid == taskID })
        _steps = Query(filter: #Predicate<TaskStep> { $0.taskUID == taskID }, sort: \TaskStep.at)
        let source = MacMiniHandoff.followUpSource(of: taskID)
        _followUps = Query(filter: #Predicate<TodoTask> { $0.sourceRaw == source },
                           sort: \TodoTask.createdAt, order: .reverse)
    }

    var body: some View {
        // A follow-up round replaces this one on the row.
        if let next = followUps.first {
            AnyView(HandoffStatusLine(taskID: next.uid))
        } else if let task = tasks.first {
            Button { showDetail = true } label: { line(task) }
                .buttonStyle(.arcaPress)
                .sheet(isPresented: $showDetail) {
                    TaskDetailView(taskID: taskID)
                    #if os(macOS)
                        .frame(minWidth: 460, minHeight: 560)
                    #endif
                }
        }
    }

    private func line(_ task: TodoTask) -> some View {
        let live = task.isHandoffInFlight
        return VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                if live {
                    ArcaPet(size: 16, mood: .working)
                }
                StateDot(color: dotColor(task), live: live)
                Text(task.handoffStateText)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(task.state == .needsUser ? ChatInk.accent : ChatInk.primary)
                ElapsedLabel(steps: steps, live: live)
                    .font(.caption)
                    .foregroundStyle(ChatInk.secondary)
                Image(systemName: "chevron.right")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(ChatInk.tertiary)
            }
            if let preview = preview(task) {
                Text(preview)
                    .font(.caption)
                    .foregroundStyle(ChatInk.secondary)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    private func dotColor(_ task: TodoTask) -> Color {
        switch task.state {
        case .done: return ChatInk.muted
        case .failed, .trashed: return ChatInk.tertiary
        default: return ChatInk.accent
        }
    }

    /// The report's first real line, or what's happening right now.
    private func preview(_ task: TodoTask) -> String? {
        guard let result = task.resultMarkdown, !result.isEmpty else { return nil }
        let lines = result.split(separator: "\n").map {
            $0.replacingOccurrences(of: #"(\*\*|__|`|^#+\s*|^[-•▸]\s*)"#, with: "", options: .regularExpression)
                .trimmingCharacters(in: .whitespaces)
        }.filter { !$0.isEmpty && !$0.hasPrefix("ARCA 픽업") }
        return lines.first
    }
}
