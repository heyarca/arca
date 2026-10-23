import SwiftUI

/// Behind the gear on the main screen. Small on purpose — the wrist is not
/// where settings live; these are the three the watch itself needs.
struct WatchSettingsView: View {
    @AppStorage("appLanguage") private var language = "korean"
    @AppStorage("liveVoiceReplies") private var voiceReplies = true
    @AppStorage("watchHaptics") private var haptics = true

    var body: some View {
        Form {
            Section(L("언어", "Language")) {
                Picker(L("언어", "Language"), selection: $language) {
                    Text("한국어").tag("korean")
                    Text("English").tag("english")
                    Text(L("시스템", "System")).tag("system")
                }
            }
            Section(L("대화", "Talk")) {
                Toggle(L("음성 답변", "Voice replies"), isOn: $voiceReplies)
                Toggle(L("진동", "Haptics"), isOn: $haptics)
            }
            Section {
                Text(L("탭하면 대화, 두 번 탭하면 녹음, 길게 누르면 빠른 메모예요",
                       "Tap to talk, double tap to record, hold for a quick memo"))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Text("ARCA \(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")")
                    .font(.caption)
                    .foregroundStyle(.tertiary)
            }
        }
        .navigationTitle(L("설정", "Settings"))
    }
}
