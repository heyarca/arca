#if os(iOS)
import SwiftUI
import ArcaVoiceKit

/// Apple has no API that assigns the Action Button to an app, and no public
/// URL for Settings › Action Button (`prefs:` / `settings-navigation:` links
/// are undocumented and risk App Review). The shortest allowed flow is:
/// open our own Settings page, then follow this coach mark. Shared by the
/// onboarding page, the chat card and Settings.
enum ActionButtonSetup {
    /// Older builds guided users to the talk shortcut. Recording has its own setup.
    static let doneKey = "arca.recordShortcutSetup.done"
    static func markDone() { UserDefaults.standard.set(true, forKey: doneKey) }

    static func openSettings() {
        if let url = URL(string: UIApplication.openSettingsURLString) {
            UIApplication.shared.open(url)
        }
    }

    /// What the user will see in Settings, one frame per tap.
    static var steps: [(rows: [String], selected: Int, caption: String)] {
        [
            ([L("일반", "General"), L("동작 버튼", "Action Button"), "Siri"], 1,
             L("Arca 설정에서 설정 첫 화면으로 돌아간 다음 ‘동작 버튼’을 탭하세요",
               "Go back from Arca’s settings to the main Settings screen, then tap Action Button")),
            ([L("무음 모드", "Silent Mode"), L("단축어", "Shortcut"), L("단축어 선택", "Choose a Shortcut")], 2,
             L("‘단축어’로 넘긴 다음 ‘단축어 선택’을 탭하세요", "Swipe to Shortcut, then tap Choose a Shortcut")),
            (["Arca", "Arca Record"], 1,
             L("앱 목록에서 Arca를 열고 ‘Arca Record’를 선택하세요", "Open Arca in the app list and choose Arca Record")),
        ]
    }
}

/// Looping mock of the three Settings screens, with the tapped row pulsing.
struct ActionButtonCoach: View {
    @State private var step = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let steps = ActionButtonSetup.steps
        let current = steps[step]
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 6) {
                ForEach(steps.indices, id: \.self) { i in
                    Capsule().fill(i <= step ? ArcaTheme.ember : ArcaTheme.line2).frame(height: 3)
                }
            }
            VStack(spacing: 0) {
                ForEach(current.rows.indices, id: \.self) { row in
                    let hit = row == current.selected
                    HStack {
                        Text(current.rows[row])
                            .font(.system(size: 16, weight: hit ? .semibold : .regular))
                            .foregroundStyle(hit ? ArcaTheme.ink : ArcaTheme.mute)
                        Spacer()
                        if hit {
                            Image(systemName: "hand.tap.fill").foregroundStyle(ArcaTheme.ember)
                                .symbolEffect(.pulse, isActive: !reduceMotion)
                        }
                    }
                    .padding(.horizontal, 14).frame(height: 46)
                    .background(hit ? ArcaTheme.ember.opacity(0.16) : .clear)
                }
            }
            .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .id(step)
            .transition(.opacity)
            if reduceMotion {
                ForEach(steps.indices, id: \.self) { index in
                    Text("\(index + 1). \(steps[index].caption)")
                        .font(.footnote.weight(.semibold)).foregroundStyle(ArcaTheme.mute)
                }
            } else {
                Text("\(step + 1). \(current.caption)")
                    .font(.footnote.weight(.semibold)).foregroundStyle(ArcaTheme.mute)
            }
        }
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.35), value: step)
        .task(id: reduceMotion) {
            guard !reduceMotion else { return }
            while !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(1.9)) }
                catch { return }
                step = (step + 1) % steps.count
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(steps.map(\.caption).joined(separator: ". "))
    }
}

/// Sheet: coach mark + the one tap that leaves for Settings.
struct ActionButtonSheet: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text(L("동작 버튼으로 녹음하기", "Record with the Action Button"))
                .font(.title3.weight(.bold)).foregroundStyle(ArcaTheme.ink)
            ActionButtonCoach()
            Spacer(minLength: 0)
            Button(L("설정 열기", "Open Settings")) {
                ActionButtonSetup.openSettings()
            }
            .buttonStyle(.arcaPrimary)
            Button(L("설정했어요", "I’ve set it up")) {
                ActionButtonSetup.markDone()
                dismiss()
            }
            .buttonStyle(.arcaSecondary)
        }
        .padding(24)
        .background(ArcaTheme.bg)
        .presentationDetents([.fraction(0.6)])
    }
}
#endif
