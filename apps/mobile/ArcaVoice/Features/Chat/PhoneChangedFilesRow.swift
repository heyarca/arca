#if os(iOS)
import SwiftUI

/// "바뀐 파일 N개" under a turn: collapsed by default, file names with +/− line counts when opened.
struct PhoneChangedFilesRow: View {
    let changed: PhoneChangedFiles
    @State private var open: Bool

    init(changed: PhoneChangedFiles, initiallyOpen: Bool = false) {
        self.changed = changed
        _open = State(initialValue: initiallyOpen)
    }

    var body: some View {
        DisclosureGroup(isExpanded: $open) {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(changed.files) { file in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        VStack(alignment: .leading, spacing: 0) {
                            Text(file.name).font(.footnote.weight(.medium)).lineLimit(1)
                            if !file.folder.isEmpty {
                                Text(file.folder).font(.caption2).foregroundStyle(ArcaTheme.mute).lineLimit(1).truncationMode(.head)
                            }
                        }
                        Spacer(minLength: 8)
                        Text(file.added).foregroundStyle(.green)
                        Text(file.removed).foregroundStyle(.red)
                    }
                    .font(.caption.monospacedDigit())
                    .accessibilityElement(children: .combine)
                }
                if let more = changed.hiddenLabel { Text(more).font(.caption).foregroundStyle(ArcaTheme.mute) }
            }.padding(.top, 6)
        } label: {
            Label(changed.title, systemImage: "doc.on.doc").font(.footnote.weight(.medium)).foregroundStyle(ArcaTheme.ink)
        }
        .padding(10)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 10))
    }
}
#endif
