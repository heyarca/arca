#if DEBUG && os(macOS)
import SwiftUI
import AppKit
import ArcaVoiceKit

@MainActor
enum MacStoragePreviews {
    static func render(to directory: URL) {
        let oldLanguage = ArcaLanguage.shared.choice
        defer { ArcaLanguage.shared.set(oldLanguage) }
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for scene in ["normal", "empty", "working", "success", "long", "korean"] {
                ArcaLanguage.shared.set(scene == "korean" ? .korean : .english)
                let width = ["long", "korean"].contains(scene) ? 360 : 760
                MacWindowPreviews.capture(MacStorageSettingsPreview(scene: scene),
                    size: NSSize(width: width, height: 940), scheme: scheme,
                    to: directory.appendingPathComponent("mac-settings-storage-\(scene)-\(suffix).png"))
            }
        }
    }
}

private struct MacStorageSettingsPreview: View {
    let scene: String
    @State private var retention = 30

    var body: some View {
        MacStorageSettingsContent(report: report, retention: $retention,
            isWorking: scene == "working", trimmedNotice: scene == "success" ? "Cleared audio for 8 meetings." : nil,
            onClean: { })
    }

    private var report: StorageJanitor.Report {
        if scene == "empty" { return .init() }
        return .init(audioBytes: scene == "long" ? 987_654_321_000 : 2_400_000_000,
            audioSessions: scene == "long" ? 123_456 : 24,
            dayLogBytes: 4_800_000, logBytes: 240_000,
            purgeableSessions: scene == "success" ? 0 : (scene == "long" ? 123_456 : 8),
            purgeableBytes: scene == "long" ? 654_321_000_000 : 840_000_000)
    }
}
#endif
