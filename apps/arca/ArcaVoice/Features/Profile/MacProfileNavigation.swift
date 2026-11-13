#if os(macOS)
import SwiftUI
import ArcaVoiceKit

enum MacProfileBackPlacement {
    case insertedHeader, leadingOverlay
}

private struct MacProfileDestinationModifier: ViewModifier {
    @Environment(\.dismiss) private var dismiss
    var hasBackHeader: Bool
    var placement: MacProfileBackPlacement

    private var backControl: some View {
        ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back"), desktop: true) {
            dismiss()
        }
        .keyboardShortcut("[", modifiers: .command)
        .frame(width: 90, height: 43, alignment: .leading)
    }

    func body(content: Content) -> some View {
        content
            .navigationBarBackButtonHidden(true)
            .safeAreaInset(edge: .top, spacing: 0) {
                if !hasBackHeader, placement == .insertedHeader {
                    HStack { backControl; Spacer(minLength: 0) }
                        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8)
                        .background(ArcaTheme.bg)
                }
            }
            .overlay(alignment: .topLeading) {
                if !hasBackHeader, placement == .leadingOverlay {
                    backControl.padding(.leading, 16).padding(.top, 14)
                }
            }
    }
}

extension View {
    func macProfileDestination(hasBackHeader: Bool = false,
                               placement: MacProfileBackPlacement = .insertedHeader) -> some View {
        modifier(MacProfileDestinationModifier(hasBackHeader: hasBackHeader, placement: placement))
    }
}
#endif
