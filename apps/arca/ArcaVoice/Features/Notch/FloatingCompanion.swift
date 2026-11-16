#if os(macOS)
import AppKit
import SwiftUI
import ArcaVoiceKit

/// ARCA off the notch: a small always-on-top orb you can drag anywhere, with
/// a pill of two actions on hover (record, chat). Clicking the face opens the
/// chat in its own window. During the first-run tour the same orb flies to
/// each place in the app and explains it in a speech bubble — the guide is
/// the companion, not a card.
@MainActor
final class FloatingCompanionController {
    static let enabledKey = "floatingCompanion"
    private static let frameKey = "floatingCompanionFrame"

    private let panel: NSPanel
    private let idleSize = NSSize(width: 220, height: 130)
    private let tourSize = NSSize(width: 620, height: 210)
    private var restingOrigin: NSPoint?
    private var tourPetOffset: CGFloat = 0
    private var tourAnchor: CGRect?
    private var placedTourIndex: Int?

    init(services: AppServices) {
        panel = NSPanel(contentRect: NSRect(origin: .zero, size: idleSize),
                        styleMask: [.borderless, .nonactivatingPanel],
                        backing: .buffered, defer: false)
        panel.level = .floating
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.isMovableByWindowBackground = true
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.becomesKeyOnlyIfNeeded = true

        let hosting = NSHostingView(rootView: FloatingOrbView(
            services: services, tour: TourDirector.shared,
            onTourPetOffsetChange: { [weak self] offset in
                guard let self, self.tourPetOffset != offset else { return }
                self.tourPetOffset = offset
                guard TourDirector.shared.isActive,
                      self.placedTourIndex == TourDirector.shared.index,
                      let anchor = self.tourAnchor else { return }
                self.fly(to: anchor)
            }
        ))
        hosting.frame = NSRect(origin: .zero, size: idleSize)
        hosting.wantsLayer = true
        hosting.layer?.backgroundColor = NSColor.clear.cgColor
        panel.contentView = hosting

        if let saved = UserDefaults.standard.string(forKey: Self.frameKey) {
            panel.setFrameOrigin(NSPointFromString(saved))
        } else if let screen = NSScreen.main {
            let frame = screen.visibleFrame
            panel.setFrameOrigin(NSPoint(x: frame.maxX - idleSize.width - 16, y: frame.maxY - idleSize.height - 60))
        }
        panel.orderFrontRegardless()

        NotificationCenter.default.addObserver(forName: NSWindow.didMoveNotification, object: panel, queue: .main) { [weak self, weak panel] _ in
            guard let self, let panel, !TourDirector.shared.isActive else { return }
            UserDefaults.standard.set(NSStringFromPoint(panel.frame.origin), forKey: Self.frameKey)
        }

        TourDirector.shared.onMove = { [weak self] anchor in self?.fly(to: anchor) }
        TourDirector.shared.onEnd = { [weak self] in self?.settle() }
    }

    func close() { panel.orderOut(nil) }

    /// Tour: grow to fit the bubble and glide so the orb sits just right of `anchor` (screen coords).
    private func fly(to anchor: CGRect?) {
        tourAnchor = anchor
        placedTourIndex = TourDirector.shared.index
        if restingOrigin == nil { restingOrigin = panel.frame.origin }
        panel.isMovableByWindowBackground = false
        var target = NSRect(origin: panel.frame.origin, size: tourSize)
        if let anchor {
            // AppKit's Y grows upward; raise the panel by the bottom-aligned pet's offset.
            target.origin = NSPoint(x: anchor.maxX + 6,
                                    y: anchor.midY - tourSize.height / 2 + tourPetOffset)
        } else if let screen = NSScreen.main {
            target.origin = NSPoint(x: screen.visibleFrame.midX - tourSize.width / 2, y: screen.visibleFrame.midY)
        }
        if let screen = NSScreen.main {
            let v = screen.visibleFrame
            target.origin.x = min(max(target.origin.x, v.minX + 8), v.maxX - tourSize.width - 8)
            target.origin.y = min(max(target.origin.y, v.minY + 8), v.maxY - tourSize.height - 8)
        }
        (panel.contentView as? NSHostingView<FloatingOrbView>)?.frame = NSRect(origin: .zero, size: tourSize)
        NSAnimationContext.runAnimationGroup { context in
            context.duration = 0.55
            context.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            panel.animator().setFrame(target, display: true)
        }
        panel.orderFrontRegardless()
    }

    /// Tour over: back to the small orb where it was resting.
    private func settle() {
        tourAnchor = nil
        placedTourIndex = nil
        let origin = restingOrigin ?? panel.frame.origin
        restingOrigin = nil
        let target = NSRect(origin: origin, size: idleSize)
        NSAnimationContext.runAnimationGroup({ context in
            context.duration = 0.45
            panel.animator().setFrame(target, display: true)
        }, completionHandler: { [weak self] in
            Task { @MainActor in
                guard let self else { return }
                (self.panel.contentView as? NSHostingView<FloatingOrbView>)?.frame = NSRect(origin: .zero, size: self.idleSize)
                self.panel.isMovableByWindowBackground = true
            }
        })
    }
}

/// Drives the first-run tour: which step is showing, where the orb should be,
/// what it says. Owned by the floating companion; fed anchors by the home.
@MainActor
@Observable
final class TourDirector {
    static let shared = TourDirector()

    struct Step {
        let section: ArcaSection?
        let title: String
        let body: String
        let cta: String?
    }

    private(set) var isActive = false
    private(set) var index = 0
    private(set) var steps: [Step] = []
    var onMove: ((CGRect?) -> Void)?
    var onEnd: (() -> Void)?
    private var anchorFor: ((ArcaSection?) -> CGRect?)?
    private var onFocus: ((ArcaSection?) -> Void)?
    private var onRecord: (() -> Void)?

    var current: Step? { isActive && index < steps.count ? steps[index] : nil }
    var isLast: Bool { index >= steps.count - 1 }

    func start(steps: [Step], anchorFor: @escaping (ArcaSection?) -> CGRect?,
               onFocus: @escaping (ArcaSection?) -> Void, onRecord: @escaping () -> Void) {
        self.steps = steps
        self.anchorFor = anchorFor
        self.onFocus = onFocus
        self.onRecord = onRecord
        index = 0
        isActive = true
        place()
    }

    func next() {
        guard index + 1 < steps.count else { finish(); return }
        index += 1
        place()
    }

    func skip() { finish() }

    func startRecordingAndFinish() {
        finish()
        onRecord?()
    }

    /// Anchors move with the window; re-place after layout settles.
    func refreshPlacement() { if isActive { place() } }

    private func place() {
        guard let step = current else { return }
        onFocus?(step.section)
        // Let the sidebar highlight/scroll land before measuring.
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(120))
            onMove?(anchorFor?(step.section))
        }
    }

    private func finish() {
        AccountDefaults.set(true, for: CompanionTour.doneKey)
        isActive = false
        onFocus?(nil)
        onEnd?()
    }
}

private struct FloatingOrbView: View {
    private static let tourPetSize: CGFloat = 68

    @Bindable var services: AppServices
    @Bindable var tour: TourDirector
    let onTourPetOffsetChange: (CGFloat) -> Void
    @State private var hovering = false

    private var isRecording: Bool { services.coordinator.phase != .idle }

    var body: some View {
        if tour.isActive, let step = tour.current {
            HStack(alignment: .bottom, spacing: 10) {
                orb(size: Self.tourPetSize)
                FloatingTourBubble(
                    step: step,
                    stepCount: tour.steps.count,
                    index: tour.index,
                    isLast: tour.isLast,
                    onSkip: { tour.skip() },
                    onRecord: { tour.startRecordingAndFinish() },
                    onNext: { tour.next() }
                )
                .frame(width: 420)
            }
            .onGeometryChange(for: CGFloat.self) { geometry in
                (geometry.size.height - Self.tourPetSize) / 2
            } action: { offset in
                onTourPetOffsetChange(offset)
            }
            .padding(12)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        } else {
            HStack(spacing: 10) {
                if hovering {
                    FloatingHoverPill(
                        isRecording: isRecording,
                        onRecord: {
                            if isRecording { services.stopRecording() } else { services.startRecording() }
                        },
                        onChat: {
                            NotificationCenter.default.post(name: .arcaOpenChatWindow, object: nil)
                        }
                    )
                    .transition(.move(edge: .trailing).combined(with: .opacity))
                }
                orb(size: 76)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
            .padding(.trailing, 22)
            .onHover { inside in withAnimation(.spring(duration: 0.28)) { hovering = inside } }
            .animation(.spring(duration: 0.28), value: hovering)
        }
    }

    private func orb(size: CGFloat) -> some View {
        Button {
            NotificationCenter.default.post(name: .arcaOpenChatWindow, object: nil)
        } label: {
            ArcaPet(size: size,
                    mood: isRecording ? .listening : (tour.isActive ? .excited : .idle),
                    level: services.coordinator.micLevel, desktopCompanion: true)
                .frame(width: size, height: size)
        }
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
        .help(L("눌러서 대화하고, 끌어서 옮겨요", "Click to talk, drag to move"))
        .contextMenu {
            Button(L("채팅 열기", "Open chat")) { NotificationCenter.default.post(name: .arcaOpenChatWindow, object: nil) }
            Button(isRecording ? L("녹음 멈추기", "Stop recording") : L("녹음하기", "Record")) {
                if isRecording { services.stopRecording() } else { services.startRecording() }
            }
            Divider()
            Button(L("숨기기 (설정에서 다시 켤 수 있어요)", "Hide (turn it back on in Settings)")) {
                services.setFloatingCompanion(enabled: false)
            }
        }
    }
}

struct FloatingHoverPill: View {
    let isRecording: Bool
    let onRecord: () -> Void
    let onChat: () -> Void

    var body: some View {
        HStack(spacing: 2) {
            Button(action: onRecord) {
                Image(systemName: isRecording ? "stop.fill" : "waveform")
                    .font(.system(size: isRecording ? 15 : 13, weight: isRecording ? .bold : .heavy))
                    .frame(width: 32, height: 32)
                    .foregroundStyle(isRecording ? ArcaTheme.recording : ArcaTheme.ink)
                    .contentShape(Circle())
            }
            .arcaInteractiveCursor()
            .help(isRecording ? L("녹음 멈추기", "Stop recording") : L("녹음하기", "Record"))
            .accessibilityLabel(isRecording ? L("녹음 멈추기", "Stop recording") : L("녹음하기", "Record"))
            Button(action: onChat) {
                Image(systemName: "keyboard")
                    .font(.system(size: 12, weight: .bold))
                    .frame(width: 32, height: 32)
                    .foregroundStyle(ArcaTheme.ink)
                    .contentShape(Circle())
            }
            .arcaInteractiveCursor()
            .help(L("채팅 열기", "Open chat"))
            .accessibilityLabel(L("채팅 열기", "Open chat"))
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 7)
        .padding(.vertical, 5)
        .arcaGlass(radius: 21, desktop: true)
    }
}

struct FloatingTourBubble: View {
    let step: TourDirector.Step
    let stepCount: Int
    let index: Int
    let isLast: Bool
    let onSkip: () -> Void
    let onRecord: () -> Void
    let onNext: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(step.title)
                .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                .foregroundStyle(ArcaTheme.ink)
                .fixedSize(horizontal: false, vertical: true)
                .frame(minHeight: 22, alignment: .bottom)
            Text(step.body)
                .lineSpacing(1)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 12) {
                HStack(spacing: 4) {
                    ForEach(0..<stepCount, id: \.self) { i in
                        Capsule()
                            .fill(i <= index ? ArcaTheme.ember : ArcaTheme.progressTrack)
                            .frame(width: i == index ? 16 : 6, height: 5)
                    }
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(L("\(stepCount)단계 중 \(index + 1)단계", "Step \(index + 1) of \(stepCount)"))
                Spacer(minLength: 0)
                Button(L("건너뛰기", "Skip"), action: onSkip)
                    .buttonStyle(.plain)
                    .arcaInteractiveCursor()
                    .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                    .foregroundStyle(ArcaTheme.mute)
                if let cta = step.cta {
                    Button(action: onRecord) {
                        Label(cta, systemImage: "waveform")
                            .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                            .padding(.horizontal, 16)
                            .frame(height: 32)
                            .background(ArcaTheme.primaryButton, in: Capsule())
                            .foregroundStyle(ArcaTheme.primaryGlyph)
                    }
                    .buttonStyle(.arcaPress)
                } else {
                    Button(action: onNext) {
                        Text(isLast ? L("완료", "Done") : L("다음", "Next"))
                            .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                            .padding(.horizontal, 16)
                            .frame(height: 32)
                            .background(ArcaTheme.primaryButton, in: Capsule())
                            .foregroundStyle(ArcaTheme.primaryGlyph)
                    }
                    .buttonStyle(.arcaPress)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 14)
        .padding(.bottom, 15)
        .frame(width: 420, alignment: .leading)
        .background {
            let shape = UnevenRoundedRectangle(topLeadingRadius: 22, bottomLeadingRadius: 6,
                                               bottomTrailingRadius: 22, topTrailingRadius: 22,
                                               style: .continuous)
            shape.fill(ArcaTheme.control.opacity(scheme == .dark ? 0.92 : 0.9))
                .background(.ultraThinMaterial, in: shape)
                .overlay(shape.strokeBorder(
                    LinearGradient(colors: scheme == .light
                        ? [ArcaTheme.ink.opacity(0.05), ArcaTheme.ink.opacity(0.13)]
                        : [Color(hex: 0x6A6B6E).opacity(0.75), Color(hex: 0x5E5E60).opacity(0.55)],
                        startPoint: .top, endPoint: .bottom), lineWidth: 1))
                .shadow(color: .black.opacity(scheme == .dark ? 0.20 : 0.05), radius: 2, y: 1)
                .shadow(color: .black.opacity(scheme == .dark ? 0.32 : 0.08), radius: 24, y: 8)
        }
    }
}

extension Notification.Name {
    static let arcaOpenChatWindow = Notification.Name("arca.openChatWindow")
}
#endif
