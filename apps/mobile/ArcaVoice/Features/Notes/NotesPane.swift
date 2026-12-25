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
        VStack(alignment: .leading, spacing: 0) {
            Button { center.newNote() } label: {
                HStack(spacing: 10) {
                    Image(systemName: "plus").font(.system(size: 16, weight: .medium))
                    Text(L("새 메모", "New note")).arcaText(.headline)
                    Spacer(minLength: 0)
                }
                .foregroundStyle(ArcaTheme.ink)
                .frame(minHeight: 58)
                .contentShape(Rectangle())
            }
            .buttonStyle(.arcaPress)
            .accessibilityIdentifier("notes-new")
            ArcaHairline()

            if notes.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    Text(searchText.isEmpty ? L("아직 메모가 없어요", "No notes yet") : L("맞는 메모가 없어요", "No matching notes"))
                        .arcaText(.headline)
                        .foregroundStyle(ArcaTheme.ink)
                    if searchText.isEmpty {
                        Text(L("떠오른 걸 적어 두면 Arca가 정리해서 Mac과 함께 보관해요.",
                               "Jot anything down. Arca sorts it and keeps it with your Mac."))
                            .arcaTypography(size: 15, lineHeight: 22)
                            .foregroundStyle(ArcaTheme.mute)
                    }
                }
                .padding(.vertical, 20)
            } else {
                ForEach(notes) { note in
                    Button { open(note.id) } label: { NoteRow(note: note) }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("note-row")
                        .contextMenu {
                            Button(role: .destructive) { center.store.delete(note.id) } label: {
                                Label(L("메모 지우기", "Delete note"), systemImage: "trash")
                            }
                        }
                    if note.id != notes.last?.id { ArcaHairline() }
                }
            }
            if center.lastSyncFailed, center.store.notes.contains(where: \.dirty) {
                Label(L("Mac에 연결되면 올라가요", "Uploads when your Mac is reachable"), systemImage: "icloud.slash")
                    .arcaTypography(size: 12, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
                    .padding(.top, 12)
            }
        }
        .task { center.scheduleSync() }
    }
}

private struct NoteRow: View {
    let note: PhoneNote

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(note.title.isEmpty ? L("제목 없음", "Untitled") : note.title)
                    .arcaText(.headline)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(1)
                Spacer(minLength: 0)
                Text(Date(timeIntervalSince1970: Double(note.updatedAt) / 1000), format: .relative(presentation: .numeric))
                    .arcaText(.caption)
                    .foregroundStyle(ArcaTheme.mute)
                    .fixedSize()
            }
            let line = [note.preview, kinds].filter { !$0.isEmpty }.joined(separator: " · ")
            if !line.isEmpty {
                Text(line).arcaText(.caption).foregroundStyle(ArcaTheme.mute).lineLimit(1)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 58, alignment: .leading)
        .padding(.vertical, 2)
        .contentShape(Rectangle())
    }

    /// What Arca filed it under, in words.
    private var kinds: String {
        ([note.kind.map(NoteKindChip.label)].compactMap { $0 } + note.tags.prefix(3).map { "#" + $0 }).joined(separator: " ")
    }
}
#endif
