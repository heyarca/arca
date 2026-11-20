#if os(iOS)
import SwiftUI
import AVFoundation
import ArcaVoiceKit

/// First-run flow for someone who has never used ARCA and holds no API keys.
///
/// The previous version was written for the personal build — it told the user
/// their keys were "already configured", which is only true on a device the
/// developer set up. Everything here works for a stranger instead: they say
/// what to call them, grant the microphone, and get a trial balance ARCA
/// spends on their behalf. No keys, no account setup, no trip to Settings.
///
/// One message, one button per page (OneJobPage). Each one collects something the app
/// genuinely needs or earns the next tap; none of them is a tour.

struct OnboardingView: View {
    var onDone: () -> Void

    @AppStorage("ownerName") private var ownerName = ""
    @AppStorage("companionName") private var companionName = ""
    @State private var page = 0
    @State private var typedName = ""
    @State private var micAsked = false
    @State private var typedCompanion = ""
    @FocusState private var nameFocused: Bool
    @FocusState private var companionFocused: Bool

    private let pageCount = 8

    #if DEBUG
    /// `-onboardingPage 2` opens straight to that page. Reviewing this flow
    /// otherwise means tapping through it on every rebuild, and the Simulator
    /// window is not reliably scriptable. Debug builds only.
    private static var debugStartPage: Int {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-onboardingPage"),
              i + 1 < args.count, let n = Int(args[i + 1]) else { return 0 }
        return n
    }
    #endif

    var body: some View {
        ZStack {
            ArcaBackground()

            TabView(selection: $page) {
                MeetPage(action: advance).tag(0)
                AccountPage { name in
                    if let name, typedName.isEmpty { typedName = name }
                    advance()
                }.tag(1)
                NamePage(name: $typedName, focused: $nameFocused, action: commitName, skip: advance).tag(2)
                HatchPage(name: $typedCompanion, focused: $companionFocused,
                          action: commitCompanion).tag(3)
                MicPage(asked: micAsked, action: requestMic).tag(4)
                // The beta is the core loop (talk, record, "대신 처리할까요?"),
                // so the Health ask waits for the condition screen itself.
                CalendarPage(action: advance).tag(5)
                ActionButtonPage(action: advance).tag(6)
                CreditPage(action: finish).tag(7)
            }
            .tabViewStyle(.page(indexDisplayMode: .never))
            .padding(.top, 16)

            VStack {
                PageDots(count: pageCount, current: page)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, ArcaSpacing.gutter)
                    .padding(.top, 8)
                Spacer()
            }
        }
        .preferredColorScheme(.dark)
        .onChange(of: page) { _, step in BrainClient.track("onboarding_step_\(step)") }
        .onAppear {
            BrainClient.track("onboarding_step_0")
            typedName = ownerName
            typedCompanion = companionName
            // Start the picker on whatever the account already wears, so
            // re-running onboarding resumes rather than resets.
            #if DEBUG
            if Self.debugStartPage > 0 { page = min(Self.debugStartPage, pageCount - 1) }
            #endif
        }
    }

    private func advance() {
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        withAnimation(.spring(response: 0.45, dampingFraction: 0.85)) {
            page = min(page + 1, pageCount - 1)
        }
    }

    private func commitName() {
        let trimmed = typedName.trimmingCharacters(in: .whitespacesAndNewlines)
        // The name labels this user's turns in every transcript, so an empty
        // one has to fall back to something the notes can actually print.
        ownerName = trimmed.isEmpty ? "나" : trimmed
        if !trimmed.isEmpty {
            // Fire and forget: the profile is a convenience, never a gate. Keeps
            // headline/company/photo the server already holds.
            Task {
                var profile = await ArcaProfileClient.fetch() ?? .init()
                profile.displayName = trimmed
                _ = await ArcaProfileClient.save(profile)
            }
        }
        nameFocused = false
        advance()
    }

    /// Locks in the companion the user just built. Selection is committed here
    /// rather than live on every arrow tap so backing out of the page doesn't
    /// leave a half-chosen creature persisted.
    private func commitCompanion() {
        let trimmed = typedCompanion.trimmingCharacters(in: .whitespacesAndNewlines)
        companionName = trimmed.isEmpty ? "Arca" : trimmed
        companionFocused = false
        advance()
    }

    private func requestMic() {
        micAsked = true
        Task {
            _ = await AVAudioApplication.requestRecordPermission()
            // Advance either way: a denial is recoverable from Settings, and
            // stranding the user on this page is worse than letting them in.
            await MainActor.run { advance() }
        }
    }

    private func finish() {
        TrialCredit.grantIfNeeded()
        BrainClient.track("onboarding_completed")
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        onDone()
    }
}

// MARK: - Page 1 · who ARCA is

private struct MeetPage: View {
    let action: () -> Void
    @State private var arrived = false

    var body: some View {
        OneJobPage(title: L("저는 Arca예요", "I'm Arca"),
                   sub: L("회의와 대화를 녹음하고 정리해요.", "I record your meetings and talks, then write them up."),
                   cta: L("시작하기", "Get started"), action: action) {
            ArcaMascot.full.image(width: 200)
                .scaleEffect(arrived ? 1 : 0.92)
                .onAppear { withAnimation(.spring(duration: 0.6, bounce: 0.35).delay(0.15)) { arrived = true } }
        }
    }
}

// MARK: - Page 2 · an account (optional)

/// Google sign-in, skippable. With it the iPhone and the Mac share one memory
/// and the tester has a name on the metrics; without it everything still works
/// on a per-device account.
private struct AccountPage: View {
    let onDone: (_ googleName: String?) -> Void
    @State private var working = false
    @State private var signedInAs: String?
    @State private var failed = false

    private var sub: String {
        if let signedInAs { return signedInAs }
        if failed { return L("로그인하지 못했어요. 다시 눌러주세요.", "Couldn't sign in. Tap to try again.") }
        return L("아이폰과 맥이 같은 기록을 써요.", "Your iPhone and Mac share one memory.")
    }

    var body: some View {
        OneJobPage(title: signedInAs == nil ? L("계정으로 시작할까요?", "Start with an account?") : L("연결했어요", "You're in"),
                   sub: sub,
                   cta: working ? L("여는 중이에요", "Opening") : L("Google로 계속하기", "Continue with Google"),
                   ctaDisabled: working || signedInAs != nil,
                   action: signIn,
                   secondary: signedInAs == nil ? (L("나중에 할게요", "Not now"), { onDone(nil) }) : nil) {
            // Sign in with Apple, offered as an equal option (App Review 4.8).
            if signedInAs == nil {
                VStack { Spacer(); AppleSignInButton(onDone: appleDone).disabled(working) }
            }
        }
    }

    private func appleDone(_ email: String?) {
        guard let email else { failed = true; return }
        signedInAs = email
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(1))
            onDone(AccountDefaults.string("cloudAccountName"))
        }
    }

    private func signIn() {
        guard !working else { return }
        working = true
        failed = false
        Task { @MainActor in
            let account = await GoogleSignIn.shared.signIn()
            working = false
            if let account {
                signedInAs = account.email
                try? await Task.sleep(for: .seconds(1))
                onDone(account.name)
            } else {
                failed = true
            }
        }
    }
}

// MARK: - Page 3 · what to call you

private struct NamePage: View {
    @Binding var name: String
    var focused: FocusState<Bool>.Binding
    let action: () -> Void
    let skip: () -> Void

    var body: some View {
        OneJobPage(title: L("뭐라고 부를까요?", "What should I call you?"),
                   sub: L("녹음 기록에 이 이름이 나와요.", "This name shows up in your transcripts."),
                   cta: L("다음", "Next"), action: action,
                   secondary: (L("나중에 할게요", "Not now"), skip)) {
            OnboardingField(text: $name, prompt: L("이름", "Name"), focused: focused, onSubmit: action)
        }
    }
}

// MARK: - Page 4 · name your companion

private struct HatchPage: View {
    @Binding var name: String
    var focused: FocusState<Bool>.Binding
    let action: () -> Void

    var body: some View {
        OneJobPage(title: L("제 이름을 지어주세요", "Give me a name"),
                   sub: L("비워두면 Arca라고 불러요.", "Leave it empty and I'm Arca."),
                   cta: L("이 이름으로 할게요", "That's my name"), action: action) {
            VStack(spacing: 24) {
                ArcaMascot.full.image(width: 140)
                OnboardingField(text: $name, prompt: "Arca", focused: focused, onSubmit: action)
            }
        }
    }
}

// MARK: - Page 5 · microphone

private struct MicPage: View {
    let asked: Bool
    let action: () -> Void

    var body: some View {
        OneJobPage(title: L("마이크를 켜주세요", "Turn on the mic"),
                   sub: L("녹음은 누를 때만 시작해요.", "Recording starts only when you tap."),
                   // App Review 5.1.1(iv): the pre-permission button reads
                   // Continue and always leads straight to the system prompt.
                   cta: L("계속", "Continue"), action: action) {
            Image(systemName: "mic.fill")
                .font(.system(size: 64, weight: .regular))
                .foregroundStyle(ArcaTheme.ember)
        }
    }
}

// MARK: - Page 6 · calendar

/// One job: let ARCA keep the dates in your mail. Google Calendar lives in
/// Settings → 연결; here it's the one-tap iPhone calendar.
private struct CalendarPage: View {
    let action: () -> Void
    @State private var asked = false

    var body: some View {
        OneJobPage(title: L("캘린더를 연결해주세요", "Connect your calendar"),
                   sub: L("메일에 온 일정은 묻지 않고 바로 넣어둘게요.", "Dates from your mail go straight in, no questions."),
                   // App Review 5.1.1(iv): Continue, no skip — the system
                   // prompt is where the user says yes or no.
                   cta: L("계속", "Continue"),
                   action: connect) {
            Image(systemName: "calendar.badge.checkmark")
                .font(.system(size: 64, weight: .regular))
                .foregroundStyle(ArcaTheme.ember)
        }
    }

    private func connect() {
        guard !asked else { action(); return }
        asked = true
        Task { @MainActor in
            await CalendarConnection.shared.connectApple()
            action()
        }
    }
}

// MARK: - Page 7 · Action Button

/// Optional. Apple lets no app assign the Action Button itself, so this is the
/// shortest honest path: a looping coach mark, then one tap into Settings.
private struct ActionButtonPage: View {
    let action: () -> Void

    var body: some View {
        OneJobPage(title: L("동작 버튼에 연결할까요?", "Put Arca on the Action Button?"),
                   sub: L("누르고 말하면 앱을 열지 않아도 대답해요. 잠금 화면에서도요.",
                          "Press and talk. Arca answers without opening the app, even locked."),
                   cta: L("설정 열기", "Open Settings"),
                   action: { ActionButtonSetup.openSettings(); UserDefaults.standard.set(true, forKey: "arca.actionButtonCard.dismissed"); action() },
                   secondary: (L("나중에 할게요", "Later"), action)) {
            VStack(spacing: 16) {
                ActionButtonCoach()
                GetShortcutButton()
            }
        }
    }
}

// MARK: - Page 8 · ready

private struct CreditPage: View {
    let action: () -> Void
    @State private var connecting = false
    @State private var failed = false

    var body: some View {
        OneJobPage(title: L("준비됐어요", "You're all set"),
                   sub: failed
                    ? L("Arca Cloud에 연결하지 못했어요. 다시 시도하거나 나중에 설정할 수 있어요.",
                        "Couldn't connect to Arca Cloud. Try again or set it up later.")
                    : L("Arca Cloud를 설정하면 무료 한도 안에서 대화와 회의 요약을 쓸 수 있어요. 설정하지 않아도 녹음과 기기 받아쓰기는 쓸 수 있어요.",
                        "Set up Arca Cloud for chat and meeting notes within the free limits. You can record and transcribe on your device without setting up Cloud."),
                   cta: connecting ? L("연결하는 중", "Connecting") : L("Arca Cloud 설정", "Set up Arca Cloud"),
                   ctaDisabled: connecting, action: connect,
                   secondary: connecting ? nil : (L("나중에 설정", "Set up later"), action)) {
            ArcaMascot.full.image(width: 180)
        }
    }

    private func connect() {
        connecting = true
        Task {
            let connected = await CloudModelSetup.authorize()
            connecting = false
            failed = !connected
            if connected { action() }
        }
    }
}

private struct OnboardingField: View {
    @Binding var text: String
    let prompt: String
    var focused: FocusState<Bool>.Binding
    let onSubmit: () -> Void

    var body: some View {
        TextField("", text: $text, prompt: Text(prompt).foregroundStyle(ArcaTheme.faint))
            .focused(focused)
            .font(.system(size: 22, weight: .semibold))
            .foregroundStyle(ArcaTheme.ink)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            // Without this iOS reads the field as a contact-name field and
            // floats an AutoFill chip over the subtitle above it.
            .textContentType(.none)
            .submitLabel(.done)
            .onSubmit(onSubmit)
            .padding(.vertical, 12)
            .overlay(alignment: .bottom) {
                Rectangle().fill(focused.wrappedValue ? ArcaTheme.ember : ArcaTheme.line2).frame(height: 2)
            }
    }
}

private struct PageDots: View {
    let count: Int
    let current: Int

    var body: some View {
        HStack(spacing: 8) {
            ForEach(0..<count, id: \.self) { i in
                Capsule()
                    .fill(i == current ? ArcaTheme.ember : Color.white.opacity(0.25))
                    .frame(width: i == current ? 22 : 7, height: 7)
            }
        }
        .animation(.spring(response: 0.4, dampingFraction: 0.8), value: current)
    }
}

#Preview {
    OnboardingView(onDone: {})
}
#endif
