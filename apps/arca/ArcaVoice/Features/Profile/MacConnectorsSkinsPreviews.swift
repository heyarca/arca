#if DEBUG && os(macOS)
import SwiftUI
import AppKit
import ArcaVoiceKit

@MainActor
enum MacConnectorsSkinsPreviews {
    static func render(to directory: URL) {
        let oldLanguage = ArcaLanguage.shared.choice
        defer { ArcaLanguage.shared.set(oldLanguage) }
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for state in ["empty", "error", "busy", "long", "local", "korean"] {
                ArcaLanguage.shared.set(state == "korean" ? .korean : .english)
                let width = state == "long" ? 900 : 440
                MacWindowPreviews.capture(ConnectorsView.presentationFixture(state),
                    size: NSSize(width: width, height: state == "local" || state == "korean" ? 1300 : 1000),
                    scheme: scheme, to: directory.appendingPathComponent("mac-connectors-crafted-\(state)-\(suffix).png"))
            }
            for state in ["narrow", "wide", "korean", "busy"] {
                ArcaLanguage.shared.set(state == "korean" ? .korean : .english)
                MacWindowPreviews.capture(skins(state), size: NSSize(width: state == "wide" ? 900 : 440, height: 1050),
                    scheme: scheme, to: directory.appendingPathComponent("mac-skins-crafted-\(state)-\(suffix).png"))
            }
        }
    }

    private static func skins(_ state: String) -> some View {
        ScrollView {
            VStack(spacing: 18) {
                ArcaFace(mood: .happy, size: 150, halo: true, skinOverride: ArcaSkins.all[0]).frame(height: 230)
                Button {} label: {
                    Label(state == "busy" ? L("굴리는 중", "Rolling") : L("주사위 굴리기", "Roll the dice"), systemImage: "dice.fill")
                }
                .buttonStyle(MacSettingsButtonStyle())
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 14)], spacing: 14) {
                    ForEach(Array(ArcaSkins.all.prefix(4).enumerated()), id: \.offset) { index, skin in
                        MacSkinCard(skin: skin,
                            name: index == 1 ? L("아주 긴 이름을 가진 예시 스킨", "Synthetic skin with a long name") : skin.name,
                            flavor: index == 1 ? L("긴 설명이 잘리지 않고 여러 줄로 표시되는지 확인하는 예시예요.", "A long synthetic description that stays readable over several lines without truncation.") : skin.flavor,
                            isWorn: index == 0, isOwned: index < 2, onWear: {})
                    }
                }
                .frame(maxWidth: 760).padding(.horizontal, 16)
            }
            .padding(.vertical, 18)
        }
        .frame(maxWidth: .infinity)
        .background(ArcaTheme.bg).foregroundStyle(ArcaTheme.ink)
    }
}
#endif
