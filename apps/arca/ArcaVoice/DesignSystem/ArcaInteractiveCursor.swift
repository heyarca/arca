#if os(macOS)
import SwiftUI

extension View {
    /// Apply to an action, not a decorative container or an editing surface.
    func arcaInteractiveCursor(enabled: Bool = true) -> some View {
        modifier(ArcaInteractiveCursorModifier(enabled: enabled))
    }
}

private struct ArcaInteractiveCursorModifier: ViewModifier {
    @Environment(\.isEnabled) private var isEnabled
    let enabled: Bool

    func body(content: Content) -> some View {
        content.pointerStyle(isEnabled && enabled ? .link : .default)
    }
}
#endif
