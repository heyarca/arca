#if os(macOS)
import AVFoundation
import AppKit
import ApplicationServices
import CoreGraphics
import Observation
import SwiftUI
import ArcaVoiceKit

/// Microphone access, read without prompting.
///
/// Separate from the drag flow because the Microphone pane is a plain switch
/// list — there's nothing to drop into it, and unlike the TCC app lists macOS
/// will show its own prompt the first time recording starts.
enum MicrophonePermission {
    static var isGranted: Bool {
        AVCaptureDevice.authorizationStatus(for: .audio) == .authorized
    }

    static var wasDenied: Bool {
        let status = AVCaptureDevice.authorizationStatus(for: .audio)
        return status == .denied || status == .restricted
    }
}

/// The macOS permissions ARCA needs, and what breaks without each one.
///
/// Stated in terms of the feature the user loses rather than the API, because
/// "화면 기록" on its own doesn't tell anyone why a note-taking app wants it.
enum MacPermission: String, CaseIterable, Identifiable, Sendable {
    case screenRecording
    case accessibility
    case microphone

    var id: String { rawValue }

    var title: String {
        switch self {
        case .screenRecording: return L("화면 기록", "Screen Recording")
        case .accessibility: return L("손쉬운 사용", "Accessibility")
        case .microphone: return L("마이크", "Microphone")
        }
    }

    var why: String {
        switch self {
        case .screenRecording:
            return L("켜면 하루 기록, 노치에 올린 화면 읽기, 회의 참석자 이름 인식을 쓸 수 있어요.",
                     "Turn it on for day logs, reading screens you drop on the notch, and catching participant names in calls.")
        case .accessibility:
            return L("켜면 오른쪽 ⌘를 두 번 눌러 지금 화면으로 바로 대화할 수 있어요.",
                     "Turn it on to double-tap right ⌘ and chat about what's on screen.")
        case .microphone:
            return L("켜면 회의와 음성 메모를 녹음할 수 있어요.",
                     "Turn it on to record meetings and voice notes.")
        }
    }

    /// The exact System Settings pane, so nobody has to go hunting.
    var settingsURL: URL? {
        switch self {
        case .screenRecording:
            return URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
        case .accessibility:
            return URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        case .microphone:
            return URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
        }
    }

    /// Whether the pane is an add-an-app list you can drop a bundle into.
    ///
    /// Screen Recording and Accessibility are: they have a `+` that opens a file
    /// picker, which is where people get lost. Microphone is a plain switch list —
    /// there is nothing to drag, so offering a drag would be a lie.
    var acceptsAppDrop: Bool {
        switch self {
        case .screenRecording, .accessibility: return true
        case .microphone: return false
        }
    }

    var isGranted: Bool {
        switch self {
        case .screenRecording: return CGPreflightScreenCaptureAccess()
        case .accessibility: return AXIsProcessTrusted()
        case .microphone: return MicrophonePermission.isGranted
        }
    }

    /// TCC changes for these two usually only take hold on the next launch.
    var needsRelaunchAfterGrant: Bool { acceptsAppDrop }
}

/// Walks the user through a macOS permission by opening the right pane and
/// floating a panel with ARCA's icon in it to drag into the list.
///
/// The drag exists because the `+` button opens a file picker at some arbitrary
/// folder and the user has to know that apps live in `/Applications` — which is
/// the step everyone fails. Dropping the icon skips the whole navigation.
@MainActor
@Observable
final class MacPermissionCoach {
    static let shared = MacPermissionCoach()

    private(set) var active: MacPermission?
    private(set) var grantedJustNow: MacPermission?

    @ObservationIgnored private var panel: NSPanel?
    @ObservationIgnored private var pollTask: Task<Void, Never>?

    /// Opens the pane and floats the drag panel above it.
    func begin(_ permission: MacPermission) {
        guard !permission.isGranted else {
            grantedJustNow = permission
            return
        }
        active = permission
        grantedJustNow = nil

        if let url = permission.settingsURL {
            NSWorkspace.shared.open(url)
        }
        // Microphone is a plain switch list — nothing to drop, so no drag card;
        // the pane is open and we just wait for the switch to flip.
        guard permission.acceptsAppDrop else {
            startPolling(permission)
            return
        }
        // A beat, so the panel lands on top of System Settings rather than being
        // buried by it as it comes forward.
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(600))
            guard active == permission else { return }
            presentPanel(for: permission)
            startPolling(permission)
        }
    }

    func dismiss() {
        pollTask?.cancel()
        pollTask = nil
        panel?.orderOut(nil)
        panel = nil
        active = nil
    }

    /// Relaunches ARCA so a fresh TCC grant actually takes effect.
    func relaunch() {
        let bundleURL = Bundle.main.bundleURL
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        NSWorkspace.shared.openApplication(at: bundleURL, configuration: configuration) { _, _ in
            Task { @MainActor in NSApp.terminate(nil) }
        }
    }

    private func startPolling(_ permission: MacPermission) {
        pollTask?.cancel()
        pollTask = Task { @MainActor [weak self] in
            // Ten minutes is longer than anyone needs, and the panel's close
            // button is always there — this only stops a forgotten poll loop.
            for _ in 0..<600 {
                try? await Task.sleep(for: .seconds(1))
                if Task.isCancelled { return }
                guard permission.isGranted else { continue }
                self?.grantedJustNow = permission
                self?.dismiss()
                return
            }
        }
    }

    private func presentPanel(for permission: MacPermission) {
        panel?.orderOut(nil)

        let content = PermissionDragPanelView(permission: permission).frame(width: 460)
        let hosting = NSHostingView(rootView: content)
        hosting.appearance = NSAppearance(named: .darkAqua)
        hosting.frame = NSRect(x: 0, y: 0, width: 460, height: 250)
        hosting.setFrameSize(NSSize(width: 460, height: hosting.fittingSize.height))

        // Non-activating: the user has to drag OUT of this panel and INTO the
        // System Settings window, so ARCA must never steal focus and push
        // Settings behind it.
        let panel = NSPanel(
            contentRect: hosting.frame,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false)
        panel.level = .statusBar
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        // Dragging the icon must drag the icon, not the card. A movable
        // background swallowed the drag and the whole panel followed the pointer.
        panel.isMovableByWindowBackground = false
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.becomesKeyOnlyIfNeeded = true
        panel.contentView = hosting

        if let screen = NSScreen.main {
            let frame = screen.visibleFrame
            panel.setFrameOrigin(NSPoint(
                x: frame.midX - hosting.frame.width / 2,
                y: frame.minY + 160))
        }
        panel.orderFrontRegardless()
        self.panel = panel
    }
}

/// The floating card: instruction, a draggable ARCA icon, and a way out.
private struct PermissionDragPanelView: View {
    let permission: MacPermission
    @State private var coach = MacPermissionCoach.shared

    private var appName: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String
            ?? Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String
            ?? "Arca"
    }

    var body: some View {
        PermissionCoachCard(permission: permission, appName: appName,
                            appIcon: NSApp.applicationIconImage ?? NSImage(),
                            bundleDirectory: Bundle.main.bundleURL.deletingLastPathComponent().path,
                            onClose: { coach.dismiss() },
                            onDrag: { NSItemProvider(object: Bundle.main.bundleURL as NSURL) })
    }
}

/// Presentation only; the caller supplies the bundle drag and close actions.
struct PermissionCoachCard: View {
    let permission: MacPermission
    let appName: String
    let appIcon: NSImage
    let bundleDirectory: String
    let onClose: () -> Void
    let onDrag: () -> NSItemProvider
    @State private var isDragging = false

    var body: some View {
        ArcaInfoCard(maxWidth: .infinity) {
            HStack(alignment: .top, spacing: 12) {
                ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close"), desktop: true, action: onClose)
                Text(instruction)
                    .arcaTypography(size: 17, lineHeight: 22, weight: .medium)
                    .foregroundStyle(ArcaTheme.ink)
                    .fixedSize(horizontal: false, vertical: true)
            }

            HStack(spacing: 12) {
                Image(nsImage: appIcon)
                    .resizable()
                    .frame(width: 42, height: 42)
                VStack(alignment: .leading, spacing: 2) {
                    Text(appName)
                        .arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                        .foregroundStyle(ArcaTheme.ink)
                    // Identifies the actual build receiving permission, including Debug copies.
                    Text(bundleDirectory)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(ArcaTheme.mute)
                        .lineLimit(1)
                        .truncationMode(.head)
                }
                Spacer(minLength: 0)
                Image(systemName: "arrow.up")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(isDragging ? ArcaTheme.mute : ArcaTheme.dim)
                    .symbolEffect(.pulse, options: .repeating, isActive: !isDragging)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 14))
            .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(ArcaTheme.line))
            .opacity(isDragging ? 0.5 : 1)
            .onDrag {
                isDragging = true
                return onDrag()
            }
            .help(L("이 아이콘을 위 목록으로 끌어다 놓아주세요",
                    "Drag this icon into the list above"))

            Text(L("끌어다 놓을 수 없다면 목록의 +를 누르고 위 경로에서 \(appName)을 골라주세요.",
                   "If dragging doesn't work, click + in the list and pick \(appName) from the path above."))
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
        }
        .overlay(RoundedRectangle(cornerRadius: 26).strokeBorder(ArcaTheme.line))
        .arcaLegacyDark()
    }

    private var instruction: String {
        L("위 목록으로 \(appName)을 끌어다 놓으면 \(permission.title) 권한이 켜져요.",
          "Drag \(appName) into the list above to allow \(permission.title).")
    }
}
#endif
