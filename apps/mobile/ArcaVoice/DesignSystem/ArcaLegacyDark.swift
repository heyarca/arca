import SwiftUI

/// Keeps unconverted screens readable without changing the surrounding window.
struct ArcaLegacyDark: ViewModifier {
    func body(content: Content) -> some View {
        content.environment(\.colorScheme, .dark)
            #if os(iOS)
            .toolbarColorScheme(.dark, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
            #endif
    }
}

extension View {
    func arcaLegacyDark() -> some View { modifier(ArcaLegacyDark()) }
}
