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
        .sheet(isPresented: $showGuide) { ActionButtonGuide(onDone: { dismissed = true }) }
    }
}

/// The two-step overlay: where to tap in Settings, then a button that goes there.
private struct ActionButtonGuide: View {
    var onDone: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text("동작 버튼으로 Arca 부르기")
                .font(.title3.weight(.bold))
                .foregroundStyle(ArcaTheme.ink)
            step(1, "설정 앱에서 ‘동작 버튼’을 열고 ‘단축어’로 넘겨요")
            step(2, "‘단축어 선택’ › ARCA › ‘Arca에게 말하기’를 골라요")
            Text("이제 버튼을 누르고 말하면 잠금 화면에서도 Arca가 바로 대답해요. 오래 걸리는 일은 맡겨 두고 끝나면 알려줘요.")
                .font(.footnote)
                .foregroundStyle(ArcaTheme.mute)
            Button {
                if let url = URL(string: UIApplication.openSettingsURLString) {
                    UIApplication.shared.open(url)
                }
                onDone()
                dismiss()
            } label: {
                Text("설정 열기").frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .tint(ArcaTheme.emberDeep)
            .controlSize(.large)
            ShortcutsLink()
                .shortcutsLinkStyle(.dark)
                .frame(maxWidth: .infinity)
        }
        .padding(24)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(ArcaTheme.bg)
        .presentationDetents([.medium])
    }

    private func step(_ n: Int, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text("\(n)")
                .font(.subheadline.weight(.bold).monospacedDigit())
                .foregroundStyle(ArcaTheme.bg)
                .frame(width: 24, height: 24)
                .background(ArcaTheme.ember, in: Circle())
            Text(text)
                .font(.body)
                .foregroundStyle(ArcaTheme.ink)
        }
    }
}
#endif
