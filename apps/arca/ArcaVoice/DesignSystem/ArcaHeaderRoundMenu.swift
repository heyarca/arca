#if os(macOS)
import SwiftUI

struct ArcaHeaderRoundMenu<Content: View>: View {
    var symbol: String = "ellipsis"
    let label: String
    var desktopGlyphSize: CGFloat = 20
    @ViewBuilder var content: () -> Content

    var body: some View {
        Menu(content: content) {
            Image(systemName: symbol)
                .font(.system(size: desktopGlyphSize, weight: .medium))
                .foregroundStyle(ArcaTheme.ink)
                .frame(width: 43, height: 43)
                .contentShape(Circle())
                .arcaGlass(radius: 21.5, desktop: true)
        }
        .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(label)
        .help(label)
    }
}
#endif
