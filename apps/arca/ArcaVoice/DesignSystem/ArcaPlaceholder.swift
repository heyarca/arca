#if os(macOS)
import SwiftUI

extension View {
    func arcaPlaceholder(_ text: String, isEmpty: Bool, size: CGFloat = 16,
                         lineHeight: CGFloat = 20, tracking: CGFloat = -0.16) -> some View {
        overlay(alignment: .leading) {
            if isEmpty {
                Text(text)
                    .arcaTypography(size: size, lineHeight: lineHeight, tracking: tracking)
                    .foregroundStyle(ArcaTheme.placeholder)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
        .accessibilityLabel(text)
    }
}
#endif
