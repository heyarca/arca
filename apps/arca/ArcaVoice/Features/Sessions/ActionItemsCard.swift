import SwiftData
import SwiftUI
import ArcaVoiceKit

@MainActor
struct ActionItemsCard: View {
    let note: SessionNote
    let session: RecordingSession

    @Environment(\.modelContext) private var modelContext
    @State private var editing: EditingDraft?
    @State private var editConflict = false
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
            groups.append(ActionItemGroup(name: L("담당 확인 필요", "Owner to confirm"),
                                          kind: .unassigned, entries: unassigned))
        }
        return groups
    }

    var body: some View {
        Group {
            #if os(macOS)
            ArcaInfoCard { macCardContent }
                .contextMenu { macAddAll }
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
            #if os(macOS)
            .background(ArcaTheme.bg)
            #endif
            .presentationCompactAdaptation(.sheet)
        }
        .alert(L("할 일이 변경됐어요", "The action item changed"), isPresented: $editConflict) {
            Button(L("확인", "OK"), role: .cancel) {}
        } message: {
            Text(L("할 일을 확인한 다음 다시 시도해 주세요.", "Review the action items and try again."))
        }
    }

    #if os(macOS)
    private var macEntries: [ActionItemEntry] {
        groupedItems.flatMap(\.entries)
    }

    private var macCardContent: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "checkmark.square")
                    .font(.system(size: 20, weight: .medium))
                    .frame(width: 20, height: 20)
                Text(L("할 일", "Action items"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text("\(items.count)")
                    .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                    .foregroundStyle(ArcaTheme.dim)
            }
            VStack(alignment: .leading, spacing: 10) {
                ForEach(Array(macEntries.enumerated()), id: \.element.index) { offset, entry in
                    if offset > 0 {
                        Rectangle().fill(ArcaTheme.line).frame(height: 1)
                    }
                    macItemRow(entry)
                }
            }
        }
    }

    @ViewBuilder
    private var macAddAll: some View {
        let pending = macEntries.filter { isOwner($0.item.assigneeName) && $0.item.todoTaskUID == nil }
        if !pending.isEmpty {
            Button(L("모두 넣기", "Add all")) {
                for entry in pending { linkItem(at: entry.index) }
            }
            .disabled(pending.allSatisfy { linkingIndices.contains($0.index) })
        }
    }

    private func macItemRow(_ entry: ActionItemEntry) -> some View {
        let item = entry.item
        let name = isOwner(item.assigneeName)
            ? ownerName : normalized(item.assigneeName) ?? L("담당 확인 필요", "Owner to confirm")
        return VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .top, spacing: 10) {
                SessionSpeakerAvatar(name: normalized(item.assigneeName) == nil ? "?" : name)
                VStack(alignment: .leading, spacing: 1.33) {
                    MarkdownInlineText(item.text)
                        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                        .foregroundStyle(ArcaTheme.ink)
                        .textSelection(.enabled)
                        .frame(minHeight: 20)
                    Text(([name] + [item.hasDeadlineValue ? item.dueDisplay : nil,
                                    item.evidence?.min().map(MeetingNoteMarkdown.clock)].compactMap { $0 })
                            .joined(separator: " · "))
                        .arcaTypography(size: 13, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.dim)
                        .frame(minHeight: 16)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if item.todoTaskUID != nil {
                    Text(L("할 일에 있음", "In Actions"))
                        .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.mute)
                        .fixedSize()
                } else if isOwner(item.assigneeName) {
                    Button(L("넣기", "Add")) { linkItem(at: entry.index) }
                        .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.o1)
                        .buttonStyle(.plain)
                        .arcaInteractiveCursor()
                        .fixedSize()
                        .disabled(linkingIndices.contains(entry.index))
                }
            }
            if let message = calendarErrors[entry.index] {
                Text(message)
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.o1)
                    .padding(.leading, 32)
            }
        }
        .contentShape(Rectangle())
        .contextMenu {
            Button(L("할 일 고치기", "Edit to-do")) {
                editing = EditingDraft(item: item)
            }
            macAddAll
        }
        .help(L("오른쪽 클릭으로 할 일을 고칠 수 있어요", "Right-click to edit this to-do"))
    }

    #endif

    #if !os(macOS)
    @ViewBuilder
    private var cardContent: some View {
        Label(L("할 일", "Action items"), systemImage: "flag.fill")
            .arcaText(.headline)

        #if os(iOS)
        if PhoneRelay.shared.hasActionConflict(meeting: session.directoryName) {
            Label(L("Mac과 iPhone의 할 일 변경 내용이 달라요. 두 기기의 할 일을 확인해 주세요.",
                    "Action items conflict with the Mac copy. Review both versions before syncing."),
                  systemImage: "exclamationmark.triangle")
                .font(.caption)
                .foregroundStyle(.orange)
        }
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
                    .foregroundStyle(color(for: item.assigneeName ?? L("담당 확인 필요", "Owner to confirm")))
                    .frame(width: 14)
                MarkdownInlineText(item.text)
                    .font(.body)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if item.hasDeadlineValue {
                    dueChip(item.dueDisplay)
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
                    editing = EditingDraft(item: item)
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
            }
            if let message = calendarErrors[entry.index] {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
        }
    }

    private func dueChip(_ due: String) -> some View {
        Label {
            Text(due)
        } icon: {
            Image(systemName: "calendar")
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(.quaternary.opacity(0.6), in: Capsule())
    }

    #endif

    private func saveEditedItem(_ draft: EditingDraft) {
        guard let raw = note.actionItemsJSON, items.contains(draft.original),
              let next = try? MeetingActionSync.edit(raw, expected: draft.original, change: { item in
                  item["text"] = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
                  let name = normalized(draft.assigneeName)
                  if name != draft.original.assigneeName { item["assigneeName"] = name as Any? ?? NSNull() }
                  let chosen = draft.hasDue ? MeetingNotes.ActionItem.civilDay(draft.due) : nil
                  let before = draft.original.resolvedDue.map { MeetingNotes.ActionItem.civilDay($0) }
                  if chosen != before || draft.clearTextDeadline {
                      MeetingActionSync.setDeadline(&item, day: chosen)
                  }
              }) else {
            editing = nil
            editConflict = true
            return
        }
        save(next)
        editing = nil
    }

    private func linkItem(at index: Int) {
        guard !linkingIndices.contains(index) else { return }
        linkingIndices.insert(index)
        calendarErrors[index] = nil

        Task { @MainActor in
            defer { linkingIndices.remove(index) }
            let current = items
            guard current.indices.contains(index), current[index].todoTaskUID == nil else { return }
            guard let raw = note.actionItemsJSON,
                  let prepared = try? MeetingActionSync.edit(raw, expected: current[index], change: { _ in }),
                  let migrated = try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: prepared) else {
                editConflict = true
                return
            }
            let item = migrated[index]
            let detail = taskDetail(for: item)
            let task = TodoTask(
                title: item.text,
                detail: detail,
                actionKind: .manual,
                source: "meeting:\(session.directoryName)"
            )
            task.urgency = urgency(for: item.resolvedDue)
            task.dueAt = item.resolvedDue
            modelContext.insert(task)
            if let linked = try? MeetingActionSync.edit(prepared, expected: item, change: {
                $0["todoTaskUID"] = task.uid.uuidString
            }) { save(linked) }

            if let due = item.resolvedDue {
                do {
                    let eventID = try await createCalendarEvent(title: item.text, due: due, description: detail)
                    if let raw = note.actionItemsJSON,
                       let updated = try? MeetingActionSync.edit(raw, expected: item, change: {
                           $0["calendarEventID"] = eventID
                       }) { save(updated) }
                } catch {
                    calendarErrors[index] = L("캘린더에 넣지 못했어요. \(error.localizedDescription)",
                                              "Couldn't add it to your calendar. \(error.localizedDescription)")
                }
            }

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

    private func createCalendarEvent(title: String, due: Date, description: String) async throws -> String {
        try await CalendarEventCreator.create(title: title, start: due, description: description)
    }

    private func save(_ next: Data) {
        note.actionItemsJSON = next
        session.touch()
        try? modelContext.save()
    }

    private func taskDetail(for item: MeetingNotes.ActionItem) -> String {
        var detail = L("회의: \(session.title)", "Meeting: \(session.title)")
        if item.hasDeadlineValue {
            let formatted = item.dueDisplay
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
    let original: MeetingNotes.ActionItem
    var text: String
    var hasDue: Bool
    var due: Date
    var clearTextDeadline = false
    var assigneeName: String

    init(item: MeetingNotes.ActionItem) {
        self.original = item
        self.text = item.text
        self.hasDue = item.resolvedDue != nil
        self.due = item.resolvedDue ?? Date.now
        self.assigneeName = item.assigneeName ?? ""
    }
}

private struct ActionItemEditor: View {
    @State var draft: EditingDraft
    let onCancel: () -> Void
    let onSave: (EditingDraft) -> Void

    @ViewBuilder
    private var clearTextDeadline: some View {
        if draft.original.hasDeadlineValue && draft.original.resolvedDue == nil && !draft.clearTextDeadline {
            Button(L("마감일 지우기", "Clear deadline")) { draft.clearTextDeadline = true }
        }
    }

    #if os(macOS)
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            TextField(L("할 일", "To-do"), text: $draft.text, axis: .vertical)
                .macSettingsField(L("할 일", "To-do"))
            Toggle(isOn: $draft.hasDue) {
                Text(L("마감일", "Due date"))
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .toggleStyle(.switch)
            .tint(ArcaTheme.ember)
            .frame(minHeight: 44)
            if !draft.hasDue { clearTextDeadline }
            if draft.hasDue {
                DatePicker(selection: $draft.due, displayedComponents: .date) {
                    Text(L("날짜", "Date"))
                        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .datePickerStyle(.compact)
                .frame(minHeight: 44)
            }
            TextField(L("담당자", "Assignee"), text: $draft.assigneeName)
                .macSettingsField(L("담당자", "Assignee"))

            HStack(spacing: 10) {
                Spacer()
                Button(L("취소", "Cancel"), action: onCancel)
                    .buttonStyle(MacActionDialogButtonStyle())
                Button(L("저장", "Save")) { onSave(draft) }
                    .buttonStyle(MacActionDialogButtonStyle(prominent: true))
                    .keyboardShortcut(.defaultAction)
                    .disabled(draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .foregroundStyle(ArcaTheme.ink)
    }
    #else
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            TextField(L("할 일", "To-do"), text: $draft.text, axis: .vertical)
                .textFieldStyle(.roundedBorder)
            Toggle(L("마감일", "Due date"), isOn: $draft.hasDue)
            if !draft.hasDue { clearTextDeadline }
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
    #endif
}

#if DEBUG && os(macOS)
@MainActor
enum MacActionItemEditorPreview {
    static func editor(text: String, assignee: String?, due: Date?) -> some View {
        ActionItemEditor(
            draft: EditingDraft(item: MeetingNotes.ActionItem(text: text, assigneeName: assignee, due: due)),
            onCancel: {}, onSave: { _ in })
    }
}

#endif
