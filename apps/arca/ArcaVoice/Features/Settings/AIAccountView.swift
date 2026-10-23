import SwiftUI
import ArcaVoiceKit

/// 설정 › AI 계정 (design/v5-taste — UNBUILT).
///
/// One screen, one line: summaries and chat run on the user's own AI account;
/// transcription is ARCA's and free. The Claude key uses the same Keychain slot
/// (`.anthropic`) the BYOK section in 고급 설정 already writes.
struct AIAccountView: View {
    @Environment(\.openURL) private var openURL
    @State private var claudeKey = KeychainStore.get(.anthropic) ?? ""
    @State private var saved = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 10) {
                    ArcaHeadline(plain: L("요약과 대화는\n", "Summaries and chat,\n"),
                                 ember: L("내 AI 계정으로.", "on your own AI."), style: .title1)
                    Text(L("회의 요약, 위키, 채팅에 쓰입니다. 하나만 연결해도 됩니다.",
                           "Used for meeting notes, the wiki and chat. One is enough."))
                        .arcaText(.sub).foregroundStyle(ArcaTheme.mute)
                }
                .padding(.horizontal, 8)

                label(L("구독으로 연결", "Connect a subscription"))
                VStack(alignment: .leading, spacing: 14) {
                    provider(title: "ChatGPT", detail: L("쓰고 있는 Plus·Pro 구독으로 연결", "Use your Plus or Pro plan"),
                             mark: Image(systemName: "hexagon"), markBG: .white, markFG: ArcaTheme.pInk,
                             state: L("연결 안 됨", "Not connected"))
                    Button(L("ChatGPT로 연결", "Connect ChatGPT")) {
                        // TODO(backend): no ChatGPT account-link route exists yet. Until it
                        // does, this opens ARCA's web onboarding, where the link will live.
                        openURL(ArcaCloudAccount.onboardingURL)
                    }
                    .buttonStyle(ArcaPrimaryButtonStyle(height: 50))
                }
                .padding(16).arcaCard()

                label(L("API 키로 연결", "Connect with an API key"))
                VStack(alignment: .leading, spacing: 14) {
                    provider(title: L("Claude API 키", "Claude API key"),
                             detail: L("이 기기의 키체인에만 저장됩니다", "Stored only in this device's Keychain"),
                             mark: Image(systemName: "asterisk"), markBG: Color(hex: 0xD97757), markFG: .white,
                             state: claudeKey.isEmpty ? nil : L("저장됨", "Saved"))
                    HStack {
                        SecureField("sk-ant-…", text: $claudeKey)
                            .font(.system(.body, design: .monospaced))
                            .foregroundStyle(ArcaTheme.ink)
                        Button(saved ? L("저장됐어요", "Saved") : L("저장", "Save"), action: save)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(ArcaTheme.o1)
                    }
                    .padding(.horizontal, 14).frame(height: 48)
                    .background(ArcaTheme.bg, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(ArcaTheme.line2))
                }
                .padding(16).arcaCard()

                HStack(alignment: .top, spacing: 12) {
                    Image(systemName: "mic").foregroundStyle(ArcaTheme.o1)
                    VStack(alignment: .leading, spacing: 3) {
                        (Text(L("전사는 ARCA가 합니다. ", "Transcription is on ARCA. ")).foregroundStyle(ArcaTheme.ink)
                         + Text(L("무료.", "Free.")).foregroundStyle(ArcaTheme.ember))
                            .font(.system(size: 15, weight: .semibold))
                        Text(L("녹음 중엔 기기에서, 끝나면 ARCA 클라우드에서 화자를 나눠 마무리합니다. 키가 없어도 됩니다.",
                               "On-device while recording, then ARCA Cloud separates speakers. No key needed."))
                            .arcaText(.sub).foregroundStyle(ArcaTheme.mute)
                    }
                }
                .padding(16)
                .background(ArcaTheme.emberDeep.opacity(0.06), in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
                .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg)
                    .strokeBorder(ArcaTheme.o1.opacity(0.35), style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
                .padding(.top, 24)
            }
            .padding(.horizontal, 16).padding(.top, 16).padding(.bottom, 40)
        }
        .scrollContentBackground(.hidden)
        .background { ArcaBackground(glow: .init(x: 0.9, y: 0.06), intensity: 0.4) }
        .navigationTitle(L("AI 계정", "AI account"))
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }

    private func label(_ text: String) -> some View {
        Text(text).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(ArcaTheme.mute)
            .padding(.horizontal, 4).padding(.top, 28).padding(.bottom, 8)
    }

    private func provider(title: String, detail: String, mark: Image, markBG: Color, markFG: Color, state: String?) -> some View {
        HStack(spacing: 12) {
            mark.font(.system(size: 18, weight: .semibold)).foregroundStyle(markFG)
                .frame(width: 40, height: 40)
                .background(markBG, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            VStack(alignment: .leading, spacing: 1) {
                Text(title).arcaText(.headline).foregroundStyle(ArcaTheme.ink)
                Text(detail).font(.system(size: 13)).foregroundStyle(ArcaTheme.mute)
            }
            Spacer(minLength: 4)
            if let state { Text(state).font(.system(size: 12, weight: .semibold)).foregroundStyle(ArcaTheme.faint) }
        }
    }

    private func save() {
        if claudeKey.isEmpty { KeychainStore.delete(.anthropic) } else { try? KeychainStore.set(claudeKey, for: .anthropic) }
        PassRetryScheduler.shared.keysChanged()
        saved = true
        Task { try? await Task.sleep(for: .seconds(1.5)); saved = false }
    }
}
