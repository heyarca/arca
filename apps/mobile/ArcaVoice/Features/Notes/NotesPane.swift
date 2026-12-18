#if os(iOS)
import ArcaVoiceKit
import SwiftUI

/// Memory → 메모: the notes written on this phone and on the Mac, newest first.
struct NotesPane: View {
    let searchText: String
    let open: (String) -> Void
    @State private var center = NoteCenter.shared

    var body: some View {
        let notes = center.store.search(searchText)
        VStack(alignment: .leading, spacing: 10) {
            Button { center.newNote() } label: {
                HStack(spacing: 10) {
                    Image(systemName: "square.and.pencil")
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(ArcaTheme.ember)
                    Text(L("새 메모", "New note"))
                        .arcaTypography(size: 17, lineHeight: 22, weight: .semibold)
                        .foregroundStyle(ArcaTheme.ink)
                    Spacer(minLength: 0)
                    Text(L("바로 적기", "Just type"))
                        .arcaTypography(size: 13, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute)
                }
                .padding(.horizontal, 16).frame(height: 54)
                .arcaGlass(radius: 18)
            }
            .buttonStyle(.arcaPress)
            .accessibilityIdentifier("notes-new")

            if notes.isEmpty {
                VStack(spacing: 6) {
                    Text(searchText.isEmpty ? L("아직 메모가 없어요", "No notes yet") : L("맞는 메모가 없어요", "No matching notes"))
                        .arcaTypography(size: 16, lineHeight: 21, weight: .medium)
                        .foregroundStyle(ArcaTheme.ink)
                    if searchText.isEmpty {
                        Text(L("떠오른 걸 적어 두면 Arca가 정리해서 Mac과 함께 보관해요.",
                               "Jot anything down. Arca sorts it and keeps it with your Mac."))
                            .arcaTypography(size: 14, lineHeight: 19)
                            .foregroundStyle(ArcaTheme.mute)
                            .multilineTextAlignment(.center)
                    }
                }
                .frame(maxWidth: .infinity).padding(.vertical, 36)
            } else {
                VStack(spacing: 0) {
                    ForEach(notes) { note in
                        Button { open(note.id) } label: { NoteRow(note: note) }
                            .buttonStyle(.plain)
                            .accessibilityIdentifier("note-row")
                            .contextMenu {
                                Button(role: .destructive) { center.store.delete(note.id) } label: {
                                    Label(L("메모 지우기", "Delete note"), systemImage: "trash")
                                }
                            }
                        if note.id != notes.last?.id { Divider().padding(.leading, 16) }
                    }
                }
                .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(ArcaTheme.line))
            }
            if center.lastSyncFailed, center.store.notes.contains(where: \.dirty) {
                Label(L("Mac에 연결되면 올라가요", "Uploads when your Mac is reachable"), systemImage: "icloud.slash")
                    .arcaTypography(size: 12, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
                    .padding(.horizontal, 4)
            }
        }
        .task { center.scheduleSync() }
    }
}

private struct NoteRow: View {
    let note: PhoneNote

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(note.title.isEmpty ? L("제목 없음", "Untitled") : note.title)
                    .arcaTypography(size: 16, lineHeight: 21, weight: .semibold)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(1)
                Spacer(minLength: 0)
                Text(Date(timeIntervalSince1970: Double(note.updatedAt) / 1000), format: .relative(presentation: .numeric))
                    .arcaTypography(size: 12, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.faint)
                    .lineLimit(1)
            }
            if !note.preview.isEmpty {
                Text(note.preview)
                    .arcaTypography(size: 14, lineHeight: 19)
                    .foregroundStyle(ArcaTheme.mute)
                    .lineLimit(2)
            }
            if note.kind != nil || !note.tags.isEmpty {
                HStack(spacing: 6) {
                    if let kind = note.kind { NoteKindChip(text: NoteKindChip.label(kind)) }
                    ForEach(note.tags.prefix(3), id: \.self) { NoteKindChip(text: "#" + $0) }
                }
                .padding(.top, 2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16).padding(.vertical, 12)
        .contentShape(Rectangle())
    }
}
#endif
