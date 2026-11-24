import SwiftUI
import CoreImage.CIFilterBuiltins
import ArcaVoiceKit

// GitHub sync (#58): connect a private repository for notes; move audio only
// when the person asks for that recording.

enum SyncCopy {
    /// The other device's glyph: a laptop on iPhone/iPad, a phone on the Mac.
    static var otherDeviceSymbol: String {
        #if os(macOS)
        "iphone"
        #else
        "laptopcomputer"
        #endif
    }

    static func headline(_ status: SyncStatus) -> String {
        switch status {
        case .notConfigured: return L("모든 기기에서 같은 노트", "Your notes, on every device")
        case .connected: return L("동기화 켜짐", "Sync is on")
        case .needsAuthorization: return L("다시 연결해 주세요", "Please reconnect")
        case .wrongRepo: return L("다른 저장소에 연결되어 있어요", "Different repository")
        case .readOnly: return L("읽기 전용 저장소예요", "Read-only repository")
        case .publicRepoRefused: return L("공개 저장소는 연결할 수 없어요", "Public repository not allowed")
        case .offline: return L("연결되면 이어서 해요", "Resumes when online")
        }
    }

    static var authorizationUnavailable: String {
        L("GitHub 연결을 지원하지 않아요", "GitHub setup unavailable")
    }

    static var authorizationUnavailableDetail: String {
        L("GitHub 동기화를 지원하는 버전을 사용해 주세요.", "Use a build that supports GitHub sync.")
    }

    /// User-facing setup problem; the error never echoes a server response.
    static func short(_ problem: GitHubSyncError) -> String {
        switch problem {
        case .offline: return L("인터넷이 없어요", "You're offline")
        case .unauthorized, .deviceFlowDenied, .deviceFlowExpired: return L("다시 연결해 주세요", "Please reconnect")
        default: return problem.localizedDescription
        }
    }

    static func mood(_ status: SyncStatus) -> PetMood {
        switch status {
        case .connected: return .done
        case .notConfigured: return .idle
        case .offline: return .sleeping
        default: return .needsYou
        }
    }
}

enum SyncStatusText {
    static func chip(_ status: SyncStatus) -> (String, SyncChipTone) {
        switch status {
        case .notConfigured: return (L("설정 전", "Not set up"), .neutral)
        case .needsAuthorization: return (L("연결 끊김", "Disconnected"), .attention)
        case .wrongRepo: return (L("멈춤", "Paused"), .attention)
        case .readOnly: return (L("멈춤", "Paused"), .attention)
        case .publicRepoRefused: return (L("멈춤", "Paused"), .attention)
        case .offline: return (L("오프라인", "Offline"), .neutral)
        case .connected: return (L("연결됨", "Connected"), .good)
        }
    }
}

enum SyncChipTone { case good, neutral, attention, info }

struct SyncChip: View {
    let text: String
    let tone: SyncChipTone
    var symbol: String?

    var body: some View {
        HStack(spacing: 4) {
            if let symbol {
                Image(systemName: symbol).font(.system(size: 10, weight: .semibold))
            } else {
                Circle().fill(dot).frame(width: 6, height: 6)
            }
            Text(text).arcaTypography(size: 12, lineHeight: 16, weight: .medium)
        }
        .foregroundStyle(ink)
        .padding(.horizontal, 8).padding(.vertical, 3)
        .background(fill, in: Capsule())
        .fixedSize()
        .accessibilityElement(children: .combine)
    }

    private var dot: Color {
        switch tone {
        case .good: return SettingsStatusColor.success
        case .neutral: return ArcaTheme.mute
        case .attention: return ArcaTheme.ember
        case .info: return ArcaTheme.link
        }
    }
    private var ink: Color {
        switch tone {
        case .good: return SettingsStatusColor.success
        case .neutral: return ArcaTheme.dim
        case .attention: return ArcaTheme.o1
        case .info: return ArcaTheme.link
        }
    }
    private var fill: Color {
        switch tone {
        case .good: return SettingsStatusColor.success.opacity(0.12)
        case .neutral: return ArcaTheme.surface3
        case .attention: return ArcaTheme.ember.opacity(0.14)
        case .info: return ArcaTheme.link.opacity(0.12)
        }
    }
}

// MARK: - Page parts

/// The pet, big and calm. Hops when `kick` changes, so moving to the next
/// step reads as the pet jumping there.
/// A tiny hint of what the step is about, tucked at the pet's foot.
enum SyncMotif: Equatable {
    case none
    case badge(String, SyncChipTone = .neutral)
}

struct SyncHeroPet: View {
    let mood: PetMood
    let size: CGFloat
    var motif: SyncMotif = .none
    var kick: Int = 0
    @State private var lift: CGFloat = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            ZStack(alignment: .bottomTrailing) {
                ArcaPet(size: size, mood: mood)
                    .frame(width: size, height: size)
                if case .badge(let symbol, let tone) = motif {
                    Image(systemName: symbol)
                        .font(.system(size: size * 0.14, weight: .bold))
                        .foregroundStyle(tone == .good ? SettingsStatusColor.success : ArcaTheme.ink)
                        .frame(width: size * 0.3, height: size * 0.3)
                        .background(ArcaTheme.bg, in: Circle())
                        .overlay(Circle().strokeBorder(ArcaTheme.line2, lineWidth: 1))
                        .offset(x: size * 0.02, y: size * 0.02)
                }
            }
            .offset(y: lift)
        }
        .background {
            // Warm and close: bright behind the pet, gone before the headline.
            RadialGradient(stops: [.init(color: ArcaTheme.ember.opacity(0.30), location: 0),
                                   .init(color: ArcaTheme.ember.opacity(0.12), location: 0.45),
                                   .init(color: ArcaTheme.ember.opacity(0), location: 1)],
                           center: .center, startRadius: 0, endRadius: size * 0.72)
                .frame(width: size * 1.5, height: size * 1.5)
                .offset(y: size * 0.04)
        }
        .animation(.spring(response: 0.45, dampingFraction: 0.78), value: size)
        .accessibilityHidden(true)
        .onAppear { if kick > 0 { hop() } }
        .onChange(of: kick) { hop() }
    }

    private func hop() {
        guard !reduceMotion else { return }
        withAnimation(.spring(response: 0.2, dampingFraction: 0.6)) { lift = -size * 0.16 }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(190))
            withAnimation(.spring(response: 0.38, dampingFraction: 0.45)) { lift = 0 }
        }
    }
}

extension EnvironmentValues {
    /// The pet a `SyncPage` centres with its headline. Set once by the flow or
    /// the settings screen so every page shares one composition.
    @Entry var syncHero: SyncHeroPet?
}

/// One headline, an optional note, optional content, then an optional button
/// pinned to the bottom with at most one text link under it.
struct SyncPage<Accessory: View, Link: View>: View {
    let title: String
    var subtitle: String?
    let button: String?
    var buttonMark: SyncButtonMark? = nil
    let buttonID: String
    var busy = false
    var enabled = true
    let action: () -> Void
    @ViewBuilder var accessory: () -> Accessory
    @ViewBuilder var link: () -> Link

    @Environment(\.syncHero) private var hero

    var body: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 12)
            VStack(spacing: 0) {
                if let hero { hero.padding(.bottom, 28) }
                VStack(spacing: 8) {
                    Text(title)
                        .arcaTypography(size: 26, lineHeight: 32, weight: .bold, tracking: -0.6)
                        .lineLimit(1).minimumScaleFactor(0.75)
                        .accessibilityAddTraits(.isHeader)
                        .accessibilityIdentifier("sync.headline")
                    if let subtitle {
                        Text(subtitle)
                            .arcaTypography(size: 15, lineHeight: 21)
                            .foregroundStyle(ArcaTheme.mute)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .multilineTextAlignment(.center)
                accessory().padding(.top, 14)
            }
            // Below the geometric middle reads as grounded, not floating.
            .padding(.top, 68)
            Spacer(minLength: 12)
            // Equal air above and below the group; the CTA sits on the bottom edge.
            if let button {
                SyncPrimaryButton(title: button, mark: buttonMark, busy: busy, enabled: enabled, action: action)
                    .accessibilityIdentifier(buttonID)
            }
            link().frame(minHeight: 44).padding(.top, 4)
        }
        .frame(maxWidth: .infinity)
    }
}

extension SyncPage where Link == EmptyView {
    init(title: String, subtitle: String? = nil, button: String?, buttonMark: SyncButtonMark? = nil, buttonID: String,
         busy: Bool = false, enabled: Bool = true, action: @escaping () -> Void,
         @ViewBuilder accessory: @escaping () -> Accessory) {
        self.init(title: title, subtitle: subtitle, button: button, buttonMark: buttonMark, buttonID: buttonID,
                  busy: busy, enabled: enabled, action: action, accessory: accessory, link: { EmptyView() })
    }
}

enum SyncButtonMark { case github }

struct SyncTextLink: View {
    let title: String
    let id: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .arcaTypography(size: 14, lineHeight: 18, weight: .medium)
                .foregroundStyle(ArcaTheme.dim)
                .frame(minWidth: 88, minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(id)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }
}

struct SyncPrimaryButton: View {
    let title: String
    var mark: SyncButtonMark? = nil
    var compact = false
    var busy = false
    var enabled = true
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                if mark == .github { GitHubMark().frame(width: 20, height: 20) }
                Text(title).arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.15)
            }
                .opacity(busy ? 0.5 : 1)
                .foregroundStyle(enabled ? ArcaTheme.primaryGlyph : ArcaTheme.mute)
                .padding(.horizontal, 18)
                .frame(maxWidth: compact ? nil : .infinity, minHeight: compact ? 40 : 54)
                .background(enabled ? ArcaTheme.primaryButton : ArcaTheme.surface3, in: Capsule())
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .disabled(!enabled || busy)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }
}

// MARK: - Settings → Sync

/// Settings → Sync: the pet, one line for how sync is doing, one button for
/// the next thing to do. Repository details, testing and disconnecting are
/// in Details. Also where every "set up sync" link in the app lands.
struct SyncSettingsView: View {
    @State private var center = SyncCenter.shared
    @State private var showingDetails = false

    var body: some View {
        GeometryReader { geo in
            VStack(spacing: 0) {
                let primary = self.primary
                SyncPage(title: primary == nil ? SyncCopy.authorizationUnavailable : SyncCopy.headline(center.status),
                         subtitle: primary == nil ? SyncCopy.authorizationUnavailableDetail : nil,
                         button: primary?.title, buttonID: primary?.id ?? "", busy: center.busy == .verifying,
                         action: primary?.action ?? {}) {
                    if let repo = center.status.repository {
                        Text(repo).arcaTypography(size: 14, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.dim)
                            .accessibilityIdentifier("sync.connectedRepo")
                    }
                } link: {
                    if center.status != .notConfigured {
                        SyncTextLink(title: L("동작 방식", "How it works"), id: "sync.details") { showingDetails = true }
                    }
                }
                .environment(\.syncHero, SyncHeroPet(mood: SyncCopy.mood(center.status),
                                                     size: min(144, geo.size.height * 0.21),
                                                     motif: center.status.canTransfer ? .badge("checkmark", .good) : .none))
            }
            .padding(.horizontal, 22)
            #if os(iOS)
            .padding(.bottom, 92) // clear of the floating tab bar
            #else
            .padding(.bottom, 20)
            #endif
            .frame(maxWidth: 520)
            .frame(maxWidth: .infinity)
        }
        .background(ArcaTheme.bg.ignoresSafeArea())
        .foregroundStyle(ArcaTheme.ink)
        .navigationTitle(L("동기화", "Sync"))
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .onAppear { center.refresh() }
        .sheet(isPresented: $showingDetails) { SyncDetailsSheet(center: center) }
        .sheet(isPresented: $showingPair) { SyncPairSheet(center: center) }
    }

    @State private var showingPair = false

    private var primary: (title: String, id: String, action: () -> Void)? {
        if !center.canAuthorize && center.setupEntry == .authorize { return nil }
        switch center.status.nextAction {
        case .connect: return (L("GitHub로 계속", "Continue with GitHub"), "sync.connect", { center.beginSetup() })
        case .reconnect: return (L("다시 연결", "Reconnect"), "sync.reconnect", { center.beginSetup(from: .authorize) })
        case .chooseRepository:
            return (L("고르기", "Choose"), "sync.chooseRepo", { center.beginSetup(from: .repository) })
        case .retry: return (L("다시 시도", "Try again"), "sync.retry", { Task { await center.retry() } })
        case .none: return (L("다른 기기에서 쓰기", "Use on another device"), "sync.addDevice", { showingPair = true })
        }
    }
}

/// "How it works", for whoever goes looking. Plain words, no setup jargon.
struct SyncDetailsSheet: View {
    let center: SyncCenter
    @Environment(\.dismiss) private var dismiss
    @State private var confirmingDisconnect = false

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    line(L("회의 노트와 받아쓰기는 선택한 GitHub 비공개 저장소에 자동으로 동기화돼요.",
                           "Meeting notes and transcripts sync automatically to the selected private GitHub repository."))
                    line(L("녹음은 각 녹음에서 보내기를 눌러야 GitHub에 올라가요. 다른 기기에서 받기를 누르면 재생할 수 있어요.",
                           "Audio goes to GitHub only when you choose Send for that recording. Choose Download on your other device to play it."))
                    if let repo = center.status.repository {
                        line(repo).textSelection(.enabled)
                        if case let .connected(_, lastSync) = center.status {
                            line(L("권한: 읽기 및 쓰기", "Access: Read and write"))
                            if let lastSync {
                                let date = lastSync.formatted(date: .abbreviated, time: .shortened)
                                line(L("마지막 회의 동기화: \(date)", "Last meeting sync: \(date)"))
                            } else {
                                line(L("아직 동기화된 회의가 없어요", "No meetings synced yet"))
                            }
                            if let verifiedAt = center.connection?.verifiedAt {
                                let date = verifiedAt.formatted(date: .abbreviated, time: .shortened)
                                line(L("마지막 연결 확인: \(date)", "Last connection test: \(date)"))
                            }
                            Button(L("연결 확인", "Test connection")) { Task { await center.testConnection() } }
                                .disabled(center.busy == .verifying)
                                .accessibilityIdentifier("sync.testConnection")
                            if let problem = center.problem { line(problem.localizedDescription) }
                        }
                        Button(role: .destructive) { confirmingDisconnect = true } label: {
                            Text(L("이 기기에서 끄기", "Turn off on this device"))
                                .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                                .foregroundStyle(ArcaTheme.o1)
                                .frame(minHeight: 44).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .padding(.top, 8)
                        .accessibilityIdentifier("sync.disconnect")
                    }
                }
                .padding(22)
                .frame(maxWidth: 520, alignment: .leading)
                .frame(maxWidth: .infinity)
            }
            .background(ArcaTheme.bg.ignoresSafeArea())
            .foregroundStyle(ArcaTheme.ink)
            .navigationTitle(L("동작 방식", "How it works"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L("닫기", "Close")) { dismiss() }.accessibilityIdentifier("sync.details.close")
                }
            }
            .confirmationDialog(L("이 기기에서 동기화를 끌까요?", "Turn off sync on this device?"),
                                isPresented: $confirmingDisconnect, titleVisibility: .visible) {
                Button(L("끄기", "Turn off"), role: .destructive) { center.disconnect(); dismiss() }
                Button(L("취소", "Cancel"), role: .cancel) {}
            } message: {
                Text(L("이 기기의 동기화가 중단돼요. 이미 올린 파일은 GitHub 기록에 남을 수 있어요.",
                       "This device stops syncing. Files already sent may remain in GitHub history."))
            }
        }
        .presentationDetents([.large])
        #if os(macOS)
        .frame(width: 460, height: 360)
        #endif
    }

    private func line(_ text: String) -> some View {
        Text(text).arcaTypography(size: 16, lineHeight: 23).foregroundStyle(ArcaTheme.ink)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// Pairing shares the repository name, never GitHub credentials.
struct SyncPairSheet: View {
    let center: SyncCenter
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        content
            .padding(24)
            .frame(maxWidth: .infinity)
            .background(ArcaTheme.bg.ignoresSafeArea())
            .foregroundStyle(ArcaTheme.ink)
            #if os(macOS)
            .frame(width: 420, height: 520)
            #endif
    }

    private var content: some View {
        #if os(macOS)
        VStack(spacing: 16) {
            title
            ScrollView {
                VStack(spacing: 16) {
                    code
                    instructions
                }
                .frame(maxWidth: .infinity)
            }
            VStack(spacing: 4) {
                done
                share
            }
        }
        #else
        VStack(spacing: 24) {
            Spacer(minLength: 0)
            title
            code
            instructions
            Spacer(minLength: 0)
            done
            share
        }
        #endif
    }

    private var title: some View {
        Text(L("다른 기기로 찍어요", "Scan on another device"))
            .arcaTypography(size: 22, lineHeight: 28, weight: .bold, tracking: -0.4)
            .multilineTextAlignment(.center)
            .accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder private var code: some View {
        if let url = center.pairingURL {
            SyncQRCode(text: url.absoluteString)
                .frame(width: 180, height: 180)
                .padding(14)
                .background(Color.white, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
                .accessibilityLabel(L("다른 기기 연결 QR 코드", "QR code for your other device"))
                .accessibilityIdentifier("sync.pair.qr")
        }
        if let repo = center.status.repository {
            Text(repo).arcaTypography(size: 14, lineHeight: 19).foregroundStyle(ArcaTheme.dim)
        }
    }

    private var instructions: some View {
        Text(L("다른 기기에서 같은 Arca 계정으로 로그인하고 GitHub에서 같은 저장소를 허용하세요.",
               "Sign in to the same Arca account on the other device and approve the same repository on GitHub."))
            .arcaTypography(size: 14, lineHeight: 19)
            .foregroundStyle(ArcaTheme.dim)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var done: some View {
        SyncPrimaryButton(title: L("완료", "Done")) { dismiss() }
            .accessibilityIdentifier("sync.pair.done")
    }

    @ViewBuilder private var share: some View {
        if let url = center.pairingURL {
            ShareLink(item: url) {
                Text(L("링크 보내기", "Send link"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                    .foregroundStyle(ArcaTheme.dim)
                    .frame(minWidth: 88, minHeight: 44)
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("sync.pair.share")
        }
    }
}

// MARK: - Setup flow

struct SyncSetupFlow: View {
    let center: SyncCenter
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var creatingRepo = false

    private typealias Step = SyncCenter.Step

    var body: some View {
        GeometryReader { geo in
            VStack(spacing: 0) {
                header
                ZStack {
                    stepBody
                        .environment(\.syncHero, SyncHeroPet(
                            mood: mood,
                            size: showsList ? min(104, geo.size.height * 0.13) : min(168, geo.size.height * 0.23),
                            motif: motif, kick: center.step.rawValue))
                        .id(center.step)
                        .transition(.asymmetric(insertion: .move(edge: .trailing).combined(with: .opacity),
                                                removal: .move(edge: .leading).combined(with: .opacity)))
                }
                .padding(.horizontal, 22).padding(.bottom, 12)
                .frame(maxWidth: 520)
                .frame(maxWidth: .infinity)
            }
        }
        .animation(.spring(response: 0.42, dampingFraction: 0.82), value: center.step)
        .animation(.spring(response: 0.42, dampingFraction: 0.82), value: center.deviceCode?.userCode)
        .animation(.spring(response: 0.42, dampingFraction: 0.82), value: showsList)
        .interactiveDismissDisabled(center.step != .done)
        .background(ArcaTheme.bg.ignoresSafeArea())
        .foregroundStyle(ArcaTheme.ink)
        .sheet(isPresented: $creatingRepo) { SyncCreateRepoSheet(center: center) }
        .task(id: center.step) {
            // "All set" stays just long enough for the pet's hop.
            guard center.step == .done, center.status.canTransfer, !center.holdsDone else { return }
            try? await Task.sleep(for: .seconds(1.6))
            if center.step == .done { dismiss() }
        }
        #if os(macOS)
        .frame(width: 520, height: 680)
        #endif
    }

    private var showsList: Bool { center.step == .repository }

    private var working: Bool {
        center.busy == .loading || center.busy == .verifying || center.busy == .starting
    }

    private var motif: SyncMotif {
        switch center.step {
        case .done: return center.status.canTransfer ? .badge("checkmark", .good) : .none
        case .authorize, .repository: return .none
        }
    }

    private var mood: PetMood {
        if center.problem != nil { return .needsYou }
        if working { return .working }
        switch center.step {
        case .authorize: return center.deviceCode != nil ? .listening : .excited
        case .repository: return .thinking
        case .done: return center.status.canTransfer ? .done : .needsYou
        }
    }

    private var header: some View {
        HStack {
            Spacer()
            Button { dismiss() } label: {
                Image(systemName: "xmark").font(.system(size: 14, weight: .semibold))
                    .frame(width: 36, height: 36).background(ArcaTheme.surface, in: Circle())
                    .frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain).accessibilityLabel(L("닫기", "Close"))
            .accessibilityIdentifier("sync.close")
        }
        .foregroundStyle(ArcaTheme.ink)
        .padding(.horizontal, 12).padding(.top, 10)
    }

    @ViewBuilder private var stepBody: some View {
        switch center.step {
        case .authorize: authorize
        case .repository: repository
        case .done: done
        }
    }

    // Connect
    @ViewBuilder private var authorize: some View {
        if !center.canAuthorize {
            SyncPage(title: SyncCopy.authorizationUnavailable, subtitle: SyncCopy.authorizationUnavailableDetail,
                     button: L("닫기", "Close"), buttonID: "sync.unavailable.close") {
                dismiss()
            } accessory: { EmptyView() }
        } else if let code = center.deviceCode {
            // The one thing only the person can do: approve on GitHub.
            SyncPage(title: L("GitHub에서 승인해 주세요", "Approve on GitHub"),
                     button: L("GitHub 열기", "Open GitHub"), buttonID: "sync.openGitHub") {
                ArcaClipboard.copy(code.userCode)
                openURL(code.verificationURL)
            } accessory: {
                HStack(spacing: 12) {
                    Text(code.userCode)
                        .font(.system(size: 30, weight: .semibold, design: .monospaced))
                        .tracking(3)
                        .lineLimit(1).minimumScaleFactor(0.6)
                        .textSelection(.enabled)
                    // Already on the clipboard; the glyph says so without a word.
                    Image(systemName: "doc.on.doc.fill")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(ArcaTheme.mute)
                        .accessibilityLabel(L("복사됨", "Copied"))
                }
                    .task(id: code.userCode) { ArcaClipboard.copy(code.userCode) }
                    .padding(.vertical, 12).padding(.leading, 22).padding(.trailing, 16)
                    .padding(.top, 8)
                    .background(ArcaTheme.surface3, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(ArcaTheme.line2, lineWidth: 1))
                    .accessibilityIdentifier("sync.userCode")
            }
        } else {
            SyncPage(title: center.problem.map(SyncCopy.short) ?? L("모든 기기에서 같은 노트", "Your notes, on every device"),
                     button: center.problem == nil ? L("GitHub로 계속", "Continue with GitHub") : L("다시 시도", "Try again"),
                     buttonMark: center.problem == nil ? .github : nil,
                     buttonID: "sync.authorize", busy: center.busy == .starting) {
                Task { await center.startAuthorization() }
            } accessory: {
                Text(L("회의 노트와 받아쓰기는 GitHub 비공개 저장소에 자동으로 동기화돼요. 녹음 파일은 직접 보낼 때만 올라가요.",
                       "Meeting notes and transcripts sync automatically to a private GitHub repository. Audio uploads only when you send a recording."))
                    .arcaTypography(size: 15, lineHeight: 21)
                    .foregroundStyle(ArcaTheme.dim)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("sync.dataDisclosure")
            }
        }
    }

    @ViewBuilder private var repository: some View {
        let hasRepositories = !center.repositories.isEmpty
        let selected = center.repositories.first { $0.id == center.candidate.lowercased() }
        SyncPage(title: center.problem.map(SyncCopy.short) ?? L("저장소 확인", "Confirm repository"),
                 subtitle: repositoryInstructions,
                 button: hasRepositories ? L("이 저장소 연결", "Connect this repository") : L("목록 새로고침", "Refresh list"),
                 buttonID: hasRepositories ? "sync.repo.confirm" : "sync.repo.refresh",
                 busy: center.busy != .none, enabled: !hasRepositories || selected != nil) {
            Task {
                if hasRepositories { await center.confirmRepository() }
                else { await center.chooseRepository() }
            }
        } accessory: {
            if hasRepositories {
                ScrollView { repoRows }
                    .scrollBounceBehavior(.basedOnSize)
                    .disabled(center.busy != .none)
                if let selected {
                    let visibility = selected.isPrivate ? L("비공개", "Private") : L("공개", "Public")
                    Text("\(selected.fullName) · \(visibility)")
                        .arcaTypography(size: 14, lineHeight: 18, weight: .semibold)
                        .foregroundStyle(ArcaTheme.ink)
                        .padding(.top, 8)
                        .accessibilityIdentifier("sync.repo.selection")
                }
            } else if center.busy == .loading {
                ProgressView().controlSize(.small)
            }
            if center.busy == .none && (!hasEligibleRepository || center.problem == .notFound || center.problem == .forbidden) {
                Link(L("GitHub 앱 권한 관리", "Manage app access on GitHub"),
                     destination: URL(string: "https://github.com/settings/installations")!)
                    .padding(.top, 8)
                    .accessibilityIdentifier("sync.repo.manageAccess")
            }
        } link: {
            if center.busy == .none {
                HStack(spacing: 14) {
                    if center.login != nil {
                        SyncTextLink(title: L("새 비공개 저장소", "New private repository"), id: "sync.repo.new") { creatingRepo = true }
                    }
                    if hasRepositories {
                        SyncTextLink(title: L("목록 새로고침", "Refresh list"), id: "sync.repo.reload") {
                            Task { await center.chooseRepository() }
                        }
                    }
                }
            }
        }
    }

    private var hasEligibleRepository: Bool {
        center.repositories.contains { $0.isPrivate && $0.canPush }
    }

    private var repositoryInstructions: String {
        if let expected = center.connection?.expectedRepo, !expected.isEmpty {
            return L("다른 기기에서 쓰는 저장소: \(expected)", "Repository on your other device: \(expected)")
        }
        if !hasEligibleRepository || center.problem == .notFound || center.problem == .forbidden {
            return L("GitHub 앱에 비공개 저장소 하나의 읽기 및 쓰기를 허용하세요.",
                     "Grant the GitHub app read and write access to one private repository.")
        }
        return L("비공개 저장소를 고르세요. 노트를 동기화하려면 읽기와 쓰기 권한이 필요해요.",
                 "Choose one private repository. Sync requires read and write access.")
    }

    private var repoRows: some View {
        VStack(spacing: 8) {
            ForEach(center.repositories) { repo in
                SyncRepoRow(repo: repo, selected: repo.id == center.candidate.lowercased(),
                            expected: center.connection?.expectedRepo?.lowercased() == repo.id) {
                    center.candidate = repo.fullName
                }
            }
        }
    }

    // Done
    @ViewBuilder private var done: some View {
        if center.status.canTransfer {
            SyncPage(title: L("다 됐어요", "All set"), button: L("완료", "Done"), buttonID: "sync.done") {
                dismiss()
            } accessory: { EmptyView() }
        } else {
            // Only after the silent retries gave up: one line, one button.
            let next = center.status.nextAction
            SyncPage(title: center.problem.map(SyncCopy.short) ?? SyncCopy.headline(center.status),
                     button: next == .reconnect ? L("다시 연결", "Reconnect") : L("다시 시도", "Try again"),
                     buttonID: "sync.retry") {
                switch next {
                case .reconnect: center.advance(to: .authorize)
                case .chooseRepository: center.advance(to: .repository)
                default: Task { await center.retry() }
                }
            } accessory: { EmptyView() }
        }
    }
}

private struct SyncCreateRepoSheet: View {
    let center: SyncCenter
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 18) {
            Text(L("새 저장소 이름", "Name the new repo"))
                .arcaTypography(size: 22, lineHeight: 28, weight: .bold, tracking: -0.4)
            HStack(spacing: 6) {
                Text((center.login ?? L("내 계정", "you")) + " /").foregroundStyle(ArcaTheme.dim).fixedSize()
                TextField("arca-sync", text: Binding(get: { center.newRepoName }, set: { center.newRepoName = $0 }))
                    .textFieldStyle(.plain)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif
                    .accessibilityIdentifier("sync.repo.name")
            }
            .font(ArcaFont.font(16))
            .padding(.horizontal, 14).frame(minHeight: 48)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            if let problem = center.problem {
                Text(problem.localizedDescription).arcaTypography(size: 14, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
                if problem == .creationNotAllowed {
                    Link(L("GitHub에서 직접 만들기", "Create it yourself on GitHub"),
                         destination: URL(string: "https://github.com/new")!)
                    Text(L("비공개로 만들고 GitHub 앱에 저장소 하나만 허용한 다음, 돌아와 목록을 새로고침하세요.",
                           "Make it private, grant the GitHub app access to only that repository, then return and refresh the list."))
                        .arcaTypography(size: 14, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                }
            }
            Spacer(minLength: 0)
            SyncPrimaryButton(title: L("비공개로 만들기", "Create private repo"), busy: center.busy == .creating,
                              enabled: center.login != nil && !center.newRepoName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty) {
                Task {
                    await center.createRepository()
                    if center.problem == nil { dismiss() }
                }
            }
            .accessibilityIdentifier("sync.repo.create")
            SyncTextLink(title: L("취소", "Cancel"), id: "sync.repo.cancel") { dismiss() }
        }
        .padding(22)
        .background(ArcaTheme.bg.ignoresSafeArea())
        .foregroundStyle(ArcaTheme.ink)
        .presentationDetents([.height(380)])
        #if os(macOS)
        .frame(width: 420, height: 380)
        #endif
    }
}

private struct SyncRepoRow: View {
    let repo: GitHubSyncClient.Repository
    let selected: Bool
    let expected: Bool
    let select: () -> Void

    var body: some View {
        Button(action: select) {
            HStack(spacing: 12) {
                Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                    .font(.system(size: 18)).foregroundStyle(selected ? ArcaTheme.ember : ArcaTheme.mute)
                Text(repo.fullName).arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 6)
                if expected { SyncChip(text: L("다른 기기와 같아요", "Same as other device"), tone: .good) }
                if !repo.canPush { SyncChip(text: L("읽기 전용", "Read-only"), tone: .attention) }
                if repo.isPrivate {
                    Image(systemName: "lock").foregroundStyle(ArcaTheme.dim)
                        .accessibilityLabel(L("비공개", "Private"))
                } else {
                    SyncChip(text: L("공개", "Public"), tone: .attention, symbol: "globe")
                }
            }
            .padding(.horizontal, 14).frame(minHeight: 52)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(selected ? ArcaTheme.ember : .clear, lineWidth: 1.5))
            .contentShape(RoundedRectangle(cornerRadius: 16))
        }
        .buttonStyle(.plain)
        .foregroundStyle(ArcaTheme.ink)
        .accessibilityIdentifier("sync.repo.\(repo.fullName)")
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }
}

struct SyncQRCode: View {
    let text: String

    var body: some View {
        if let image = Self.image(for: text) {
            image.interpolation(.none).resizable().scaledToFit()
        } else {
            Color.clear
        }
    }

    static func image(for text: String) -> Image? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage?.transformed(by: CGAffineTransform(scaleX: 10, y: 10)),
              let cg = CIContext().createCGImage(output, from: output.extent) else { return nil }
        return Image(decorative: cg, scale: 1)
    }
}

// MARK: - Recording audio

/// The Library shows transfer failures without making a request from each row.
struct LibraryAudioChip: View {
    let session: RecordingSession
    @State private var center = SyncCenter.shared

    var body: some View {
        switch center.libraryChip(for: session) {
        case .downloadFailed:
            SyncChip(text: L("가져오기 실패", "Download failed"), tone: .attention, symbol: "exclamationmark.triangle")
        case .uploadFailed:
            SyncChip(text: L("보내기 실패", "Send failed"), tone: .attention, symbol: "exclamationmark.triangle")
        case .tooLarge:
            SyncChip(text: L("90MB 넘음", "Over 90 MB"), tone: .attention, symbol: "exclamationmark.triangle")
        default:
            EmptyView()
        }
    }
}

struct RecordingAudioTransferCard: View {
    let session: RecordingSession
    let hasLocalAudio: Bool
    @State private var center = SyncCenter.shared

    private struct RemoteLookup: Equatable {
        let recording: String
        let connectionRevision: Int
        let connected: Bool
        let needsAudio: Bool
    }

    var body: some View {
        let availability = center.availability(for: session, hasLocalAudio: hasLocalAudio)
        let lookup = RemoteLookup(recording: session.directoryName, connectionRevision: center.connectionRevision,
                                  connected: center.status.canTransfer,
                                  needsAudio: !hasLocalAudio && SyncCenter.expectsAudio(session))
        Group {
            if let content = Self.content(availability) {
                HStack(spacing: 10) {
                    Image(systemName: content.symbol)
                        .font(.system(size: 14, weight: .medium))
                        .foregroundStyle(content.tone == .attention ? ArcaTheme.ember : ArcaTheme.dim)
                    Text(content.title).arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.vertical, 6)
                    Spacer(minLength: 6)
                    action(availability)
                }
                .padding(.leading, 16).padding(.trailing, 8).frame(minHeight: 56)
                .background(content.tone == .attention ? ArcaTheme.ember.opacity(0.10) : ArcaTheme.surface,
                            in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("recording.audioCard")
            }
        }
        .task(id: lookup) {
            // This checks the listing, not the audio files.
            if lookup.connected && lookup.needsAudio { await center.checkRemote(session) }
        }
    }

    @ViewBuilder private func action(_ availability: AudioAvailability) -> some View {
        switch availability.nextAction {
        case .connect:
            SyncPrimaryButton(title: L("동기화 설정", "Set up sync"), compact: true) { center.beginSetup() }
                .accessibilityIdentifier("recording.setupSync")
        case .download, .retryDownload:
            // Unknown availability is checked on open; the explicit action
            // still works when that check failed or is still running.
            SyncPrimaryButton(title: L("받기", "Download"), compact: true) {
                if center.status.canTransfer { Task { await center.download(session) } }
                else { center.beginSetup() }
            }
            .accessibilityIdentifier("session-audio-download")
        default:
            EmptyView()
        }
    }

    struct Content { var symbol: String; var title: String; var tone: SyncChipTone }

    static func content(_ availability: AudioAvailability) -> Content? {
        switch availability {
        case .availableLocally, .transcriptOnly:
            return nil
        case .notConfigured:
            return Content(symbol: SyncCopy.otherDeviceSymbol,
                           title: L("이 기기에 녹음이 없어요", "Audio isn’t on this device"), tone: .neutral)
        case .notOnThisDevice:
            return Content(symbol: "arrow.down.circle", title: L("이 기기에 녹음이 없어요", "Audio isn’t on this device"), tone: .neutral)
        case .remoteAudioNotReady:
            return Content(symbol: "clock",
                           title: L("받을 수 있는 오디오가 없어요. 녹음한 기기에서 보내 주세요.",
                                    "Audio isn’t ready to download. Send it from the recording device."), tone: .neutral)
        case .readyToDownload:
            return Content(symbol: "arrow.down.circle", title: L("받을 수 있어요", "Ready to download"), tone: .info)
        case .transferring(let message):
            return Content(symbol: "arrow.triangle.2.circlepath", title: message, tone: .neutral)
        case .downloadFailed(let reason):
            return Content(symbol: "exclamationmark.triangle", title: reason, tone: .attention)
        case .uploadFailed(let reason):
            return Content(symbol: "exclamationmark.triangle", title: reason, tone: .attention)
        case .tooLarge:
            return Content(symbol: "exclamationmark.triangle", title: L("90MB가 넘어 못 보내요", "Over 90 MB, can't send"), tone: .attention)
        }
    }
}

/// Local audio stays local unless this recording's destination is confirmed.
struct RecordingSendButton: View {
    let session: RecordingSession
    @State private var center = SyncCenter.shared
    @State private var confirmingSend = false
    @State private var pending: Destination?

    private struct Destination {
        let repo: String
        let connectionRevision: Int
    }

    var body: some View {
        let sent = center.remoteAudio[session.directoryName] == true
        let title = sent ? L("GitHub에 보내기 완료", "Sent to GitHub") : L("오디오 보내기", "Send audio")
        let transferring: Bool = {
            if case .working? = center.transfers[session.directoryName] { return true }
            return false
        }()
        Button {
            guard center.status.canTransfer, let repo = center.status.repository else {
                center.beginSetup()
                return
            }
            pending = Destination(repo: repo, connectionRevision: center.connectionRevision)
            confirmingSend = true
        } label: {
            Label(title, systemImage: sent ? "checkmark.circle.fill" : "arrow.up.circle")
                .arcaTypography(size: 13, lineHeight: 18, weight: .medium)
                .foregroundStyle(sent ? SettingsStatusColor.success : ArcaTheme.dim)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(transferring || sent)
        .accessibilityIdentifier(sent ? "recording.sent" : "recording.send")
        .alert(L("이 녹음을 보낼까요?", "Send this recording?"), isPresented: $confirmingSend, presenting: pending) { destination in
            Button(L("보내기", "Send")) {
                Task {
                    guard destination.connectionRevision == center.connectionRevision else { return }
                    await center.send(session, to: destination.repo)
                }
            }
            Button(L("취소", "Cancel"), role: .cancel) {}
        } message: { destination in
            Text(L("이 녹음 파일을 GitHub 비공개 저장소 \(destination.repo)에 올려요. 이미 올린 파일은 GitHub 기록에 남을 수 있어요.",
                   "Upload this recording to the private GitHub repository \(destination.repo). It may remain in GitHub history."))
        }
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }
}

/// Presents the setup flow from the app root, so Settings, a recording and a
/// pairing link all open the same sheet.
struct SyncSetupPresenter: ViewModifier {
    @State private var center = SyncCenter.shared

    func body(content: Content) -> some View {
        content
            .sheet(isPresented: Binding(get: { center.showingSetup }, set: { shown in
                center.showingSetup = shown
                if !shown { center.cancelAuthorization() }
            })) {
                SyncSetupFlow(center: center)
            }
    }
}

extension View {
    func syncSetupPresenter() -> some View { modifier(SyncSetupPresenter()) }
}

/// The Settings row: what it is, and the connection chip.
struct SyncSettingsRowLabel: View {
    @State private var center = SyncCenter.shared

    var body: some View {
        let chip = SyncStatusText.chip(center.status)
        HStack(spacing: 10) {
            Label(L("기기 간 동기화", "Sync across devices"), systemImage: "arrow.triangle.2.circlepath")
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            SyncChip(text: chip.0, tone: chip.1)
            #if os(macOS)
            Image(systemName: "chevron.right")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(ArcaTheme.dim)
                .accessibilityHidden(true)
            #endif
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}

/// GitHub's mark, drawn from its 16-unit octicon path in the current ink.
struct GitHubMark: View {
    var body: some View {
        GitHubMarkShape().fill(style: FillStyle(eoFill: true)).accessibilityHidden(true)
    }
}

private struct GitHubMarkShape: Shape {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        let s = min(rect.width, rect.height) / 16
        func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: rect.minX + x * s, y: rect.minY + y * s) }
        p.move(to: pt(8, 0))
        p.addCurve(to: pt(0, 8), control1: pt(3.58, 0), control2: pt(0, 3.58))
        p.addCurve(to: pt(5.47, 15.59), control1: pt(0, 11.54), control2: pt(2.29, 14.53))
        p.addCurve(to: pt(6.02, 15.21), control1: pt(5.87, 15.66), control2: pt(6.02, 15.42))
        p.addCurve(to: pt(6.01, 13.85), control1: pt(6.02, 15.02), control2: pt(6.01, 14.39))
        p.addCurve(to: pt(3.32, 12.9), control1: pt(4, 14.22), control2: pt(3.48, 13.36))
        p.addCurve(to: pt(2.5, 11.77), control1: pt(3.23, 12.67), control2: pt(2.84, 11.96))
        p.addCurve(to: pt(2.49, 11.3), control1: pt(2.22, 11.62), control2: pt(1.82, 11.25))
        p.addCurve(to: pt(3.73, 12.12), control1: pt(3.12, 11.29), control2: pt(3.57, 11.88))
        p.addCurve(to: pt(6.06, 12.76), control1: pt(4.45, 13.33), control2: pt(5.6, 12.99))
        p.addCurve(to: pt(6.57, 11.69), control1: pt(6.13, 12.24), control2: pt(6.34, 11.89))
        p.addCurve(to: pt(2.93, 7.71), control1: pt(4.79, 11.49), control2: pt(2.93, 10.8))
        p.addCurve(to: pt(3.75, 5.56), control1: pt(2.93, 6.84), control2: pt(3.24, 6.12))
        p.addCurve(to: pt(3.83, 3.44), control1: pt(3.67, 5.36), control2: pt(3.39, 4.54))
        p.addCurve(to: pt(6.03, 4.26), control1: pt(3.83, 3.44), control2: pt(4.5, 3.23))
        p.addCurve(to: pt(10.03, 4.26), control1: pt(6.67, 4.08), control2: pt(9.37, 4.08))
        p.addCurve(to: pt(12.23, 3.44), control1: pt(11.56, 3.22), control2: pt(12.23, 3.44))
        p.addCurve(to: pt(12.31, 5.56), control1: pt(12.67, 4.54), control2: pt(12.39, 5.36))
        p.addCurve(to: pt(13.13, 7.71), control1: pt(12.82, 6.12), control2: pt(13.13, 6.83))
        p.addCurve(to: pt(9.48, 11.68), control1: pt(13.13, 10.81), control2: pt(11.26, 11.49))
        p.addCurve(to: pt(10.02, 13.16), control1: pt(9.77, 11.93), control2: pt(10.02, 12.41))
        p.addCurve(to: pt(10.01, 15.21), control1: pt(10.02, 14.24), control2: pt(10.01, 15.11))
        p.addCurve(to: pt(10.56, 15.59), control1: pt(10.01, 15.42), control2: pt(10.16, 15.67))
        p.addCurve(to: pt(16, 8), control1: pt(13.71, 14.53), control2: pt(16, 11.53))
        p.addCurve(to: pt(8, 0), control1: pt(16, 3.58), control2: pt(12.42, 0))
        p.closeSubpath()
        return p
    }
}
