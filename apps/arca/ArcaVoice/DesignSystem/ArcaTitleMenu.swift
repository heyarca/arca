#if os(macOS)
import SwiftUI

struct ArcaTitleMenu<Content: View>: View {
    let title: String
    var size: CGFloat
    var lineHeight: CGFloat
    var weight: Font.Weight
    var tracking: CGFloat
    @ViewBuilder let content: () -> Content

    init(title: String, size: CGFloat, lineHeight: CGFloat,
         weight: Font.Weight = .semibold, tracking: CGFloat = 0,
         @ViewBuilder content: @escaping () -> Content) {
        self.title = title
        self.size = size
        self.lineHeight = lineHeight
        self.weight = weight
        self.tracking = tracking
        self.content = content
    }

    var body: some View {
        Menu(content: content) {
            Text(title)
                .arcaTypography(size: size, lineHeight: lineHeight, weight: weight, tracking: tracking)
                .foregroundStyle(ArcaTheme.ink)
                .contentShape(Rectangle())
        }
        .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
        .fixedSize()
        .arcaInteractiveCursor()
        .accessibilityLabel(title)
    }
}
#endif
