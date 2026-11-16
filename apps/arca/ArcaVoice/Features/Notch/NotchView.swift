#if os(macOS)
import SwiftUI
import ArcaVoiceKit

/// ARCA's menu-bar presence. Idle and recording fit the menu-bar height;
/// active surfaces extend below the physical notch as the chin.
struct NotchView: View {
    let agent: NotchAgent
    let coordinator: RecordingCoordinator
    let geometry: NotchWindowController.NotchGeometry

    @State private var blinkAmount: CGFloat = 1.0
    @State private var breathing = false
    /// "cozy" = eyes peek below the notch; "clean" = invisible until needed.
    @AppStorage("notchStyle") private var notchStyle = "cozy"
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private enum Surface: Equatable {
        case idle, menu, recording, stopping
        case meetingPrompt(String)
        case screenshotPrompt(URL)
        case readingCapture
        case planReady(String)
        case notice(String)
        case celebrate(String)
        case chat
        case dropTarget
        case dashboard
    }

    private var surface: Surface {
        switch coordinator.phase {
        case .recording: return .recording
        case .stopping: return .stopping
        case .idle:
            switch agent.mode {
            case .idle: return .idle
            case .menu: return .menu
            case .meetingPrompt(let label): return .meetingPrompt(label)
            case .screenshotPrompt(let url): return .screenshotPrompt(url)
            case .readingCapture: return .readingCapture
            case .planReady(let offer): return .planReady(offer)
            case .notice(let text): return .notice(text)
            case .celebrate(let title): return .celebrate(title)
            case .chat: return .chat
            case .dropTarget: return .dropTarget
            case .dashboard: return .dashboard
            }
        }
    }

    /// Band surfaces live INSIDE the menu-bar strip (the notch's own height,
    /// flanking it) — they never cover the screen below. Everything else
    /// drops down as a black extension.
    private var isBand: Bool {
        guard geometry.hasNotch else { return false }
        switch surface {
        case .idle, .recording, .stopping: return true
        default: return false
        }
    }

    /// Width of each flank beside the notch for band surfaces.
    private var bandSideWidth: CGFloat {
        switch surface {
        case .recording, .stopping: return 120
        default: return 44
        }
    }

    private var shapeSize: CGSize {
        let notchW = geometry.notchWidth
        let notchH = geometry.hasNotch ? geometry.notchHeight : 0
        if isBand {
            return CGSize(width: notchW + bandSideWidth * 2, height: notchH)
        }
        switch surface {
        case .idle:
            // External displays: a small pill below the menu bar.
            return CGSize(width: 150, height: 30)
        case .menu:
            return CGSize(width: notchW + 250, height: notchH + 52)
        case .recording, .stopping:
            return CGSize(width: notchW + 290, height: notchH + 52)
        case .meetingPrompt:
            return CGSize(width: notchW + 430, height: notchH + 60)
        case .screenshotPrompt:
            return CGSize(width: notchW + 430, height: notchH + 60)
        case .readingCapture, .notice:
            return CGSize(width: notchW + 330, height: notchH + 54)
        case .celebrate:
            return CGSize(width: notchW + 330, height: notchH + 54)
        case .planReady:
            return CGSize(width: notchW + 430, height: notchH + 60)
        case .dropTarget:
            return CGSize(width: notchW + 220, height: notchH + 150)
        case .chat:
            return CGSize(width: 640, height: 520)
        case .dashboard:
            return CGSize(width: notchW + 740, height: 500)
        }
    }

    private var cornerRadius: CGFloat {
        if isBand { return 12 }
        switch surface {
        case .dashboard, .chat: return 26
        default: return 22
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            ZStack(alignment: .top) {
                NotchShape(topFlat: geometry.hasNotch, radius: cornerRadius)
                    .fill(.black)
                    .frame(width: isBand && surface == .idle && notchStyle == "clean"
                           ? geometry.notchWidth : shapeSize.width, height: shapeSize.height)
                if isBand {
                    // The band stays inside the physical menu-bar height.
                    bandContent
                        .transition(.opacity.animation(.easeOut(duration: 0.15)))
                } else {
                    content
                        .padding(.top, geometry.hasNotch ? geometry.notchHeight : 0)
                        .frame(width: shapeSize.width, height: shapeSize.height, alignment: .top)
                        // Let the mouth lead: content fades in a beat after the
                        // shape springs open, and vanishes first on close.
                        .transition(.asymmetric(
                            insertion: .opacity.animation(.easeOut(duration: 0.22).delay(0.1)),
                            removal: .opacity.animation(.easeOut(duration: 0.08))))
                }
            }
            .frame(width: shapeSize.width, height: shapeSize.height, alignment: .top)
            .animation(.spring(duration: 0.38, bounce: 0.26), value: surface)

            Spacer(minLength: 0)
        }
        // Fill the fixed hosting frame exactly so the SwiftUI root size never
        // changes — only the inner shape animates. Prevents the NSHostingView
        // from churning the window's Auto Layout (which crashed AppKit).
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .environment(\.dashboardPresentation, agent.dashboardPresentationChanged)
        .task { await blinkLoop() }
        .onAppear { syncBreathing() }
        .onChange(of: surface) { _, _ in syncBreathing() }
        .onChange(of: reduceMotion) { _, _ in syncBreathing() }
    }

    /// The single place continuous motion on the band is started or stopped.
    ///
    /// Two things went wrong when this logic was split across the view. The
    /// `.working` state — which only means "a background task is running", i.e.
    /// most of a working day — started a `repeatForever` loop on the menu-bar
    /// band, the one surface that is on screen every waking second. And nothing
    /// ever stopped it: leaving `.working` re-ran a `.task(id:)` whose body only
    /// `guard`ed and returned, so the loop outlived its cause and kept
    /// re-rasterizing the band's shadows at display refresh rate for the rest of
    /// the process. macOS logged that as ~52% CPU sustained for three minutes
    /// with ARCA not even frontmost, on battery.
    ///
    /// Same rule `SpiritFace.syncMotion()` already follows: long-lived states
    /// stay still and read through color and shape instead. Only recording —
    /// short, deliberate, and started by the user a second ago — breathes.
    private func syncBreathing() {
        guard surface == .recording, !reduceMotion else {
            // Re-animating with a *non-repeating* curve is what actually retires
            // a repeatForever loop. Assigning the value alone inherits the
            // running animation and keeps the loop alive.
            withAnimation(.easeOut(duration: 0.3)) { breathing = false }
            return
        }
        withAnimation(.easeInOut(duration: 1.0).repeatForever(autoreverses: true)) {
            breathing = true
        }
    }

    // MARK: - Menu-bar band (idle / recording) — vibe-island style

    private var bandMood: ArcaFace.Mood {
        switch surface {
        case .recording: return .listening
        case .stopping: return .thinking
        default:
            switch idleState {
            case .zone: return .zone
            case .working: return .working
            case .plain: return .idle
            }
        }
    }

    private var bandContent: some View {
        HStack(spacing: 0) {
            // Left flank: ARCA sits right up against the notch's left edge.
            HStack {
                Spacer(minLength: 0)
                if !(notchStyle == "clean" && surface == .idle) {
                    // A low-rate living companion, even when another app is focused.
                    ArcaPet(size: 26,
                            mood: PetMood(bandMood),
                            desktopCompanion: true)
                        .contentShape(Circle())
                        .onTapGesture { agent.hoverOpen() }
                        .arcaInteractiveCursor()
                        .padding(.trailing, 6)
                }
            }
            .frame(width: bandSideWidth)

            // The physical notch — dead pixels, draw nothing.
            Color.clear
                .frame(width: geometry.notchWidth)
                .contentShape(Rectangle())
                .onTapGesture { agent.hoverOpen() }
                .arcaInteractiveCursor()

            // Right flank: live details in a legible pill.
            HStack {
                rightBandDetails
                Spacer(minLength: 0)
            }
            .frame(width: bandSideWidth)
        }
        .frame(height: geometry.notchHeight)
    }

    @ViewBuilder
    private var rightBandDetails: some View {
        switch surface {
        case .recording:
            HStack(spacing: 7) {
                Circle().fill(.white.opacity(0.6))
                    .frame(width: 5, height: 5)
                if let startedAt = coordinator.startedAt {
                    Text(startedAt, style: .timer)
                        .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                        .monospacedDigit()
                        .foregroundStyle(ArcaTheme.ink)
                }
                Button {
                    agent.stopRecording()
                } label: {
                    RoundedRectangle(cornerRadius: 1.5)
                        .fill(.white)
                        .frame(width: 7, height: 7)
                        .frame(width: 18, height: 18)
                        .background(.white.opacity(0.16), in: Circle())
                }
                .buttonStyle(.arcaPress)
                .accessibilityLabel(L("녹음 멈추기", "Stop recording"))
            }
            .padding(.leading, 10)
        case .stopping:
            Text(L("마무리하는 중이에요", "Wrapping up"))
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .foregroundStyle(ArcaTheme.dim)
                .padding(.horizontal, 8).padding(.vertical, 3)
                .background(.black.opacity(0.85), in: Capsule())
                .padding(.leading, 6)
        default:
            switch idleState {
            case .working:
                Circle().fill(ArcaTheme.ember)
                    .frame(width: 6, height: 6)
                    .opacity(breathing ? 0.4 : 1)
                    .padding(.leading, 8)
            case .zone:
                Image(systemName: "moon.fill")
                    .font(.system(size: 9))
                    .foregroundStyle(ArcaFace.zoneViolet)
                    .padding(.leading, 8)
            case .plain:
                EmptyView()
            }
        }
    }

    @ViewBuilder
    private var content: some View {
        switch surface {
        case .idle:
            // External-display pill only (band handles notched displays).
            idleEyes
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                .contentShape(Rectangle())
                .onTapGesture { agent.hoverOpen() }
                .arcaInteractiveCursor()

        case .menu:
            HStack(spacing: 10) {
                miniFace(happy: false)
                Spacer()
                chipButton(L("녹음하기", "Record"), icon: "mic.fill", prominent: true) {
                    agent.startRecordingFromMenu()
                }
                chipButton(L("앱 열기", "Open app"), icon: "rectangle.on.rectangle") {
                    agent.openApp()
                }
            }
            .padding(.horizontal, 16)

        case .recording, .stopping:
            HStack(spacing: 12) {
                ArcaPet(size: 30, mood: .listening, desktopCompanion: true)
                if surface == .stopping {
                    Text(L("마무리하는 중이에요", "Wrapping up"))
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                        .foregroundStyle(ArcaTheme.dim)
                } else {
                    if let startedAt = coordinator.startedAt {
                        Text(startedAt, style: .timer)
                            .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                            .monospacedDigit()
                            .foregroundStyle(ArcaTheme.ink)
                    }
                }
                Spacer()
                if surface == .recording {
                    Button {
                        agent.stopRecording()
                    } label: {
                        Image(systemName: "stop.fill")
                            .font(.system(size: 13, weight: .bold))
                            .foregroundStyle(.white)
                            .frame(width: 30, height: 30)
                            .background(ArcaTheme.surface, in: Circle())
                    }
                    .buttonStyle(.arcaPress)
                }
            }
            .padding(.horizontal, 16)

        case .meetingPrompt(let label):
            promptRow(
                icon: "waveform.badge.mic", tint: ArcaTheme.ember,
                title: L("\(label) 회의가 시작됐어요", "A \(label) call just started"),
                subtitle: L("녹음하면 양쪽 목소리를 따로 담아요.",
                            "Recording captures both sides separately."),
                acceptTitle: L("녹음하기", "Record"), onAccept: { agent.acceptMeeting() },
                onDismiss: { agent.dismissMeeting() })

        case .screenshotPrompt(let url):
            promptRow(
                icon: "camera.viewfinder", tint: ArcaTheme.o1,
                title: L("새 스크린샷", "New screenshot"),
                subtitle: L("읽고 실행 계획을 만들 수 있어요.",
                            "I can read it and draft an action plan."),
                acceptTitle: L("읽기", "Read it"), onAccept: { agent.acceptScreenshot(url) },
                onDismiss: { agent.dismissScreenshot() })

        case .readingCapture:
            HStack(spacing: 12) {
                ProgressView().controlSize(.small).tint(.white)
                Text(L("읽는 중이에요", "Reading"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .foregroundStyle(ArcaTheme.ink)
                Spacer()
            }
            .padding(.horizontal, 18)

        case .planReady(let offer):
            promptRow(
                icon: "sparkles", tint: SettingsStatusColor.success,
                title: offer, titleIsMarkdown: true,
                subtitle: L("실행 계획을 저장했어요.", "Action plan saved."),
                acceptTitle: L("열기", "Open"), onAccept: { agent.openPlan() },
                onDismiss: { agent.dismissScreenshot() })

        case .celebrate(let title):
            HStack(spacing: 10) {
                ArcaPet(size: 30, mood: .done)
                Image(systemName: "sparkles")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(ArcaTheme.ember)
                    .symbolEffect(.bounce, options: .repeat(2))
                Text(L("끝났어요: \(title)", "Done: \(title)"))
                    .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(1)
                Spacer()
            }
            .padding(.horizontal, 16)

        case .notice(let text):
            HStack(spacing: 10) {
                miniFace(happy: false)
                Text(text)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .medium)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(2)
                Spacer()
            }
            .padding(.horizontal, 16)

        case .dropTarget:
            VStack(spacing: 8) {
                miniFace(happy: true)
                RoundedRectangle(cornerRadius: 12)
                    .strokeBorder(style: StrokeStyle(lineWidth: 2, dash: [6, 4]))
                    .foregroundStyle(.white.opacity(0.5))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .overlay {
                        VStack(spacing: 4) {
                            Image(systemName: "photo.badge.plus")
                                .font(.title2)
                            Text(L("여기에 놓아주세요", "Drop it here"))
                                .arcaTypography(size: 13, lineHeight: 18)
                        }
                        .foregroundStyle(ArcaTheme.dim)
                    }
                    .padding(.horizontal, 14)
                    .padding(.bottom, 12)
            }
            .padding(.top, 6)

        case .chat:
            if let chat = agent.chat {
                ChatPanel(chat: chat, onClose: { agent.closeChat() })
                    .padding(.top, geometry.hasNotch ? 2 : 6)
            }

        case .dashboard:
            DashboardView(agent: agent)
                .padding(.top, geometry.hasNotch ? 2 : 8)
        }
    }

    // MARK: - Pieces

    /// What ARCA is up to right now — the idle eyes wear it.
    private enum IdleState { case plain, working, zone }

    private var idleState: IdleState {
        if AppServices.shared.zone.isActive { return .zone }
        if TaskEngine.shared.runningCount > 0 { return .working }
        return .plain
    }

    private var eyeFill: LinearGradient {
        LinearGradient(colors: [ArcaFace.eyeTop, ArcaFace.eyeBottom],
                       startPoint: .top, endPoint: .bottom)
    }

    private var idleEyes: some View {
        ArcaPet(size: 30, mood: PetMood(bandMood), desktopCompanion: true)
            .frame(height: geometry.hasNotch ? 22 : 30)
    }

    private func miniFace(happy: Bool) -> some View {
        ArcaPet(size: 30, mood: happy ? .done : .idle, desktopCompanion: true)
    }

    private func promptRow(icon: String, tint: Color, title: String, titleIsMarkdown: Bool = false, subtitle: String,
                           acceptTitle: String, onAccept: @escaping () -> Void,
                           onDismiss: @escaping () -> Void) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon)
                .font(.system(size: 17, weight: .medium))
                .frame(width: 20, height: 20)
                .foregroundStyle(tint)
            VStack(alignment: .leading, spacing: 0) {
                (titleIsMarkdown
                    ? Text(MarkdownInlineText.attributed(title, tint: ArcaTheme.link, allowsLinks: false))
                    : Text(title))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(1)
                Text(subtitle)
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.dim)
                    .lineLimit(1)
            }
            Spacer()
            chipButton(L("나중에 할게요", "Later"), icon: nil) { onDismiss() }
            chipButton(acceptTitle, icon: nil, prominent: true) { onAccept() }
        }
        .padding(.leading, 18)
        .padding(.trailing, 16)
        .frame(height: 60)
    }

    private func chipButton(_ title: String, icon: String?, prominent: Bool = false,
                            action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 4) {
                if let icon {
                    Image(systemName: icon).font(.system(size: 10, weight: .bold))
                }
                Text(title)
                    .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
            }
            .padding(.horizontal, 14)
            .frame(height: 32)
            .background(prominent ? ArcaTheme.ink : ArcaTheme.surface, in: Capsule())
            .foregroundStyle(prominent ? ArcaTheme.bg : ArcaTheme.ink)
        }
        .buttonStyle(.arcaPress)
    }

    private func blinkLoop() async {
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(Double.random(in: 2.5...4.5)))
            guard surface == .idle || surface == .menu else { continue }
            withAnimation(.easeIn(duration: 0.08)) { blinkAmount = 0.1 }
            try? await Task.sleep(for: .milliseconds(110))
            withAnimation(.easeOut(duration: 0.12)) { blinkAmount = 1.0 }
        }
    }
}

/// The notch extension: flat top (merges with the physical notch), rounded
/// bottom corners. On external displays it becomes a fully rounded pill.
private struct NotchShape: Shape {
    let topFlat: Bool
    let radius: CGFloat

    func path(in rect: CGRect) -> Path {
        let radius = min(radius, rect.height / 2)
        if topFlat {
            var path = Path()
            path.move(to: CGPoint(x: rect.minX, y: rect.minY))
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY - radius))
            path.addQuadCurve(to: CGPoint(x: rect.maxX - radius, y: rect.maxY),
                              control: CGPoint(x: rect.maxX, y: rect.maxY))
            path.addLine(to: CGPoint(x: rect.minX + radius, y: rect.maxY))
            path.addQuadCurve(to: CGPoint(x: rect.minX, y: rect.maxY - radius),
                              control: CGPoint(x: rect.minX, y: rect.maxY))
            path.closeSubpath()
            return path
        } else {
            return Path(roundedRect: rect, cornerRadius: radius)
        }
    }
}

private struct MiniHappyArc: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.minX, y: rect.maxY))
        path.addQuadCurve(to: CGPoint(x: rect.maxX, y: rect.maxY),
                          control: CGPoint(x: rect.midX, y: rect.minY - rect.height * 0.4))
        return path
    }
}
private struct DashboardPresentationKey: EnvironmentKey {
    static let defaultValue: @MainActor @Sendable (UUID, Bool) -> Void = { _, _ in }
}

extension EnvironmentValues {
    var dashboardPresentation: @MainActor @Sendable (UUID, Bool) -> Void {
        get { self[DashboardPresentationKey.self] }
        set { self[DashboardPresentationKey.self] = newValue }
    }
}

private struct NotchDashboardPresentation: ViewModifier {
    let isPresented: Bool
    @Environment(\.dashboardPresentation) private var changed
    @State private var id = UUID()

    func body(content: Content) -> some View {
        content.onChange(of: isPresented, initial: true) { _, presented in
            changed(id, presented)
        }
        .onDisappear { changed(id, false) }
    }
}

extension View {
    func notchDashboardPresentation(isPresented: Bool) -> some View {
        modifier(NotchDashboardPresentation(isPresented: isPresented))
    }
}

#endif
