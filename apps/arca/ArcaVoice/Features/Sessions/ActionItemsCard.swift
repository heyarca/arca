import SwiftData
import SwiftUI
import ArcaVoiceKit

@MainActor
struct ActionItemsCard: View {
    let note: SessionNote
    let session: RecordingSession

    @Environment(\.modelContext) private var modelContext
    @State private var editing: EditingDraft?
    @State private var linkingIndices: Set<Int> = []
    @Query private var tasks: [TodoTask]
    @State private var calendarErrors: [Int: String] = [:]

    private var ownerName: String {
        let stored = UserDefaults.standard.string(forKey: "ownerName")?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return stored?.isEmpty == false ? stored! : "Me"
    }

    private var items: [MeetingNotes.ActionItem] {
        guard let data = note.actionItemsJSON,
              let decoded = try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data) else {
            return []
        }
        return decoded
    }

    private var groupedItems: [ActionItemGroup] {
        let indexed = items.enumerated().map { ActionItemEntry(index: $0.offset, item: $0.element) }
        let owner = indexed.filter { isOwner($0.item.assigneeName) }
        let unassigned = indexed.filter { normalized($0.item.assigneeName) == nil }
        let names = Set(indexed.compactMap { entry -> String? in
            guard let name = normalized(entry.item.assigneeName), !isOwner(name) else { return nil }
            return name
        }).sorted { $0.localizedStandardCompare($1) == .orderedAscending }

        var groups: [ActionItemGroup] = []
        if !owner.isEmpty {
            groups.append(ActionItemGroup(name: ownerName, kind: .owner, entries: owner))
        }
        for name in names {
            groups.append(ActionItemGroup(
                name: name,
                kind: .named,
                entries: indexed.filter { normalized($0.item.assigneeName) == name }
            ))
        }
        if !unassigned.isEmpty {
            groups.append(ActionItemGroup(name: L("담당자 없음", "Unassigned"),
                                          kind: .unassigned, entries: unassigned))
        }
        return groups
    }

    var body: some View {
        Group {
            #if os(macOS)
            VStack(alignment: .leading, spacing: 12) { cardContent }
                .padding(14)
                .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 12))
            #else
            ArcaInfoCard { cardContent }
            #endif
        }
        .popover(item: $editing) { draft in
            ActionItemEditor(
                draft: draft,
                onCancel: { editing = nil },
                onSave: saveEditedItem
            )
            .frame(minWidth: 300)
            .padding()
            .presentationCompactAdaptation(.sheet)
        }
    }

    @ViewBuilder
    private var cardContent: some View {
        Label(L("할 일", "Action items"), systemImage: "flag.fill")
            #if os(macOS)
            .font(.headline)
            #else
            .arcaText(.headline)
            #endif

        ForEach(groupedItems) { group in
            groupView(group)
        }
    }

    private func groupView(_ group: ActionItemGroup) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                Circle()
                    .fill(color(for: group.name))
                    .frame(width: 8, height: 8)
                Text(group.name)
                    .font(.subheadline.weight(.semibold))
                Text("\(group.entries.count)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(.quaternary, in: Capsule())
            }

            if group.kind == .owner, group.entries.contains(where: { $0.item.todoTaskUID == nil }) {
                ownerPrompt(entries: group.entries)
            }

            ForEach(group.entries, id: \.index) { entry in
                itemRow(entry)
            }
        }
    }

    private func ownerPrompt(entries: [ActionItemEntry]) -> some View {
        let pending = entries.filter { $0.item.todoTaskUID == nil }
        return HStack(spacing: 8) {
            Text(L("내 할 일과 마감일로 넣을까요?", "Add these to your to-dos with due dates?"))
                .font(.caption)
                .foregroundStyle(.secondary)
            Spacer(minLength: 8)
            Button(L("모두 넣기", "Add all")) {
                for entry in pending {
                    linkItem(at: entry.index)
                }
            }
            .buttonStyle(.borderless)
            .disabled(pending.allSatisfy { linkingIndices.contains($0.index) })
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 8))
    }

    private func itemRow(_ entry: ActionItemEntry) -> some View {
        let item = entry.item
        return VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(systemName: "flag.fill")
                    .font(.caption)
                    .foregroundStyle(color(for: item.assigneeName ?? L("담당자 없음", "Unassigned")))
                    .frame(width: 14)
                Text(item.text)
                    .font(.body)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let due = item.due {
                    dueChip(due)
                }
                if isOwner(item.assigneeName), item.todoTaskUID == nil {
                    Button(L("넣기", "Add")) {
                        linkItem(at: entry.index)
                    }
                    .font(.caption)
                    .buttonStyle(.borderless)
                    .disabled(linkingIndices.contains(entry.index))
                }
                Button {
                    editing = EditingDraft(index: entry.index, item: item)
                } label: {
                    Image(systemName: "pencil.circle")
                }
                .buttonStyle(.arcaPress)
                .foregroundStyle(.tertiary)
                .accessibilityLabel(L("할 일 고치기", "Edit to-do"))
            }

            if let handoff = handoffTask(for: item) {
                HandoffStatusLine(taskID: handoff.uid)
                    .padding(.leading, 22)
            } else {
                if item.todoTaskUID != nil {
                    Label(L("할 일에 넣었어요", "Added to your to-dos"), systemImage: "checkmark.circle.fill")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                // Only a to-do that's still just open can move to the Mac mini: a
                // higher relay state (done, failed…) would win the merge back.
                if isMine(item), (linkedTask(for: item)?.state ?? .open) == .open {
                    HandToArcaButton(compact: true) { handToArca(at: entry.index) }
                        .padding(.leading, 22)
                        .disabled(linkingIndices.contains(entry.index))
                }
            }
            if let message = calendarErrors[entry.index] {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
        }
    }

    private func dueChip(_ due: Date) -> some View {
        Label {
            Text(due, format: .dateTime.month().day())
        } icon: {
            Image(systemName: "calendar")
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(.quaternary.opacity(0.6), in: Capsule())
    }

    private func saveEditedItem(_ draft: EditingDraft) {
        var next = items
        guard next.indices.contains(draft.index) else { return }
        next[draft.index].text = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
        next[draft.index].assigneeName = normalized(draft.assigneeName)
        next[draft.index].due = draft.hasDue ? draft.due : nil
        save(next)
        editing = nil
    }

    private func linkItem(at index: Int) {
        guard !linkingIndices.contains(index) else { return }
        linkingIndices.insert(index)
        calendarErrors[index] = nil

        Task { @MainActor in
            var next = items
            guard next.indices.contains(index), next[index].todoTaskUID == nil else {
                linkingIndices.remove(index)
                return
            }

            let item = next[index]
            let detail = taskDetail(for: item)
            let task = TodoTask(
                title: item.text,
                detail: detail,
                actionKind: .manual,
                source: "meeting:\(session.directoryName)"
            )
            task.urgency = urgency(for: item.due)
            task.dueAt = item.due
            modelContext.insert(task)
            next[index].todoTaskUID = task.uid.uuidString

            if let due = item.due {
                do {
                    let eventID = try await createCalendarEvent(title: item.text, due: due, description: detail)
                    next[index].calendarEventID = eventID
                } catch {
                    calendarErrors[index] = L("캘린더에 넣지 못했어요. \(error.localizedDescription)",
                                              "Couldn't add it to your calendar. \(error.localizedDescription)")
                }
            }

            save(next)
            linkingIndices.remove(index)
        }
    }

    private func linkedTask(for item: MeetingNotes.ActionItem) -> TodoTask? {
        guard let raw = item.todoTaskUID, let uid = UUID(uuidString: raw) else { return nil }
        return tasks.first { $0.uid == uid }
    }

    private func handoffTask(for item: MeetingNotes.ActionItem) -> TodoTask? {
        guard let task = linkedTask(for: item), task.isMacMiniHandoff else { return nil }
        return task
    }

    /// "ARCA한테 시키기": one tap, no dialog. Uses the linked to-do if there is
    /// one, else files it first; either way the Mac mini ARCA does the work.
    private func handToArca(at index: Int) {
        guard !linkingIndices.contains(index) else { return }
        var next = items
        guard next.indices.contains(index) else { return }
        let item = next[index]
        if let task = linkedTask(for: item) {
            if task.detail.count < 40 { task.detail = handoffDetail(for: item) }
            MacMiniHandoff.send(task)
            return
        }
        let task = MacMiniHandoff.create(
            title: item.text, detail: handoffDetail(for: item),
            origin: "meeting:\(session.directoryName)", dueAt: item.due,
            urgency: urgency(for: item.due), context: modelContext)
        next[index].todoTaskUID = task.uid.uuidString
        save(next)
    }

    /// What the Mac mini needs to act without the phone: the ask, the meeting,
    /// the due date, and the summary for context.
    private func handoffDetail(for item: MeetingNotes.ActionItem) -> String {
        var detail = taskDetail(for: item)
        if let owner = item.assigneeName, !owner.isEmpty { detail += L("\n담당: \(owner)", "\nOwner: \(owner)") }
        let summary = String((note.summaryMarkdown ?? "").prefix(1500))
        if !summary.isEmpty { detail += L("\n\n회의 요약:\n", "\n\nMeeting summary:\n") + summary }
        return detail
    }

    /// The owner's items, plus unassigned ones (same rule as the to-do filing).
    private func isMine(_ item: MeetingNotes.ActionItem) -> Bool {
        isOwner(item.assigneeName) || MeetingDelegation.isMine(item.assigneeName)
    }

    private func createCalendarEvent(title: String, due: Date, description: String) async throws -> String {
        try await CalendarEventCreator.create(title: title, start: due, description: description)
    }

    private func save(_ next: [MeetingNotes.ActionItem]) {
        note.actionItemsJSON = try? JSONEncoder().encode(next)
        session.touch()
        try? modelContext.save()
    }

    private func taskDetail(for item: MeetingNotes.ActionItem) -> String {
        var detail = L("회의: \(session.title)", "Meeting: \(session.title)")
        if let due = item.due {
            let formatted = due.formatted(date: .abbreviated, time: .omitted)
            detail += L("\n마감: \(formatted)", "\nDue: \(formatted)")
        }
        return detail
    }

    private func urgency(for due: Date?) -> TaskUrgency {
        guard let due else { return .soon }
        let threshold = Date.now.addingTimeInterval(2 * 24 * 60 * 60)
        return due <= threshold ? .today : .soon
    }

    private func isOwner(_ name: String?) -> Bool {
        guard let normalizedName = normalized(name) else { return false }
        return normalizedName.caseInsensitiveCompare(ownerName) == .orderedSame
            || normalizedName.caseInsensitiveCompare("Me") == .orderedSame
    }

    private func normalized(_ name: String?) -> String? {
        let value = name?.trimmingCharacters(in: .whitespacesAndNewlines)
        return value?.isEmpty == false ? value : nil
    }

    private func color(for name: String) -> Color {
        let scalars = name.unicodeScalars.reduce(0) { $0 + Int($1.value) }
        return ArcaTheme.speakerColors[abs(scalars) % ArcaTheme.speakerColors.count]
    }
}

private struct ActionItemEntry {
    let index: Int
    let item: MeetingNotes.ActionItem
}

private struct ActionItemGroup: Identifiable {
    enum Kind { case owner, named, unassigned }

    let name: String
    let kind: Kind
    let entries: [ActionItemEntry]

    var id: String { "\(name)-\(kind)" }
}

private struct EditingDraft: Identifiable {
    let id = UUID()
    let index: Int
    var text: String
    var hasDue: Bool
    var due: Date
    var assigneeName: String

    init(index: Int, item: MeetingNotes.ActionItem) {
        self.index = index
        self.text = item.text
        self.hasDue = item.due != nil
        self.due = item.due ?? Date.now
        self.assigneeName = item.assigneeName ?? ""
    }
}

private struct ActionItemEditor: View {
    @State var draft: EditingDraft
    let onCancel: () -> Void
    let onSave: (EditingDraft) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            TextField(L("할 일", "To-do"), text: $draft.text, axis: .vertical)
                .textFieldStyle(.roundedBorder)
            Toggle(L("마감일", "Due date"), isOn: $draft.hasDue)
            if draft.hasDue {
                DatePicker(L("날짜", "Date"), selection: $draft.due, displayedComponents: .date)
                    .datePickerStyle(.compact)
            }
            TextField(L("담당자", "Assignee"), text: $draft.assigneeName)
                .textFieldStyle(.roundedBorder)

            HStack {
                Spacer()
                Button(L("취소", "Cancel"), action: onCancel)
                Button(L("저장", "Save")) { onSave(draft) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
    }
}

