#if DEBUG && os(macOS)
import SwiftUI
import PhotosUI
import AppKit
import ArcaVoiceKit

@MainActor
enum MacProfileEditorPreviews {
    static func render(to directory: URL) {
        let oldLanguage = ArcaLanguage.shared.choice
        defer { ArcaLanguage.shared.set(oldLanguage) }
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for width in [1206, 440] {
                for state in ["empty", "ready", "photo", "long", "error", "unreachable", "loading", "saving", "korean"] {
                    ArcaLanguage.shared.set(state == "korean" ? .korean : .english)
                    MacWindowPreviews.capture(
                        NavigationStack { MacProfileEditorFixture(state: state).macProfileDestination() },
                        size: NSSize(width: width, height: 898), scheme: scheme, settleNativeLayout: true,
                        to: directory.appendingPathComponent("mac-profile-editor-\(state)-\(width)-\(suffix).png"))
                }
            }
        }
    }
}

/// Synthetic identity and inert bindings: never constructs ProfileView, its client or its photo store.
private struct MacProfileEditorFixture: View {
    let state: String
    @State private var profile: ArcaProfileClient.Profile
    @State private var pickedItem: PhotosPickerItem?

    init(state: String) {
        self.state = state
        let profile: ArcaProfileClient.Profile = switch state {
        case "empty", "loading": .init()
        case "unreachable": .init(displayName: "Mira Rowan")
        case "long": .init(displayName: "Alexandria Rowan Juniper Research Studio",
                           headline: "Building thoughtful tools for people and their work, one fictional research note and one careful community conversation at a time.",
                           company: "Fictional Juniper Research and Community Design Studio")
        case "korean": .init(displayName: "서하 윤", headline: "사람과 에이전트가 함께 일하는 방법을 만들어요.", company: "주니퍼 스튜디오")
        default: .init(displayName: "Mira Rowan", headline: "Building thoughtful tools for people and their work.",
                       company: "Juniper Studio")
        }
        _profile = State(initialValue: profile)
    }

    /// The two notices ProfileView sets after a failed load or a failed save.
    private var notice: String? {
        switch state {
        case "unreachable": L("지금은 연결할 수 없어요. 저장은 나중에 다시 눌러주세요.", "Can't reach Arca right now. Try saving again later.")
        case "error", "korean": L("저장하지 못했어요. 다시 눌러주세요.", "Couldn't save. Tap to try again.")
        default: nil
        }
    }

    var body: some View {
        MacProfileEditor(profile: $profile, pickedItem: $pickedItem,
                         localPhoto: state == "photo" ? Self.portrait : nil,
                         fallbackNames: state == "loading" ? ["Mira Rowan"] : [],
                         loaded: state != "loading", saving: state == "saving",
                         notice: notice, onSave: { })
    }

    private static let portrait: Data? = {
        let image = NSImage(size: NSSize(width: 96, height: 96), flipped: false) { bounds in
            NSColor(calibratedRed: 0.93, green: 0.81, blue: 0.61, alpha: 1).setFill()
            NSBezierPath(rect: bounds).fill()
            NSColor(calibratedRed: 0.25, green: 0.39, blue: 0.58, alpha: 1).setFill()
            NSBezierPath(ovalIn: NSRect(x: 29, y: 43, width: 38, height: 40)).fill()
            NSBezierPath(ovalIn: NSRect(x: 10, y: -24, width: 76, height: 74)).fill()
            return true
        }
        return image.tiffRepresentation.flatMap { NSBitmapImageRep(data: $0)?.representation(using: .png, properties: [:]) }
    }()
}
#endif
