import SwiftUI
import ArcaVoiceKit

/// The one empty state every screen uses: ARCA, a title, one sentence, and at
/// most one thing to do. Three different empty-state styles across five tabs
/// was a large part of why the app read as unfinished.
struct ArcaEmptyState: View {
    let title: String
    var message: String = ""
    var actionTitle: String? = nil
    var actionSymbol: String = "arrow.right"
    var action: (() -> Void)? = nil

    var body: some View {
        VStack(spacing: 14) {
            ArcaMascot.full.image(width: 104)
                .padding(.bottom, 4)
            Text(title)
                .arcaText(.title2)
                .foregroundStyle(ArcaTheme.ink)
                .multilineTextAlignment(.center)
                // Wrap onto a second line rather than ellipsize ("Ask me anythi…").
                .fixedSize(horizontal: false, vertical: true)
            if !message.isEmpty {
            Text(message)
                .arcaText(.sub)
                .foregroundStyle(ArcaTheme.mute)
                .multilineTextAlignment(.center)
                .lineSpacing(3)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 36)
            }
            if let actionTitle, let action {
                Button(action: action) {
                    Label(actionTitle, systemImage: actionSymbol)
                        .font(.system(.subheadline, design: .rounded, weight: .bold))
                        .padding(.horizontal, 18)
                        .padding(.vertical, 11)
                        .background(ArcaTheme.ember, in: Capsule())
                        .foregroundStyle(Color(hex: 0x101113))
                }
                .buttonStyle(.arcaPress)
                .padding(.top, 6)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
