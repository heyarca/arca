import ArcaVoiceKit
import SwiftData
import SwiftUI

/// The to-dos of a meeting as the reading page shows them: a circle, the words,
/// and one grey line that says whose it is and by when. The detailed page keeps
/// its card with the editor.
@MainActor
struct NotetakerTodos: View {
    let note: SessionNote
    let session: RecordingSession

    @Environment(\.modelContext) private var modelContext
    @Query private var tasks: [TodoTask]
    @AppStorage("ownerName") private var ownerName = "Me"
    @State private var editing: EditingDraft?
    @State private var editConflict = false

    private var items: [MeetingNotes.ActionItem] {
        note.actionItemsJSON.flatMap { try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: $0) } ?? []
    }

    var body: some View {
        let items = items
        VStack(alignment: .leading, spacing: 0) {
            if PhoneRelay.shared.hasActionConflict(meeting: session.directoryName) {
                Text(L("Mac과 iPhone의 할 일 변경 내용이 달라요. 두 기기의 할 일을 확인해 주세요.",
                       "Action items conflict with the Mac copy. Review both versions before syncing."))
                    .arcaText(.caption).foregroundStyle(ArcaTheme.o1).padding(.bottom, 8)
            }
            ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                row(item)
                if index < items.count - 1 { ArcaHairline().padding(.leading, 34) }
            }
        }
        .sheet(item: $editing) { draft in
            ActionItemEditor(draft: draft, onCancel: { editing = nil }, onSave: save)
                .padding(20)
                .presentationDetents([.medium])
        }
        .alert(L("할 일이 변경됐어요", "The action item changed"), isPresented: $editConflict) {
            Button(L("확인", "OK"), role: .cancel) {}
        } message: {
            Text(L("할 일을 확인한 다음 다시 시도해 주세요.", "Review the action items and try again."))
        }
    }

    private func row(_ item: MeetingNotes.ActionItem) -> some View {
        let task = linkedTask(for: item)
        let isDone = task?.state == .done
        return HStack(alignment: .firstTextBaseline, spacing: 12) {
            Button { toggle(item, task: task) } label: {
                Image(systemName: isDone ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 20, weight: .light))
                    .foregroundStyle(isDone ? ArcaTheme.ink : ArcaTheme.mute)
                    .contentTransition(.symbolEffect(.replace))
                    .frame(width: 22)
                    .contentShape(.interaction, Rectangle().inset(by: -11))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(isDone ? L("완료 취소", "Mark as not done") : L("완료", "Mark as done"))
            .accessibilityValue(item.text)
            .accessibilityIdentifier("notetaker-todo-check")
            Button { editing = EditingDraft(item: item) } label: {
                VStack(alignment: .leading, spacing: 2) {
                    MarkdownInlineText(item.text, allowsLinks: false).arcaTypography(size: 16, lineHeight: 23)
                        .strikethrough(isDone, color: ArcaTheme.mute)
                        .foregroundStyle(isDone ? ArcaTheme.mute : ArcaTheme.ink)
                    let line = Self.detail(of: item)
                    if !line.isEmpty {
                        Text(line).arcaText(.caption)
                            .foregroundStyle(!isDone && Self.isOverdue(item) ? ArcaTheme.o1 : ArcaTheme.mute)
                    }
                }
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint(L("할 일을 고쳐요", "Edits the to-do"))
            if let task, task.isMacMiniHandoff { HandoffStatusLine(taskID: task.uid) }
        }
        .padding(.vertical, 11)
    }

    /// "라비 · 12월 28일". Without an owner it says so: a guessed name would be worse.
    static func detail(of item: MeetingNotes.ActionItem) -> String {
        let name = item.assigneeName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return [name.isEmpty ? L("담당을 못 정했어요", "No owner yet") : name, due(of: item)]
            .compactMap { $0 }.joined(separator: " · ")
    }

    /// The day in words. A deadline nobody named a day for stays as it was said.
    static func due(of item: MeetingNotes.ActionItem) -> String? {
        guard item.hasDeadlineValue else { return nil }
        guard let day = item.resolvedDue else { return item.dueText }
        return day.formatted(.dateTime.month(.abbreviated).day().weekday(.abbreviated).locale(Locale(identifier: L("ko_KR", "en_US"))))
    }

    private static func isOverdue(_ item: MeetingNotes.ActionItem) -> Bool {
        item.resolvedDue.map { $0 < Calendar.current.startOfDay(for: .now) } ?? false
    }

    private func linkedTask(for item: MeetingNotes.ActionItem) -> TodoTask? {
        item.todoTaskUID.flatMap(UUID.init(uuidString:)).flatMap { uid in tasks.first { $0.uid == uid } }
    }

    // MARK: Changes

    /// A tick is a to-do in the person's own list, so it is there on the other
    /// pages and on the Mac too. An item nobody added yet gets one on its first tick.
    private func toggle(_ item: MeetingNotes.ActionItem, task: TodoTask?) {
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        guard let task = task ?? link(item) else { editConflict = true; return }
        let isDone = task.state == .done
        if !isDone { ActionsTaskInfo.cancelLocalWork(task) }
        withAnimation(.snappy(duration: 0.2)) { task.state = isDone ? .open : .done }
        task.touch()
        try? modelContext.save()
        RelaySync.shared.scheduleSync()
    }

    private func link(_ item: MeetingNotes.ActionItem) -> TodoTask? {
        let task = TodoTask(title: item.text, detail: L("회의: \(session.title)", "Meeting: \(session.title)"),
                            actionKind: .manual, source: "meeting:\(session.directoryName)")
        task.dueAt = item.resolvedDue
        // Empty would ask the Mac app to judge it.
        task.autonomyRationale = L("직접 하는 일이에요.", "You're handling this one.")
        guard let raw = note.actionItemsJSON,
              let linked = try? MeetingActionSync.edit(raw, expected: item, change: { $0["todoTaskUID"] = task.uid.uuidString })
        else { return nil }
        modelContext.insert(task)
        note.actionItemsJSON = linked
        session.touch()
        return task
    }

    private func save(_ draft: EditingDraft) {
        defer { editing = nil }
        guard let raw = note.actionItemsJSON, items.contains(draft.original), let next = try? draft.applied(to: raw) else {
            editConflict = true
            return
        }
        note.actionItemsJSON = next
        session.touch()
        try? modelContext.save()
    }
}
