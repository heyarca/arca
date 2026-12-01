#if os(iOS)
import SwiftUI

/// "작업 N단계" under a finished turn: collapsed by default, one line per tool step when opened.
struct PhoneWorkStepsRow: View {
    let work: PhoneWorkSteps
    @State private var open: Bool

    init(work: PhoneWorkSteps, initiallyOpen: Bool = false) {
        self.work = work
        _open = State(initialValue: initiallyOpen)
    }

    var body: some View {
        DisclosureGroup(isExpanded: $open) {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(work.steps.enumerated()), id: \.offset) { _, step in
                    Text(step.line).font(.caption).foregroundStyle(ArcaTheme.mute).lineLimit(1).truncationMode(.middle)
                }
                if let more = work.hiddenLabel { Text(more).font(.caption).foregroundStyle(ArcaTheme.mute) }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.top, 6)
        } label: {
            Label(work.title, systemImage: "wrench.and.screwdriver").font(.footnote.weight(.medium)).foregroundStyle(ArcaTheme.ink)
        }
        .padding(10)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 10))
    }
}
#endif
