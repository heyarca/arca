import SwiftUI
import ArcaVoiceKit

/// 설정 › AI 계정 — one decision per screen (Toss: one page, one job).
///
/// 1. This screen: connect ChatGPT. One message, one button.
/// 2. `ClaudeKeyView`: paste a Claude API key, its own screen.
/// 3. `ClaudeKeyView` turns into its done state after saving.
/// Transcription is ARCA's and free, so it needs no screen — one sub line says so.
/// The Claude key uses the same Keychain slot (`.anthropic`) the BYOK section
/// in 고급 설정 already writes.
struct AIAccountView: View {
    @Environment(\.openURL) private var openURL
    @State private var showKey = false

    var body: some View {
        OneJobPage(title: L("ChatGPT 계정을 연결할까요?", "Connect your ChatGPT account?"),
                   sub: L("회의 요약과 대화에 써요. 녹음 받아쓰기는 ARCA가 무료로 해요.",
                          "Used for meeting notes and chat. ARCA transcribes for free."),
                   cta: L("ChatGPT로 연결하기", "Connect ChatGPT"),
                   action: {
                       // TODO(backend): no ChatGPT account-link route exists yet. Until it
                       // does, this opens ARCA's web onboarding, where the link will live.
                       openURL(ArcaCloudAccount.onboardingURL)
                   },
                   secondary: (L("API 키로 연결할게요", "Use an API key instead"), { showKey = true })) {
            BrandMark(slug: "openai", tile: .white, glyph: .black, size: 88)
        }
        .background { ArcaBackground(glow: .init(x: 0.9, y: 0.06), intensity: 0.4) }
        .navigationDestination(isPresented: $showKey) { ClaudeKeyView() }
        .navigationTitle(L("AI 계정", "AI account"))
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }
}

/// Paste a Claude key. One field, one button; then a done state.
struct ClaudeKeyView: View {
    @Environment(\.dismiss) private var dismiss
    @State private var claudeKey = KeychainStore.get(.anthropic) ?? ""
    @State private var saved = false
    @State private var failed = false

    var body: some View {
        Group {
            if saved {
                OneJobPage(title: L("Claude 키를 저장했어요", "Claude key saved"),
                           sub: L("이제 요약과 대화에 이 키를 써요.", "Summaries and chat use this key now."),
                           cta: L("확인", "Done"), action: { dismiss() }) {
                    BrandMark(slug: "claude", tile: Color(hex: 0xD97757), size: 88)
                }
            } else {
                OneJobPage(title: L("Claude API 키를 넣어주세요", "Paste your Claude API key"),
                           sub: failed ? L("저장하지 못했어요. 다시 눌러주세요.", "Couldn't save. Tap again.")
                                       : L("키는 이 기기의 키체인에만 저장해요.", "The key stays in this device's Keychain."),
                           cta: L("저장하기", "Save"),
                           ctaDisabled: claudeKey.trimmingCharacters(in: .whitespaces).isEmpty,
                           action: save) {
                    VStack(spacing: 28) {
                        BrandMark(slug: "claude", tile: Color(hex: 0xD97757), size: 64)
                        SecureField("sk-ant-…", text: $claudeKey)
                            .font(.system(size: 17, design: .monospaced))
                            .foregroundStyle(ArcaTheme.ink)
                            .padding(.vertical, 12)
                            .overlay(alignment: .bottom) { ArcaTheme.line2.frame(height: 2) }
                    }
                }
            }
        }
        .background { ArcaBackground(glow: .init(x: 0.9, y: 0.06), intensity: 0.4) }
        .navigationTitle(L("API 키", "API key"))
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }

    private func save() {
        let key = claudeKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty else { return }
        do {
            try KeychainStore.set(key, for: .anthropic)
            PassRetryScheduler.shared.keysChanged()
            withAnimation { saved = true }
        } catch {
            failed = true
        }
    }
}
