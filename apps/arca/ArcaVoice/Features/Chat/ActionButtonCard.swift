#if os(iOS)
import AppIntents
import SwiftUI

/// "동작 버튼에 연결" — one card above the chat. The "Arca에게 말하기" shortcut
/// is registered by `ArcaShortcuts` on install with no user action; Apple has
/// no API to assign the Action Button itself, so this is the shortest way
/// there: a two-step guide, a jump to Settings, and the Shortcuts link.
struct ActionButtonCard: View {
    @AppStorage("arca.actionButtonCard.dismissed") private var dismissed = false
    @State private var showGuide = false
    @State private var siriTip = true

    var body: some View {
        VStack(spacing: 8) {
            if !dismissed {
                HStack(spacing: 12) {
                    Image(systemName: "button.programmable")
                        .font(.title3)
                        .foregroundStyle(ArcaTheme.ember)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("동작 버튼에 연결")
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(ArcaTheme.ink)
                        Text("누르고 말하면 앱을 열지 않아도 Arca가 대답해요")
                            .font(.caption)
                            .foregroundStyle(ArcaTheme.mute)
                    }
                    Spacer(minLength: 4)
                    Button("연결") { showGuide = true }
                        .buttonStyle(.borderedProminent)
                        .tint(ArcaTheme.emberDeep)
                        .controlSize(.small)
                    Button {
                        dismissed = true
                    } label: {
                        Image(systemName: "xmark").font(.caption.weight(.semibold))
                    }
                    .foregroundStyle(ArcaTheme.faint)
                    .accessibilityLabel("닫기")
                }
                .padding(12)
                .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            }
            SiriTipView(intent: AskArcaIntent(), isVisible: $siriTip)
                .siriTipViewStyle(.dark)
        }
        .sheet(isPresented: $showGuide) { ActionButtonSheet(onDone: { dismissed = true }) }
    }
}
#endif
