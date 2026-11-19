#if os(macOS)
import AppKit
import AVFoundation
import CoreGraphics
import SwiftUI
import ArcaVoiceKit

/// The Mac first run: a companion is delivered, hatched, named, and woken up.
///
/// Built like a creature-collector's first hour rather than a settings wizard —
/// three quick answers shape the roll, the egg cracks, a rarity banner drops,
/// and every permission is framed as one of the companion's abilities waking
/// up. The generator is deterministic (`CompanionGenesis`), so "다시 뽑기" is a
/// real re-roll and the result is reproducible from what we persist.
struct HatchOnboardingView: View {
    enum Scene: Equatable { case arrival, interview, hatch, reveal, naming, powers, connect, done }
    enum HatchPhase: Equatable { case compress, crack, burst }

    var onFinish: () -> Void

    @State private var scene: Scene = .arrival
    @State private var question = 0
    @State private var pace: CompanionGenesis.Pace?
    @State private var tone: CompanionGenesis.Tone?
    @State private var focus: CompanionGenesis.Focus?
    @State private var salt = 0
    @State private var rerollsLeft = 3
    @State private var spec: CompanionGenesis.Spec?
    @State private var hatchPhase: HatchPhase = .compress
    @State private var companionName = ""
    @State private var ownerName = ""
    @State private var xp = 0
    @State private var confettiStart: Date?
    @State private var restored = false

    private let night = ArcaTheme.bg

    private var profile: CompanionGenesis.Profile {
        CompanionGenesis.Profile(pace: pace ?? .steady, tone: tone ?? .warm, focus: focus ?? .meetings)
    }
    private var skin: ArcaSkin {
        ArcaSkins.all.first { $0.id == spec?.skinId } ?? ArcaSkins.all[0]
    }
    private var rarityTint: Color {
        Color(hex: spec?.rarity.tintHex ?? CompanionGenesis.Rarity.common.tintHex)
    }

    var body: some View {
        ZStack {
            NightStage(accent: scene == .arrival || scene == .interview ? ArcaFace.ember : skin.mid)
            switch scene {
            case .arrival: arrival(accounts: AccountSwitcher.all.filter { $0.id != AccountSwitcher.current.id })
            case .interview: interview
            case .hatch: hatch
            case .reveal: reveal
            case .naming: naming
            case .powers: powers
            case .connect: connect
            case .done: done(onStart: finish)
            }
            if let confettiStart {
                ConfettiBurst(start: confettiStart, tint: skin.mid, secondary: rarityTint)
                    .allowsHitTesting(false)
            }
        }
        .foregroundStyle(ArcaTheme.ink)
        .frame(minWidth: 900, minHeight: 640)
        .background(night.ignoresSafeArea())
        .overlay(alignment: .topTrailing) {
            if scene != .done {
                Button(L("건너뛰기", "Skip")) { skipAll() }
                    .buttonStyle(MacSettingsButtonStyle())
                    .padding(18)
            }
        }
        .animation(.spring(duration: 0.55, bounce: 0.18), value: scene)
        .onAppear(perform: restoreProgress)
        .onChange(of: scene) { _, _ in saveProgress() }
        .onChange(of: companionName) { _, _ in saveProgress() }
        .onChange(of: ownerName) { _, _ in saveProgress() }
        .onChange(of: xp) { _, _ in saveProgress() }
    }

    // MARK: - Progress (survives the "Quit & Reopen" that Screen Recording asks for)

    /// Everything needed to land back on the same step after a relaunch. Kept
    /// per account next to the finished companion, deleted on finish.
    private struct Progress: Codable {
        var scene: String
        var pace: CompanionGenesis.Pace?
        var tone: CompanionGenesis.Tone?
        var focus: CompanionGenesis.Focus?
        var salt: Int
        var rerollsLeft: Int
        var companionName: String
        var ownerName: String
        var xp: Int
    }
    private static let progressKey = "hatchProgress"

    private func saveProgress() {
        guard restored, scene != .done else { return }
        let progress = Progress(scene: sceneName(scene), pace: pace, tone: tone, focus: focus, salt: salt,
                                rerollsLeft: rerollsLeft, companionName: companionName, ownerName: ownerName, xp: xp)
        if let data = try? JSONEncoder().encode(progress), let raw = String(data: data, encoding: .utf8) {
            AccountDefaults.set(raw, for: Self.progressKey)
        }
    }

    private func restoreProgress() {
        defer { restored = true }
        let storedOwner = UserDefaults.standard.string(forKey: "ownerName") ?? ""
        if storedOwner != "Me" { ownerName = storedOwner }
        guard let raw = AccountDefaults.string(Self.progressKey), let data = raw.data(using: .utf8),
              let progress = try? JSONDecoder().decode(Progress.self, from: data) else { return }
        pace = progress.pace; tone = progress.tone; focus = progress.focus
        salt = progress.salt; rerollsLeft = progress.rerollsLeft
        companionName = progress.companionName
        if !progress.ownerName.isEmpty { ownerName = progress.ownerName }
        xp = 0 // abilities re-check themselves on appear and re-award as they wake
        if pace != nil, tone != nil, focus != nil {
            spec = CompanionGenesis.generate(profile: profile, salt: salt)
        }
        switch progress.scene {
        case "arrival": scene = .arrival
        case "interview":
            question = pace == nil ? 0 : (tone == nil ? 1 : 2)
            scene = .interview
        case "hatch", "reveal": scene = spec == nil ? .interview : .reveal
        case "naming": scene = spec == nil ? .interview : .naming
        case "powers": scene = spec == nil ? .interview : .powers
        case "connect": scene = spec == nil ? .interview : .connect
        default: scene = .arrival
        }
    }

    private func sceneName(_ scene: Scene) -> String {
        switch scene {
        case .arrival: return "arrival"
        case .interview: return "interview"
        case .hatch: return "hatch"
        case .reveal: return "reveal"
        case .naming: return "naming"
        case .powers: return "powers"
        case .connect: return "connect"
        case .done: return "done"
        }
    }

    // MARK: - Arrival

    private func arrival(accounts: [ArcaAccount]) -> some View {
        VStack(spacing: 28) {
            Spacer()
            Text(L("배송 완료", "DELIVERED"))
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .tracking(3)
                .foregroundStyle(ArcaFace.ember)
            Text(L("컴패니언이 도착했어요", "Your companion has arrived"))
                .arcaTypography(size: 26, lineHeight: 32, weight: .bold)
                .multilineTextAlignment(.center)
            Text(L("아직 자고 있어요. 깨우기 전에 세 가지만 골라주세요.",
                   "It's still asleep. Pick three things before you wake it."))
                .arcaTypography(size: 15, lineHeight: 20)
                .foregroundStyle(ArcaTheme.dim)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 520)
            CoreEggView(phase: nil, tint: ArcaFace.ember)
                .frame(width: 170, height: 210)
                .padding(.vertical, 8)
            Button {
                scene = .interview
            } label: {
                Text(L("상자 열기", "Open the box"))
                    .padding(.horizontal, 14)
            }
            .buttonStyle(MacActionDialogButtonStyle(prominent: true))
            .keyboardShortcut(.defaultAction)

            // Coming back after a logout: the other accounts are one pick away.
            if !accounts.isEmpty {
                Menu {
                    ForEach(accounts) { account in
                        Button(account.displayName) { AccountSwitcher.logIn(to: account) }
                    }
                } label: {
                    Text(L("다른 계정으로 로그인하기", "Log in to another account"))
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.dim)
                }
                .menuStyle(.borderlessButton)
                .arcaInteractiveCursor()
                .fixedSize()
            }
            Spacer()
        }
        .transition(.opacity.combined(with: .scale(scale: 0.98)))
    }

    // MARK: - Interview

    private var interview: some View {
        VStack(spacing: 26) {
            Spacer()
            StepDots(count: 3, index: question)
            Group {
                switch question {
                case 0:
                    questionBlock(L("일을 어떻게 처리하는 편이에요?", "How do you like work handled?")) {
                        ForEach(CompanionGenesis.Pace.allCases, id: \.self) { option in
                            ChoiceChip(title: option.label, symbol: option.symbol, selected: pace == option) {
                                pace = option; saveProgress(); advance()
                            }
                        }
                    }
                case 1:
                    questionBlock(L("어떻게 말해줬으면 해요?", "How should it talk to you?")) {
                        ForEach(CompanionGenesis.Tone.allCases, id: \.self) { option in
                            ChoiceChip(title: option.label, subtitle: option.sample, symbol: "quote.bubble",
                                       selected: tone == option) {
                                tone = option; saveProgress(); advance()
                            }
                        }
                    }
                default:
                    questionBlock(L("가장 먼저 무엇을 맡길까요?", "What should it handle first?")) {
                        ForEach(CompanionGenesis.Focus.allCases, id: \.self) { option in
                            ChoiceChip(title: option.label, symbol: option.symbol, selected: focus == option) {
                                focus = option; saveProgress(); advance()
                            }
                        }
                    }
                }
            }
            .id(question)
            .transition(.asymmetric(insertion: .move(edge: .trailing).combined(with: .opacity),
                                    removal: .move(edge: .leading).combined(with: .opacity)))
            Spacer()
        }
        .animation(.spring(duration: 0.45, bounce: 0.15), value: question)
    }

    private func questionBlock<Options: View>(_ title: String, @ViewBuilder options: () -> Options) -> some View {
        VStack(spacing: 20) {
            Text(title)
                .arcaTypography(size: 26, lineHeight: 32, weight: .bold)
                .multilineTextAlignment(.center)
            VStack(spacing: 10) { options() }
                .frame(maxWidth: 520)
        }
    }

    private func advance() {
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(380))
            if question < 2 {
                question += 1
            } else {
                startHatch(fast: false)
            }
        }
    }

    // MARK: - Hatch

    private func startHatch(fast: Bool) {
        spec = CompanionGenesis.generate(profile: profile, salt: salt)
        hatchPhase = .compress
        scene = .hatch
        let scale = fast ? 0.55 : 1.0
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(Int(1300 * scale)))
            withAnimation(.linear(duration: 0.08)) { hatchPhase = .crack }
            try? await Task.sleep(for: .milliseconds(Int(1400 * scale)))
            withAnimation(.easeIn(duration: 0.25)) { hatchPhase = .burst }
            try? await Task.sleep(for: .milliseconds(420))
            scene = .reveal
            if spec?.rarity == .legendary || spec?.rarity == .epic { confettiStart = .now }
        }
    }

    private var hatch: some View {
        VStack(spacing: 30) {
            Spacer()
            CoreEggView(phase: hatchPhase, tint: skin.mid)
                .frame(width: 190, height: 235)
            Text(hatchPhase == .compress
                 ? L("상자가 움직여요", "The box is moving")
                 : L("깨어나고 있어요", "It's waking up"))
                .arcaTypography(size: 17, lineHeight: 22, weight: .medium)
                .foregroundStyle(ArcaTheme.dim)
                .contentTransition(.opacity)
            Spacer()
        }
        .transition(.opacity)
    }

    // MARK: - Reveal

    private var reveal: some View {
        VStack(spacing: 18) {
            Spacer(minLength: 20)
            ZStack {
                if spec?.rarity == .legendary {
                    LegendaryRing(tint: rarityTint).frame(width: 300, height: 300)
                }
                Circle().fill(skin.mid.opacity(0.14)).frame(width: 260, height: 260)
                ArcaFace(mood: .happy, size: 190, skinOverride: skin, interactive: true)
            }
            .frame(height: 300)
            .transition(.scale(scale: 0.6).combined(with: .opacity))

            RarityBanner(rarity: spec?.rarity ?? .common, tint: rarityTint)
            Text(spec?.archetype ?? "")
                .arcaTypography(size: 26, lineHeight: 32, weight: .bold)
            HStack(spacing: 8) {
                ForEach(spec?.traits ?? [], id: \.self) { TraitChip(text: $0, tint: skin.mid) }
            }
            Text("\(skin.name) · \(skin.flavor)")
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.dim)

            HStack(spacing: 12) {
                Button {
                    guard rerollsLeft > 0 else { return }
                    rerollsLeft -= 1
                    salt += 1
                    confettiStart = nil
                    startHatch(fast: true)
                } label: {
                    Label(L("다시 뽑기 \(rerollsLeft)/3", "Re-roll \(rerollsLeft)/3"), systemImage: "dice.fill")
                        .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                        .padding(.horizontal, 18).padding(.vertical, 11)
                        .background(ArcaTheme.surface2, in: Capsule())
                        .foregroundStyle(rerollsLeft > 0 ? ArcaTheme.ink : ArcaTheme.mute)
                }
                .buttonStyle(.arcaPress)
                .disabled(rerollsLeft == 0)

                Button {
                    companionName = spec?.nameCandidates.first ?? ""
                    scene = .naming
                } label: {
                    Text(L("이 아이로 할게요", "Pick this one"))
                        .padding(.horizontal, 10)
                }
                .buttonStyle(MacActionDialogButtonStyle(prominent: true))
                .keyboardShortcut(.defaultAction)
            }
            .padding(.top, 6)
            Spacer(minLength: 20)
        }
        .transition(.opacity)
    }

    // MARK: - Naming

    private var naming: some View {
        VStack(spacing: 22) {
            Spacer()
            ArcaFace(mood: companionName.isEmpty ? .idle : .happy, size: 120, skinOverride: skin)
            Text(L("이름을 지어주세요", "Give it a name"))
                .arcaTypography(size: 26, lineHeight: 32, weight: .bold)
            HStack(spacing: 8) {
                ForEach(spec?.nameCandidates ?? [], id: \.self) { candidate in
                    Button {
                        withAnimation(.spring(duration: 0.3, bounce: 0.4)) { companionName = candidate }
                    } label: {
                        Text(candidate)
                            .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                            .padding(.horizontal, 14).padding(.vertical, 7)
                            .background(companionName == candidate ? AnyShapeStyle(skin.mid) : AnyShapeStyle(ArcaTheme.surface2),
                                        in: Capsule())
                    }
                    .buttonStyle(.arcaPress)
                }
            }
            TextField(L("직접 지어도 돼요", "Or type your own"), text: $companionName)
                .macSettingsField(L("직접 지어도 돼요", "Or type your own"))
                .multilineTextAlignment(.center)
                .frame(maxWidth: 360)

            VStack(spacing: 6) {
                Text(L("내 이름", "Your name"))
                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                    .foregroundStyle(ArcaTheme.dim)
                TextField(L("이름을 입력해주세요", "Enter your name"), text: $ownerName)
                    .macSettingsField(L("이름을 입력해주세요", "Enter your name"))
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 260)
            }

            if !companionName.trimmingCharacters(in: .whitespaces).isEmpty {
                Text("“\(CompanionGenesis.greeting(tone: profile.tone, ownerName: ownerName, companionName: companionName.trimmingCharacters(in: .whitespaces)))”")
                    .arcaTypography(size: 15, lineHeight: 20)
                    .italic()
                    .foregroundStyle(ArcaTheme.dim)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 520)
                    .transition(.opacity)
            }

            Button {
                scene = .powers
            } label: {
                Text(L("이름 정하기", "Save name"))
                    .padding(.horizontal, 12)
            }
            .buttonStyle(MacActionDialogButtonStyle(prominent: true))
            .disabled(companionName.trimmingCharacters(in: .whitespaces).isEmpty)
            .keyboardShortcut(.defaultAction)
            Spacer()
        }
        .animation(.spring(duration: 0.3), value: companionName.isEmpty)
        .transition(.opacity)
    }

    // MARK: - Powers

    private var powers: some View {
        OnboardingPowersStage(companionName: companionName, skin: skin, xp: xp,
                              onNext: { scene = .connect }) {
            PowerCard(power: .brain, tint: skin.mid, onUnlocked: gainXP)
            PowerCard(power: .ears, tint: skin.mid, onUnlocked: gainXP)
            PowerCard(power: .eyes, tint: skin.mid, onUnlocked: gainXP)
            PowerCard(power: .wiki, tint: skin.mid, onUnlocked: gainXP)
        }
    }

    private func gainXP() {
        withAnimation(.spring(duration: 0.5, bounce: 0.4)) { xp += 1 }
    }

    // MARK: - Connect

    private var connect: some View {
        ConnectorQuickConnect(companionName: companionName, tint: skin.mid) {
            scene = .done
            confettiStart = .now
        }
        .transition(.opacity)
    }

    // MARK: - Done

    private func done(onStart: @escaping () -> Void) -> some View {
        VStack(spacing: 20) {
            Spacer()
            ArcaFace(mood: .happy, size: 170, skinOverride: skin, interactive: true)
            Text(CompanionGenesis.greeting(tone: profile.tone, ownerName: ownerName,
                                           companionName: companionName.trimmingCharacters(in: .whitespaces)))
                .arcaTypography(size: 22, lineHeight: 28, weight: .semibold)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 560)

            VStack(alignment: .leading, spacing: 6) {
                Text(L("첫 퀘스트", "FIRST QUEST"))
                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold).tracking(2)
                    .foregroundStyle(skin.mid)
                Label(firstQuest, systemImage: profile.focus.symbol)
                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
            }
            .padding(16)
            .frame(maxWidth: 420, alignment: .leading)
            .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 26))
            .overlay(RoundedRectangle(cornerRadius: 26).strokeBorder(skin.mid.opacity(0.4)))

            Button(action: onStart) {
                Text(L("\(companionName)과 시작하기", "Start with \(companionName)"))
                    .padding(.horizontal, 14)
            }
            .buttonStyle(MacActionDialogButtonStyle(prominent: true))
            .keyboardShortcut(.defaultAction)
            Spacer()
        }
        .transition(.opacity.combined(with: .scale(scale: 0.96)))
    }

    private var firstQuest: String {
        switch profile.focus {
        case .meetings: return L("첫 회의를 녹음하면 끝날 때 요약이 와요", "Record your first meeting. A summary arrives when it ends.")
        case .flow: return L("노치에서 ZONE을 켜고 30분 집중해요", "Turn on ZONE from the notch and focus for 30 minutes")
        case .memory: return L("\(companionName)에게 당신에 대해 세 가지 말해주세요", "Tell \(companionName) three things about yourself")
        case .day: return L("하루 기록을 켜두면 저녁 9시에 리포트가 와요", "Keep the day log on to get a report at 9 PM")
        }
    }

    // MARK: - Finish

    private func skipAll() {
        if spec == nil { spec = CompanionGenesis.generate(profile: profile, salt: salt) }
        if companionName.isEmpty { companionName = spec?.nameCandidates.first ?? "Arca" }
        scene = .done
    }

    private func finish() {
        guard let spec else { onFinish(); return }
        let trimmedOwner = ownerName.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedOwner.isEmpty { AccountDefaults.set(trimmedOwner, for: "ownerName") }
        HatchedCompanion(
            name: companionName.trimmingCharacters(in: .whitespaces),
            archetype: spec.archetype, traits: spec.traits, rarity: spec.rarity,
            skinId: spec.skinId, seed: spec.seed, profile: profile, hatchedAt: .now
        ).save()
        ArcaSkins.select(skin)
        AccountDefaults.set(nil, for: Self.progressKey)
        AccountDefaults.set(true, for: MacOnboarding.onboardedKey)
        onFinish()
    }
}

// MARK: - Powers

enum CompanionPower: CaseIterable {
    case brain, ears, eyes, wiki

    var title: String {
        switch self {
        case .brain: return L("Brain: 기억을 엮어요", "Brain: connects your memory")
        case .ears: return L("귀: 회의를 듣고 정리해요", "Ears: listens to meetings and writes them up")
        case .eyes: return L("눈: 하루의 흐름을 기억해요", "Eyes: remembers how your day went")
        case .wiki: return L("위키: 나에 대한 책을 써요", "Wiki: writes a book about you")
        }
    }
    var blurb: String {
        switch self {
        case .brain: return L("회의, 대화, 연결된 앱에서 배운 것을 하나의 기억으로 엮어요. 가장 먼저 켜는 능력이에요.",
                              "Connects what it learns from meetings, chats, and apps into one memory. Turn this on first.")
        case .ears: return L("누가 말했는지 가려내요. 요약, 결정, 할 일로 정리해요.",
                             "Tells speakers apart. Writes up the summary, decisions, and to-dos.")
        case .eyes: return L("5분마다 화면을 보고 하루의 흐름을 기억해요. 저녁에 하루 리포트가 와요.",
                             "Checks the screen every 5 minutes to remember your day. A report arrives in the evening.")
        case .wiki: return L("Brain이 자라면 위키도 자라요. 따로 할 일은 없어요.",
                             "Grows as Brain grows. Nothing to set up.")
        }
    }
    var symbol: String {
        switch self {
        case .brain: return "brain.head.profile"
        case .ears: return "waveform"
        case .eyes: return "eye.fill"
        case .wiki: return "book.closed.fill"
        }
    }
}

struct OnboardingPowersStage<Cards: View>: View {
    let companionName: String
    let skin: ArcaSkin
    let xp: Int
    let onNext: () -> Void
    @ViewBuilder let cards: () -> Cards

    var body: some View {
        VStack(spacing: 18) {
            HStack(spacing: 14) {
                ArcaFace(mood: xp >= 4 ? .happy : .thinking, size: 64, halo: false, skinOverride: skin)
                VStack(alignment: .leading, spacing: 4) {
                    Text(L("\(companionName)의 능력을 켜주세요", "Turn on \(companionName)'s abilities"))
                        .arcaTypography(size: 22, lineHeight: 28, weight: .semibold)
                    LevelBar(xp: xp, max: 4, tint: skin.mid)
                }
            }
            .frame(maxWidth: 720, alignment: .leading)
            .padding(.top, 28)

            ScrollView {
                VStack(spacing: 12, content: cards)
                .frame(maxWidth: 720)
                .padding(.vertical, 4)
            }

            Button(action: onNext) {
                Text(xp >= 4 ? L("다음", "Next") : L("나머지는 나중에", "The rest later"))
                    .padding(.horizontal, 12)
            }
            .buttonStyle(MacActionDialogButtonStyle(prominent: true))
            .keyboardShortcut(.defaultAction)
            .padding(.bottom, 24)
        }
        .padding(.horizontal, 24)
        .transition(.opacity)
    }

}

private struct PowerCard: View {
    typealias Status = OnboardingPowerCard.Status

    let power: CompanionPower
    let tint: Color
    let onUnlocked: () -> Void

    @State private var status: Status = .locked
    @State private var anthropicKey = ""
    @State private var openAIKey = ""
    @State private var coach = MacPermissionCoach.shared
    @State private var cloudSetupFailed = false

    var body: some View {
        OnboardingPowerCard(power: power, tint: tint, status: status,
                            needsAnthropicKey: power == .brain && status != .awake && ArcaCloud.anthropicKey == nil,
                            needsOpenAIKey: power == .ears && KeychainStore.get(.openAI) == nil,
                            cloudSetupFailed: cloudSetupFailed,
                            anthropicKey: $anthropicKey, openAIKey: $openAIKey,
                            onTap: tap, onSaveOpenAI: saveOpenAI)
        .onAppear(perform: autoWake)
        .onChange(of: coach.grantedJustNow) { _, granted in
            if power == .eyes, granted == .screenRecording { wake() }
        }
    }

    private func autoWake() {
        switch power {
        case .brain where ArcaCloud.anthropicKey != nil: wake()
        case .ears where MicrophonePermission.isGranted: saveOpenAI(); wake()
        case .eyes where MacPermission.screenRecording.isGranted: enableDayLog(); wake()
        case .wiki: wake()
        default: break
        }
    }

    private func tap() {
        switch power {
        case .brain:
            let key = anthropicKey.trimmingCharacters(in: .whitespacesAndNewlines)
            cloudSetupFailed = false
            if key.isEmpty {
                status = .waking
                Task {
                    if await CloudModelSetup.authorize() {
                        wake()
                    } else {
                        cloudSetupFailed = true
                        status = .locked
                    }
                }
                return
            }
            if key.hasPrefix("sk-ant") {
                try? KeychainStore.set(key, for: .anthropic)
            } else if ArcaCloud.setInviteToken(key) == nil {
                status = .needsSettings
                return
            }
            wake()
        case .ears:
            saveOpenAI()
            status = .waking
            AVCaptureDevice.requestAccess(for: .audio) { granted in
                Task { @MainActor in
                    if granted { wake() } else { status = .needsSettings; coach.begin(.microphone) }
                }
            }
        case .eyes:
            enableDayLog()
            if status == .needsSettings {
                coach.begin(.screenRecording)
                return
            }
            status = .waking
            if CGRequestScreenCaptureAccess() {
                wake()
            } else {
                status = .needsSettings
                Task { @MainActor in
                    for _ in 0..<90 {
                        try? await Task.sleep(for: .seconds(1))
                        if MacPermission.screenRecording.isGranted { wake(); return }
                    }
                }
            }
        case .wiki:
            wake()
        }
    }

    private func saveOpenAI() {
        let key = openAIKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty else { return }
        try? KeychainStore.set(key, for: .openAI)
        openAIKey = ""
    }

    private func enableDayLog() {
        UserDefaults.standard.set(true, forKey: "dayTrackerEnabled")
    }

    private func wake() {
        guard status != .awake else { return }
        status = .awake
        onUnlocked()
    }
}

struct OnboardingPowerCard: View {
    enum Status: Equatable { case locked, waking, awake, needsSettings }

    let power: CompanionPower
    let tint: Color
    let status: Status
    let needsAnthropicKey: Bool
    let needsOpenAIKey: Bool
    var cloudSetupFailed = false
    @Binding var anthropicKey: String
    @Binding var openAIKey: String
    let onTap: () -> Void
    let onSaveOpenAI: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            ZStack {
                Circle().fill(status == .awake ? tint.opacity(0.25) : ArcaTheme.surface2)
                    .frame(width: 46, height: 46)
                Image(systemName: status == .awake ? "checkmark" : power.symbol)
                    .font(.system(size: 18, weight: .bold))
                    .foregroundStyle(status == .awake ? tint : ArcaTheme.dim)
                    .contentTransition(.symbolEffect(.replace))
            }
            VStack(alignment: .leading, spacing: 6) {
                Text(power.title).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                Text(power.blurb).arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
                extras
                actionButton.padding(.top, 6)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(16)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
        .overlay {
            if status == .awake {
                RoundedRectangle(cornerRadius: 26).strokeBorder(tint.opacity(0.6), lineWidth: 1.5)
                    .shadow(color: tint.opacity(0.4), radius: 8)
            }
        }
        .animation(.spring(duration: 0.4, bounce: 0.3), value: status)
    }

    @ViewBuilder
    private var extras: some View {
        switch power {
        case .brain where status != .awake && needsAnthropicKey:
            VStack(alignment: .leading, spacing: 4) {
                Text(status == .waking
                     ? L("무료 크레딧으로 연결하는 중이에요", "Connecting with free credits")
                     : L("Arca Cloud를 설정하거나 내 API 키 또는 초대 코드를 입력하세요. 클라우드를 쓰지 않아도 녹음할 수 있어요.",
                         "Set up Arca Cloud, or enter your own API key or invite. You can record without Cloud."))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                SecureField(L("Anthropic 키나 초대 코드 (선택)", "Anthropic key or invite code (optional)"), text: $anthropicKey)
                    .macSettingsField(L("Anthropic 키나 초대 코드 (선택)", "Anthropic key or invite code (optional)"))
                    .frame(maxWidth: 360)
                if cloudSetupFailed {
                    Text(L("Arca Cloud에 연결하지 못했어요. 다시 시도하거나 키 또는 초대 코드를 입력해 주세요.",
                           "Couldn't connect to Arca Cloud. Retry or enter an API key or invite."))
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
                } else if status == .needsSettings {
                    Text(L("코드 형식이 맞지 않아요. 메일에 있는 코드를 그대로 붙여 넣어주세요.", "That code doesn't look right. Paste it exactly as it appears in the email."))
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
                }
            }
        case .ears where needsOpenAIKey:
            VStack(alignment: .leading, spacing: 4) {
                Text(L("OpenAI 키를 넣으면 여러 사람 목소리를 나눠요 (선택)", "Add an OpenAI key to separate multiple speakers (optional)"))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                SecureField("sk-…", text: $openAIKey)
                    .macSettingsField("OpenAI")
                    .frame(maxWidth: 360)
                    .onSubmit { onSaveOpenAI() }
            }
        case .eyes where status == .needsSettings:
            Text(L("시스템 설정 › 화면 기록에서 Arca를 켜면 바로 깨어나요.",
                   "Turn on Arca in System Settings › Screen Recording to wake it."))
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
        default:
            EmptyView()
        }
    }

    @ViewBuilder
    private var actionButton: some View {
        switch status {
        case .awake:
            Text(L("깨어남", "AWAKE"))
                .arcaTypography(size: 11, lineHeight: 14, weight: .semibold)
                .padding(.horizontal, 10).padding(.vertical, 5)
                .background(tint, in: Capsule())
                .foregroundStyle(.black)
        case .waking:
            ProgressView().controlSize(.small)
        case .locked, .needsSettings:
            Button(action: onTap) {
                if power == .brain, anthropicKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Text(L("Arca Cloud 설정", "Set up Arca Cloud"))
                } else {
                    Text(status == .needsSettings && power != .brain ? L("설정 열기", "Open Settings") : L("깨우기", "Wake up"))
                }
            }
            .buttonStyle(MacSettingsButtonStyle())
        }
    }

}

// MARK: - Connectors

private struct ConnectorQuickConnect: View {
    let companionName: String
    let tint: Color
    let onNext: () -> Void

    @State private var hub = ConnectorHub()
    @State private var selected: Set<String> = ["GMAIL", "GOOGLECALENDAR", "SLACK", "NOTION", "GOOGLEDRIVE"]
    @State private var pending: Set<String> = []
    @State private var isConnecting = false
    @State private var error: String?
    @State private var obsidianPath = AccountDefaults.string("obsidianVaultPath") ?? ""

    var body: some View {
        OnboardingConnectStage(companionName: companionName, tint: tint,
                               isConfigured: hub.isConfigured, toConnectCount: toConnect.count,
                               pendingIsEmpty: pending.isEmpty, isConnecting: isConnecting,
                               error: error, obsidianPath: obsidianPath, tileState: tileState,
                               onSelect: { slug in
                                   guard hub.accounts[slug] == nil else { return }
                                   if selected.contains(slug) { selected.remove(slug) } else { selected.insert(slug) }
                               }, onChooseVault: chooseVault, onConnect: connectSelected, onNext: onNext)
        .task {
            // A fresh account should be a fresh person to Composio — never inherit
            // the owner's connected accounts through a shared user id.
            if ArcaCloud.composioUserId == nil {
                let suffix = String(UUID().uuidString.replacingOccurrences(of: "-", with: "").prefix(8)).uppercased()
                AccountDefaults.set("arca-\(suffix)", for: "composioUserId")
            }
            await hub.refresh()
            selected.subtract(Set(hub.accounts.keys))
        }
    }

    private var toConnect: [String] {
        ConnectorHub.catalog.map(\.slug).filter { selected.contains($0) && hub.accounts[$0] == nil }
    }

    private func tileState(_ slug: String) -> ConnectorTile.State {
        if hub.accounts[slug] != nil { return .connected }
        if pending.contains(slug) { return .pending }
        return selected.contains(slug) ? .selected : .idle
    }

    private func chooseVault() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.prompt = L("이 볼트 쓰기", "Use this vault")
        if panel.runModal() == .OK, let url = panel.url {
            obsidianPath = url.path
            AccountDefaults.set(url.path, for: "obsidianVaultPath")
        }
    }

    private func connectSelected() {
        let slugs = toConnect
        guard !slugs.isEmpty else { return }
        isConnecting = true
        error = nil
        pending.formUnion(slugs)
        Task { @MainActor in
            for (index, slug) in slugs.enumerated() {
                do {
                    let url = try await hub.connectURL(for: slug)
                    NSWorkspace.shared.open(url)
                    if index < slugs.count - 1 { try? await Task.sleep(for: .seconds(1)) }
                } catch {
                    self.error = "\(slug): \(error.localizedDescription)"
                    pending.remove(slug)
                }
            }
            isConnecting = false
            let deadline = Date().addingTimeInterval(180)
            while Date() < deadline, !pending.isEmpty {
                await hub.refresh()
                pending.subtract(Set(hub.accounts.keys))
                selected.subtract(Set(hub.accounts.keys))
                if pending.isEmpty { break }
                try? await Task.sleep(for: .seconds(3))
            }
            if !pending.isEmpty {
                self.error = L("아직 연결 안 된 앱이 있어요. 브라우저 창을 확인해주세요.", "Some apps aren't connected yet. Check your browser windows.")
            }
        }
    }
}

struct OnboardingConnectStage: View {
    let companionName: String
    let tint: Color
    let isConfigured: Bool
    let toConnectCount: Int
    let pendingIsEmpty: Bool
    let isConnecting: Bool
    let error: String?
    let obsidianPath: String
    let tileState: (String) -> ConnectorTile.State
    let onSelect: (String) -> Void
    let onChooseVault: () -> Void
    let onConnect: () -> Void
    let onNext: () -> Void

    private let columns = [GridItem(.adaptive(minimum: 280), spacing: 12)]

    var body: some View {
        VStack(spacing: 18) {
            VStack(spacing: 6) {
                Text(L("\(companionName)이 볼 수 있는 세계", "The world \(companionName) can see"))
                    .arcaTypography(size: 26, lineHeight: 32, weight: .bold)
                Text(L("고르고 한 번 누르면 연결 창이 차례로 열려요.",
                       "Pick apps and tap once. Sign-in windows open one after another."))
                    .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
            }
            .padding(.top, 28)

            if !isConfigured {
                Text(L("Brain 단계에서 초대 코드를 넣으면 여기서 바로 연결할 수 있어요.",
                       "Enter your invite code in the Brain step to connect apps here."))
                    .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.o1)
                    .frame(maxWidth: 560)
                    .multilineTextAlignment(.center)
            }

            ScrollView {
                LazyVGrid(columns: columns, spacing: 12) {
                    ForEach(ConnectorHub.catalog) { connector in
                        ConnectorTile(connector: connector,
                                      state: tileState(connector.slug),
                                      tint: tint) {
                            onSelect(connector.slug)
                        }
                    }
                    obsidianTile
                }
                .frame(maxWidth: 720)
                .frame(maxWidth: .infinity)
            }
            .disabled(!isConfigured)
            .opacity(isConfigured ? 1 : 0.5)

            if let error {
                Text(error).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
            }

            HStack(spacing: 12) {
                Button(action: onConnect) {
                    HStack(spacing: 8) {
                        if isConnecting { ProgressView().controlSize(.small) } else { Image(systemName: "link.badge.plus") }
                        Text(L("\(toConnectCount)개 연결하기", "Connect \(toConnectCount)"))
                    }
                    .padding(.horizontal, 8)
                }
                .buttonStyle(MacActionDialogButtonStyle(prominent: true))
                .disabled(toConnectCount == 0 || isConnecting || !isConfigured)

                Button(pendingIsEmpty && toConnectCount == 0 ? L("다음", "Next") : L("나중에 할게요", "Later")) { onNext() }
                    .buttonStyle(MacSettingsButtonStyle())
            }
            .padding(.bottom, 26)
        }
        .padding(.horizontal, 24)
    }

    private var obsidianTile: some View {
        Button(action: onChooseVault) {
            HStack(spacing: 12) {
                Image(systemName: obsidianPath.isEmpty ? "folder" : "checkmark.circle.fill")
                    .font(.title3)
                    .foregroundStyle(obsidianPath.isEmpty ? ArcaTheme.dim : tint)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Obsidian").arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                    Text(obsidianPath.isEmpty ? L("볼트 폴더 고르기", "Choose a vault folder") : (obsidianPath as NSString).lastPathComponent)
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim).lineLimit(1)
                }
                Spacer()
            }
            .padding(12)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
            .overlay(RoundedRectangle(cornerRadius: 26).strokeBorder(obsidianPath.isEmpty ? ArcaTheme.line : tint.opacity(0.6)))
        }
        .buttonStyle(.arcaPress)
    }

}

struct ConnectorTile: View {
    enum State { case idle, selected, pending, connected }
    let connector: ConnectorInfo
    let state: State
    let tint: Color
    let onTap: () -> Void

    var body: some View {
        Button(action: onTap) {
            HStack(spacing: 12) {
                Group {
                    switch state {
                    case .connected: Image(systemName: "checkmark.circle.fill").foregroundStyle(SettingsStatusColor.success)
                    case .pending: ProgressView().controlSize(.small)
                    case .selected: Image(systemName: "checkmark.square.fill").foregroundStyle(tint)
                    case .idle: Image(systemName: "square").foregroundStyle(ArcaTheme.dim)
                    }
                }
                .font(.title3)
                .frame(width: 24)
                Image(systemName: connector.symbol).foregroundStyle(ArcaTheme.dim)
                VStack(alignment: .leading, spacing: 2) {
                    Text(connector.displayName).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                    Text(state == .connected ? L("연결됨", "Connected") : state == .pending ? L("연결하는 중", "Connecting") : " ")
                        .arcaTypography(size: 12, lineHeight: 16)
                        .foregroundStyle(state == .connected ? SettingsStatusColor.success : ArcaTheme.dim)
                }
                Spacer()
            }
            .padding(18)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
            .overlay(RoundedRectangle(cornerRadius: 26).strokeBorder(state == .idle ? ArcaTheme.line : tint.opacity(0.6)))
        }
        .buttonStyle(.arcaPress)
    }
}

// MARK: - Stage pieces

/// Deep-night backdrop with slow drifting embers.
private struct NightStage: View {
    let accent: Color

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 30)) { context in
            let t = context.date.timeIntervalSinceReferenceDate
            Canvas { canvas, size in
                for i in 0..<42 {
                    let seed = Double(i) * 12.9898
                    let x = (sin(seed) * 0.5 + 0.5) * size.width
                    let speed = 6 + (cos(seed * 1.7) * 0.5 + 0.5) * 10
                    let y = size.height - ((t * speed + seed * 37).truncatingRemainder(dividingBy: size.height + 40)) + 20
                    let r = 1.2 + (sin(seed * 3.1) * 0.5 + 0.5) * 2.2
                    let alpha = 0.10 + (sin(t * 0.8 + seed) * 0.5 + 0.5) * 0.25
                    canvas.fill(Path(ellipseIn: CGRect(x: x, y: y, width: r, height: r)),
                                with: .color(accent.opacity(alpha)))
                }
            }
        }
        .background(
            RadialGradient(colors: [accent.opacity(0.18), .clear], center: .center, startRadius: 40, endRadius: 520)
        )
        .ignoresSafeArea()
        .animation(.easeInOut(duration: 1.2), value: accent)
    }
}

struct EggShape: Shape {
    func path(in r: CGRect) -> Path {
        let w = r.width, h = r.height
        var p = Path()
        p.move(to: CGPoint(x: r.midX, y: r.minY))
        p.addCurve(to: CGPoint(x: r.maxX, y: r.minY + h * 0.62),
                   control1: CGPoint(x: r.minX + w * 0.86, y: r.minY),
                   control2: CGPoint(x: r.maxX, y: r.minY + h * 0.30))
        p.addCurve(to: CGPoint(x: r.midX, y: r.maxY),
                   control1: CGPoint(x: r.maxX, y: r.minY + h * 0.95),
                   control2: CGPoint(x: r.minX + w * 0.78, y: r.maxY))
        p.addCurve(to: CGPoint(x: r.minX, y: r.minY + h * 0.62),
                   control1: CGPoint(x: r.minX + w * 0.22, y: r.maxY),
                   control2: CGPoint(x: r.minX, y: r.minY + h * 0.95))
        p.addCurve(to: CGPoint(x: r.midX, y: r.minY),
                   control1: CGPoint(x: r.minX, y: r.minY + h * 0.30),
                   control2: CGPoint(x: r.minX + w * 0.14, y: r.minY))
        p.closeSubpath()
        return p
    }
}

/// The egg: idle bob when `phase` is nil, then compress → crack (shake, fissures) → burst.
private struct CoreEggView: View {
    let phase: HatchOnboardingView.HatchPhase?
    let tint: Color

    @State private var bob = false
    @State private var shakeTick = 0

    var body: some View {
        ZStack {
            Ellipse()
                .fill(tint.opacity(phase == nil ? 0.25 : 0.45))
                .frame(width: 150, height: 26)
                .blur(radius: 8)
                .offset(y: 110)
            EggShape()
                .fill(LinearGradient(colors: [Color(red: 0.98, green: 0.95, blue: 0.90),
                                              Color(red: 0.85, green: 0.78, blue: 0.70),
                                              Color(red: 0.55, green: 0.45, blue: 0.38)],
                                     startPoint: .topLeading, endPoint: .bottomTrailing))
                .overlay(EggShape().fill(RadialGradient(colors: [tint.opacity(phase == .compress || phase == .crack ? 0.55 : 0.15), .clear],
                                                        center: .center, startRadius: 10, endRadius: 120)))
                .overlay(speckles)
                .overlay { if phase == .crack || phase == .burst { cracks } }
                .shadow(color: tint.opacity(phase == nil ? 0.35 : 0.8), radius: phase == nil ? 18 : 40)
            if phase == .burst {
                Circle().fill(.white).blur(radius: 30).scaleEffect(2.2).opacity(0.9)
            }
        }
        .scaleEffect(phase == .compress ? 0.94 : phase == .burst ? 1.25 : 1)
        .opacity(phase == .burst ? 0 : 1)
        .rotationEffect(.degrees(phase == .crack ? (shakeTick % 2 == 0 ? -5 : 5) : 0))
        .offset(x: phase == .crack ? (shakeTick % 2 == 0 ? -6 : 6) : 0,
                y: phase == nil ? (bob ? -6 : 6) : 0)
        .animation(phase == nil ? .easeInOut(duration: 2.2).repeatForever(autoreverses: true) : .default, value: bob)
        .animation(.spring(duration: 0.35), value: phase)
        .task(id: phase) {
            if phase == nil { bob = true }
            guard phase == .crack else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(70))
                withAnimation(.linear(duration: 0.07)) { shakeTick += 1 }
            }
        }
    }

    private var speckles: some View {
        Canvas { canvas, size in
            for i in 0..<14 {
                let s = Double(i) * 7.31
                let x = (sin(s) * 0.5 + 0.5) * size.width * 0.7 + size.width * 0.15
                let y = (cos(s * 1.3) * 0.5 + 0.5) * size.height * 0.7 + size.height * 0.15
                let r = 2 + (sin(s * 2) * 0.5 + 0.5) * 3
                canvas.fill(Path(ellipseIn: CGRect(x: x, y: y, width: r, height: r)), with: .color(tint.opacity(0.35)))
            }
        }
        .clipShape(EggShape())
    }

    private var cracks: some View {
        Canvas { canvas, size in
            var p = Path()
            p.move(to: CGPoint(x: size.width * 0.52, y: size.height * 0.18))
            p.addLine(to: CGPoint(x: size.width * 0.44, y: size.height * 0.34))
            p.addLine(to: CGPoint(x: size.width * 0.58, y: size.height * 0.46))
            p.addLine(to: CGPoint(x: size.width * 0.47, y: size.height * 0.62))
            p.move(to: CGPoint(x: size.width * 0.44, y: size.height * 0.34))
            p.addLine(to: CGPoint(x: size.width * 0.28, y: size.height * 0.40))
            p.move(to: CGPoint(x: size.width * 0.58, y: size.height * 0.46))
            p.addLine(to: CGPoint(x: size.width * 0.74, y: size.height * 0.50))
            canvas.stroke(p, with: .color(.white), lineWidth: 2.2)
            canvas.stroke(p, with: .color(tint.opacity(0.8)), style: StrokeStyle(lineWidth: 6, lineCap: .round))
        }
        .blendMode(.plusLighter)
    }
}

private struct RarityBanner: View {
    let rarity: CompanionGenesis.Rarity
    let tint: Color

    var body: some View {
        HStack(spacing: 6) {
            ForEach(0..<4, id: \.self) { i in
                Image(systemName: i < rarity.stars ? "star.fill" : "star")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(i < rarity.stars ? tint : .white.opacity(0.2))
            }
            Text(rarity.label)
                .arcaTypography(size: 11, lineHeight: 14, weight: .semibold)
                .tracking(2.5)
                .foregroundStyle(tint)
                .padding(.leading, 4)
        }
        .padding(.horizontal, 16).padding(.vertical, 7)
        .background(tint.opacity(0.14), in: Capsule())
        .overlay(Capsule().strokeBorder(tint.opacity(0.5)))
        .shadow(color: tint.opacity(rarity == .legendary ? 0.7 : 0.25), radius: rarity == .legendary ? 14 : 4)
    }
}

private struct LegendaryRing: View {
    let tint: Color
    @State private var angle = 0.0

    var body: some View {
        Circle()
            .strokeBorder(AngularGradient(colors: [tint, .white.opacity(0.1), tint.opacity(0.6), .white, tint],
                                          center: .center), lineWidth: 3)
            .rotationEffect(.degrees(angle))
            .blur(radius: 0.5)
            .onAppear { withAnimation(.linear(duration: 6).repeatForever(autoreverses: false)) { angle = 360 } }
    }
}

private struct TraitChip: View {
    let text: String
    let tint: Color
    var body: some View {
        Text(text)
            .arcaTypography(size: 13, lineHeight: 18, weight: .medium)
            .padding(.horizontal, 12).padding(.vertical, 6)
            .background(tint.opacity(0.18), in: Capsule())
            .overlay(Capsule().strokeBorder(tint.opacity(0.35)))
    }
}

private struct ChoiceChip: View {
    let title: String
    var subtitle: String? = nil
    let symbol: String
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Image(systemName: symbol)
                    .font(.title3)
                    .frame(width: 28)
                    .foregroundStyle(selected ? .black : ArcaTheme.ink)
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                    if let subtitle {
                        Text(subtitle).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(selected ? .black.opacity(0.6) : ArcaTheme.dim)
                    }
                }
                Spacer()
            }
            .foregroundStyle(selected ? .black : ArcaTheme.ink)
            .padding(.horizontal, 18).padding(.vertical, 14)
            .frame(maxWidth: .infinity)
            .background(selected ? AnyShapeStyle(ArcaFace.ember) : AnyShapeStyle(ArcaTheme.surface),
                        in: RoundedRectangle(cornerRadius: 26))
            .overlay(RoundedRectangle(cornerRadius: 26).strokeBorder(selected ? .clear : ArcaTheme.line))
        }
        .buttonStyle(.arcaPress)
    }
}

private struct StepDots: View {
    let count: Int
    let index: Int
    var body: some View {
        HStack(spacing: 8) {
            ForEach(0..<count, id: \.self) { i in
                Capsule()
                    .fill(i <= index ? ArcaFace.ember : ArcaTheme.progressTrack)
                    .frame(width: i == index ? 26 : 8, height: 8)
            }
        }
        .animation(.spring(duration: 0.35), value: index)
    }
}

private struct LevelBar: View {
    let xp: Int
    let max: Int
    let tint: Color
    var body: some View {
        HStack(spacing: 10) {
            Text(xp >= max ? "Lv.2" : "Lv.1")
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .foregroundStyle(tint)
                .contentTransition(.numericText())
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(ArcaTheme.progressTrack)
                    Capsule().fill(tint)
                        .frame(width: geo.size.width * CGFloat(xp) / CGFloat(Swift.max(max, 1)))
                        .shadow(color: tint.opacity(0.6), radius: 6)
                }
            }
            .frame(height: 8)
            Text("\(xp)/\(max) XP")
                .arcaTypography(size: 12, lineHeight: 16).monospacedDigit()
                .foregroundStyle(ArcaTheme.dim)
        }
        .frame(maxWidth: 360)
    }
}

/// A 2.4s confetti burst from the top-center, drawn with a seeded scatter.
private struct ConfettiBurst: View {
    let start: Date
    let tint: Color
    let secondary: Color

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 60)) { context in
            let t = context.date.timeIntervalSince(start)
            Canvas { canvas, size in
                guard t < 2.6 else { return }
                for i in 0..<110 {
                    let s = Double(i) * 0.6180339887
                    let angle = (s.truncatingRemainder(dividingBy: 1)) * .pi * 2
                    let speed = 260 + (sin(s * 9) * 0.5 + 0.5) * 380
                    let x = size.width / 2 + cos(angle) * speed * t * 0.55
                    let y = size.height * 0.28 + sin(angle) * speed * t * 0.35 + 520 * t * t
                    let w = 6 + (cos(s * 5) * 0.5 + 0.5) * 6
                    let alpha = Swift.max(0, 1 - t / 2.4)
                    let color = i % 3 == 0 ? Color.white : (i % 3 == 1 ? tint : secondary)
                    var rect = Path()
                    rect.addRoundedRect(in: CGRect(x: -w / 2, y: -w / 4, width: w, height: w / 2), cornerSize: CGSize(width: 1, height: 1))
                    var ctx = canvas
                    ctx.translateBy(x: x, y: y)
                    ctx.rotate(by: .radians(t * 6 + s * 10))
                    ctx.fill(rect, with: .color(color.opacity(alpha)))
                }
            }
        }
        .ignoresSafeArea()
    }
}


#if DEBUG
extension HatchOnboardingView {
    @MainActor
    static func fixture(_ scene: Scene, longName: Bool = false, empty: Bool = false) -> some View {
        var view = HatchOnboardingView(onFinish: {})
        let profile = CompanionGenesis.Profile(pace: .steady, tone: .warm, focus: .meetings)
        view._spec = State(initialValue: CompanionGenesis.generate(profile: profile, salt: 0))
        view._companionName = State(initialValue: empty ? "" : longName ? "별빛을 모으는 작은 친구" : "Momo")
        view._ownerName = State(initialValue: empty ? "" : "Rowan")
        return ZStack {
            NightStage(accent: ArcaFace.ember)
            view.fixtureContent(scene)
                .padding(.horizontal, 24)
        }
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
        .arcaLegacyDark()
        .allowsHitTesting(false)
    }

    @ViewBuilder
    private func fixtureContent(_ scene: Scene) -> some View {
        switch scene {
        case .arrival: arrival(accounts: [])
        case .interview: interview
        case .hatch: hatch
        case .reveal: reveal
        case .naming: naming
        case .done: done(onStart: {})
        case .powers, .connect: EmptyView()
        }
    }
}
#endif

#endif
