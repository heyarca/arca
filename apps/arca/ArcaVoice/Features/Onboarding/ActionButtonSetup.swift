#if os(iOS)
import SwiftUI
import ArcaVoiceKit

/// Apple has no API that assigns the Action Button to an app, and no public
/// URL for Settings › Action Button (`prefs:` / `settings-navigation:` links
/// are undocumented and risk App Review). The shortest allowed flow is:
/// open our own Settings page, then follow this coach mark. Shared by the
/// onboarding page, the chat card and Settings.
enum ActionButtonSetup {
    /// Landing page with the signed "Arca" shortcut (Dictate → Arca에게 말하기).
    static let shortcutPage = URL(string: "https://heyarca.app/shortcut")!

    /// Set once the user took either way out (got the shortcut or opened
    /// Settings) — closes the "단축어를 설정할 수 있어요" notice.
    static let doneKey = "arca.shortcutSetup.done"
    static func markDone() { UserDefaults.standard.set(true, forKey: doneKey) }

    static func openSettings() {
        markDone()
        if let url = URL(string: UIApplication.openSettingsURLString) {
            UIApplication.shared.open(url)
        }
    }

    /// What the user will see in Settings, one frame per tap.
    static let steps: [(row: String, caption: String)] = [
        ("동작 버튼", "‹ 설정 › 동작 버튼"),
        ("단축어 선택", "옆으로 넘겨 ‘단축어’ › ‘단축어 선택’"),
        ("Arca에게 말하기", "Arca › Arca에게 말하기"),
    ]
}

/// "단축어 한 번에 받기": opens the landing page in Safari, where one tap
/// hands the signed shortcut to the Shortcuts app's Add sheet.
struct GetShortcutButton: View {
    var onOpen: () -> Void = {}
    @Environment(\.openURL) private var openURL

    var body: some View {
        Button(L("단축어 한 번에 받기", "Get the shortcut")) {
            ActionButtonSetup.markDone()
            openURL(ActionButtonSetup.shortcutPage)
            onOpen()
        }
        .buttonStyle(.arcaSecondary)
    }
}

/// Looping mock of the three Settings screens, with the tapped row pulsing.
struct ActionButtonCoach: View {
    @State private var step = 0
    private let rows: [[String]] = [
        ["일반", "동작 버튼", "Siri"],
        ["무음 모드", "단축어", "단축어 선택"],
        ["Arca", "Arca에게 말하기", "Talk"],
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 6) {
                ForEach(0..<3, id: \.self) { i in
                    Capsule().fill(i <= step ? ArcaTheme.ember : ArcaTheme.line2).frame(height: 3)
                }
            }
            VStack(spacing: 0) {
                ForEach(rows[step], id: \.self) { row in
                    let hit = row == ActionButtonSetup.steps[step].row
                    HStack {
                        Text(row)
                            .font(.system(size: 16, weight: hit ? .semibold : .regular))
                            .foregroundStyle(hit ? ArcaTheme.ink : ArcaTheme.mute)
                        Spacer()
                        if hit {
                            Image(systemName: "hand.tap.fill").foregroundStyle(ArcaTheme.ember)
                                .symbolEffect(.pulse)
                        }
                    }
                    .padding(.horizontal, 14).frame(height: 46)
                    .background(hit ? ArcaTheme.ember.opacity(0.16) : .clear)
                }
            }
            .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .id(step)
            .transition(.opacity)
            Text("\(step + 1). \(ActionButtonSetup.steps[step].caption)")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(ArcaTheme.mute)
        }
        .animation(.easeInOut(duration: 0.35), value: step)
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1.9))
                step = (step + 1) % 3
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("설정, 동작 버튼, 단축어 선택, Arca, Arca에게 말하기 순서로 눌러요")
    }
}

/// Sheet: coach mark + the one tap that leaves for Settings.
struct ActionButtonSheet: View {
    var onDone: () -> Void = {}
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text(L("동작 버튼으로 Arca 부르기", "Call Arca with the Action Button"))
                .font(.title3.weight(.bold)).foregroundStyle(ArcaTheme.ink)
            ActionButtonCoach()
            Spacer(minLength: 0)
            GetShortcutButton(onOpen: onDone)
            Button(L("설정 열기", "Open Settings")) {
                ActionButtonSetup.openSettings()
                onDone()
                dismiss()
            }
            .buttonStyle(.arcaPrimary)
        }
        .padding(24)
        .background(ArcaTheme.bg)
        .presentationDetents([.fraction(0.6)])
    }
}
#endif
