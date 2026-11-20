#if os(iOS)
import SwiftUI
import ArcaVoiceKit

/// The first-run shortcut guide on the empty chat.
struct ActionButtonCard: View {
    @AppStorage("arca.actionButtonCard.dismissed") private var dismissed = false
    @AppStorage(ActionButtonSetup.doneKey) private var setupDone = false
    @State private var showGuide = false

    var body: some View {
        VStack {
            if !dismissed, !setupDone {
                HStack(spacing: 8) {
                    Button { showGuide = true } label: {
                        Label(L("동작 버튼에 연결", "Set up the Action Button"), systemImage: "button.programmable")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(ArcaTheme.ink)
                            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .accessibilityIdentifier("action-button-setup")
                    Button { dismissed = true } label: {
                        Image(systemName: "xmark").font(.caption.weight(.semibold))
                            .foregroundStyle(ArcaTheme.faint)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .accessibilityLabel(L("동작 버튼 설정 카드 닫기", "Dismiss Action Button setup"))
                }
                .buttonStyle(.plain)
                .padding(.horizontal, 12)
                .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 14))
                .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(ArcaTheme.line))
            }
        }
        .sheet(isPresented: $showGuide) { ActionButtonSheet() }
    }
}
#endif
