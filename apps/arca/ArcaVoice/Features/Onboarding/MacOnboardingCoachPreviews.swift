#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import ArcaVoiceKit

@MainActor
enum MacOnboardingCoachPreviews {
    static func render(to directory: URL) {
        let oldLanguage = ArcaLanguage.shared.choice
        defer { ArcaLanguage.shared.set(oldLanguage) }
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for width in [440, 1000] {
                ArcaLanguage.shared.set(width == 440 ? .korean : .english)
                for (name, scene) in [("arrival", HatchOnboardingView.Scene.arrival),
                                      ("interview", .interview), ("hatch", .hatch),
                                      ("reveal", .reveal), ("naming", .naming), ("done", .done)] {
                    MacWindowPreviews.capture(HatchOnboardingView.fixture(scene, longName: width == 440),
                        size: NSSize(width: width, height: 820), scheme: scheme,
                        to: directory.appendingPathComponent("mac-onboarding-\(name)-\(width)-\(suffix).png"))
                }
                MacWindowPreviews.capture(HatchOnboardingView.fixture(.naming, empty: true),
                    size: NSSize(width: width, height: 820), scheme: scheme,
                    to: directory.appendingPathComponent("mac-onboarding-naming-empty-\(width)-\(suffix).png"))
                for state in ["locked", "busy", "error", "awake"] {
                    MacWindowPreviews.capture(powers(state),
                        size: NSSize(width: width, height: 1100), scheme: scheme,
                        to: directory.appendingPathComponent("mac-onboarding-powers-\(state)-\(width)-\(suffix).png"))
                }
                for state in ["ready", "empty", "busy", "error", "connected"] {
                    MacWindowPreviews.capture(connect(state, longName: width == 440),
                        size: NSSize(width: width, height: 1000), scheme: scheme,
                        to: directory.appendingPathComponent("mac-onboarding-connect-\(state)-\(width)-\(suffix).png"))
                }
            }
            for permission in [MacPermission.screenRecording, .accessibility] {
                for width in [440, 460] {
                    ArcaLanguage.shared.set(width == 440 ? .korean : .english)
                    let icon = NSImage(systemSymbolName: "app.fill", accessibilityDescription: nil) ?? NSImage()
                    MacWindowPreviews.capture(
                        PermissionCoachCard(permission: permission, appName: "Arca", appIcon: icon,
                                            bundleDirectory: "/Synthetic/Preview Builds/Arca",
                                            onClose: {}, onDrag: { NSItemProvider() })
                            .padding(12).background(ArcaTheme.bg).arcaLegacyDark(),
                        size: NSSize(width: width, height: 320), scheme: scheme,
                        to: directory.appendingPathComponent("mac-onboarding-coach-\(permission.rawValue)-\(width)-\(suffix).png"))
                }
            }
        }
    }

    private static func powers(_ state: String) -> some View {
        let skin = ArcaSkins.all[0]
        let status: OnboardingPowerCard.Status = switch state {
        case "busy": .waking
        case "error": .needsSettings
        case "awake": .awake
        default: .locked
        }
        return OnboardingPowersStage(companionName: L("별빛을 모으는 작은 친구", "Momo"),
                                     skin: skin, xp: state == "awake" ? 4 : 0, onNext: {}) {
            ForEach(CompanionPower.allCases, id: \.self) { power in
                OnboardingPowerCard(power: power, tint: skin.mid, status: status,
                                    needsAnthropicKey: true, needsOpenAIKey: true,
                                    anthropicKey: .constant(""), openAIKey: .constant(""),
                                    onTap: {}, onSaveOpenAI: {})
            }
        }
        .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg).arcaLegacyDark()
    }

    private static func connect(_ state: String, longName: Bool) -> some View {
        OnboardingConnectStage(companionName: longName ? "별빛을 모으는 작은 친구" : "Momo",
            tint: ArcaSkins.all[0].mid, isConfigured: state != "empty",
            toConnectCount: state == "connected" || state == "empty" ? 0 : 5,
            pendingIsEmpty: state != "busy", isConnecting: state == "busy",
            error: state == "error" ? L("아직 연결 안 된 앱이 있어요. 브라우저 창을 확인해주세요.",
                                        "Some apps aren't connected yet. Check your browser windows.") : nil,
            obsidianPath: state == "connected" ? "/Synthetic/Long project research and meeting notes" : "",
            tileState: { _ in
                switch state {
                case "connected": .connected
                case "busy": .pending
                case "empty": .idle
                default: .selected
                }
            }, onSelect: { _ in }, onChooseVault: {}, onConnect: {}, onNext: {})
            .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg).arcaLegacyDark()
    }
}
#endif
