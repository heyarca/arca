import Foundation
import SwiftData
import SwiftUI
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// Displays status for existing Mac mini tasks. Completing or retrying a
/// remote action requires a trusted executor contract, not a new relay task.
@MainActor
enum MacMiniHandoff {
    // Keep following tasks that older builds already created.
    static func followUpSource(of uid: UUID) -> String {
        TodoTask.macMiniHandoffPrefix + "followup:" + uid.uuidString
    }

    /// Called by the relay merge when the Mac mini moved a hand-off along:
    /// logs the step the card shows and, on the phone, says it landed.
    static func noteTransition(_ task: TodoTask, from old: TaskState) {
        guard task.isMacMiniHandoff, task.state != old, let context = task.modelContext else { return }
        let line: (String, TaskStepKind)?
        switch task.state {
        case .running: line = (L("Mac mini Arca가 시작했어요", "Arca on the Mac mini started"), .step)
        case .done: line = (L("끝났어요", "Done"), .done)
        case .needsUser: line = (L("확인이 필요해요", "Needs you"), .draft)
        case .failed: line = (L("하지 못했어요", "Couldn't finish"), .failed)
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
                await RelaySync.shared.refreshTasks()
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
