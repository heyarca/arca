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
    @State private var connecting = false
    @State private var cloudNotice: String?

    var body: some View {
        OneJobPage(title: L("ChatGPT 계정을 연결할까요?", "Connect your ChatGPT account?"),
                   sub: L("Arca Cloud나 내 API 키로 대화와 회의 요약을 쓸 수 있어요. 녹음과 기기 받아쓰기는 연결하지 않아도 돼요.",
                          "Use Arca Cloud or your own API key for chat and meeting notes. Recording and on-device transcription don't need a connection."),
                   cta: L("ChatGPT로 연결하기", "Connect ChatGPT"),
                   action: {
                       // TODO(backend): no ChatGPT account-link route exists yet. Until it
                       // does, this opens ARCA's web onboarding, where the link will live.
                       openURL(ArcaCloudAccount.onboardingURL)
                   },
                   secondary: (L("API 키로 연결할게요", "Use an API key instead"), { showKey = true })) {
            VStack(spacing: 14) {
                BrandMark(slug: "openai", tile: .white, glyph: .black, size: 88)
                Button(connecting ? L("연결하는 중", "Connecting") : L("Arca Cloud 설정", "Set up Arca Cloud")) {
                    connecting = true
                    Task {
                        let ready = await CloudModelSetup.authorize()
                        connecting = false
                        cloudNotice = ready
                            ? L("대화와 요약을 쓸 수 있어요.", "Chat and summaries are ready.")
                            : L("연결하지 못했어요. 다시 시도하거나 API 키를 추가해 주세요.", "Couldn't connect. Try again or add an API key.")
                    }
                }
                .buttonStyle(.arcaSecondary)
                .disabled(connecting)
                if let cloudNotice { Text(cloudNotice).foregroundStyle(ArcaTheme.mute) }
            }
        }
        .background { ArcaBackground() }
        .navigationDestination(isPresented: $showKey) { ClaudeKeyView() }
        .navigationTitle(L("AI 계정", "AI account"))
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }
}

struct ClaudeKeyView: View {
    var body: some View {
        APIKeyPage(kind: .anthropic, placeholder: "sk-ant-…",
                   title: L("Claude API 키를 넣어주세요", "Paste your Claude API key"),
                   savedTitle: L("Claude 키를 저장했어요", "Claude key saved"),
                   savedSub: L("이제 요약과 대화에 이 키를 써요.", "Summaries and chat use this key now."),
                   mark: (slug: "claude", tile: Color(hex: 0xD97757)))
    }
}

/// Paste a key. One field, one button; then a done state.
struct APIKeyPage: View {
    let kind: ApiKeyKind
    let placeholder: String
    let title: String
    let savedTitle: String
    let savedSub: String
    var mark: (slug: String, tile: Color)? = nil
    /// Where somebody without a key gets one.
    var create: URL? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var key = ""
    @State private var saved = false
    @State private var failed = false

    private var typedKey: String { key.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        Group {
            if saved {
                OneJobPage(title: savedTitle, sub: savedSub, cta: L("확인", "Done"), action: { dismiss() }) {
                    if let mark { BrandMark(slug: mark.slug, tile: mark.tile, size: 88) }
                }
            } else {
                OneJobPage(title: title,
                           sub: failed ? L("저장하지 못했어요. 다시 눌러주세요.", "Couldn't save. Tap again.")
                                       : L("키는 이 기기의 키체인에만 저장해요.", "The key stays in this device's Keychain."),
                           cta: L("저장하기", "Save"), ctaDisabled: typedKey.isEmpty, action: save,
                           secondary: create.map { url in (L("키 만들러 가기", "Create a key"), { openURL(url) }) }) {
                    VStack(spacing: 28) {
                        if let mark { BrandMark(slug: mark.slug, tile: mark.tile, size: 64) }
                        SecureField(placeholder, text: $key)
                            .font(.system(size: 17, design: .monospaced))
                            .foregroundStyle(ArcaTheme.ink)
                            .padding(.vertical, 12)
                            .overlay(alignment: .bottom) { ArcaTheme.line2.frame(height: 2) }
                    }
                }
            }
        }
        .background { ArcaBackground() }
        .navigationTitle(L("API 키", "API key"))
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { if key.isEmpty { key = KeychainStore.get(kind) ?? "" } }
    }

    private func save() {
        guard !typedKey.isEmpty else { return }
        do {
            try KeychainStore.set(typedKey, for: kind)
            PassRetryScheduler.shared.keysChanged()
            withAnimation { saved = true }
        } catch {
            failed = true
        }
    }
}
