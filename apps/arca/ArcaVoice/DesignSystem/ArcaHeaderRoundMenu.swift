#if os(macOS)
import SwiftUI

struct ArcaHeaderRoundMenu<Content: View>: View {
    var symbol: String = "ellipsis"
    let label: String
    @ViewBuilder var content: () -> Content

    var body: some View {
        Menu(content: content) {
            Image(systemName: symbol)
                .font(.system(size: 16, weight: .medium))
                .foregroundStyle(ArcaTheme.ink)
                .frame(width: 43, height: 43)
                .contentShape(Circle())
                .arcaGlass(radius: 21.5, desktop: true)
        }
        .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
        .fixedSize()
        .arcaInteractiveCursor(shape: .circle)
        .accessibilityLabel(label)
        .help(label)
    }
}
#endif
