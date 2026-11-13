#if os(macOS)
import SwiftUI

private struct MacProfileDestinationModifier: ViewModifier {
    @Environment(\.dismiss) private var dismiss
    var hasBackHeader: Bool

    func body(content: Content) -> some View {
        content
            .navigationBarBackButtonHidden(true)
            .safeAreaInset(edge: .top, spacing: 0) {
                if !hasBackHeader {
                    HStack {
                        ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back"), desktop: true) {
                            dismiss()
                        }
                        .keyboardShortcut("[", modifiers: .command)
                        .frame(width: 90, height: 43, alignment: .leading)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8)
                    .background(ArcaTheme.bg)
                }
            }
    }
}

extension View {
    func macProfileDestination(hasBackHeader: Bool = false) -> some View {
        modifier(MacProfileDestinationModifier(hasBackHeader: hasBackHeader))
    }
}
#endif
