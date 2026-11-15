#if DEBUG && os(macOS)
import SwiftUI
import AppKit
import ArcaVoiceKit

@MainActor
enum MacSettingsPreviews {
    static func render(to directory: URL) {
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for width in [822, 440] {
                for scene in ["top", "cloud", "lower", "long-error"] {
                    MacWindowPreviews.capture(MacSettingsPreviewScene(scene: scene),
                        size: NSSize(width: width, height: 1000), scheme: scheme,
                        to: directory.appendingPathComponent("mac-settings-\(scene)-\(width)-\(suffix).png"))
                }
            }
        }
    }
}

/// Inert control bindings and synthetic identity: never constructs the live settings store.
private struct MacSettingsPreviewScene: View {
    let scene: String
    @State private var enabled = true
    @State private var appearance = "System"
    @State private var name = "Preview person"
    @State private var key = ""
    @State private var interval = 10

    var body: some View {
        MacSettingsPage {
            if scene == "top" {
                Section {
                    MacSettingsAccountSummary(name: name, isDefault: true,
                        email: "preview@example.invalid", notice: nil)
                    Menu {
                        Button("Preview person") { }
                        Button("Add account") { }
                    } label: {
                        Label("Switch account", systemImage: "person.crop.circle")
                    }
                } header: { Text("Account") }
                Section("Appearance") {
                    Picker("Appearance", selection: $appearance) {
                        ForEach(["System", "Light", "Dark"], id: \.self) { Text($0).tag($0) }
                    }
                }
                Section {
                    ForEach(["Connectors", "Skins", "Memory Brain", "Storage"], id: \.self) { title in
                        Button { } label: {
                            HStack { Text(title); Spacer(); Image(systemName: "chevron.right") }
                        }
                    }
                    Toggle("Floating ARCA (drag anywhere)", isOn: $enabled)
                    Button { } label: {
                        Label("Open chat in its own window (⇧⌘J)", systemImage: "macwindow.on.rectangle")
                    }
                } footer: {
                    Text("Link Gmail, Calendar, Drive and Slack so ARCA knows the context ahead of time.")
                }
                cloud(linked: true)
            } else if scene == "cloud" {
                cloud(linked: true)
                Section("Language") {
                    Picker("Language", selection: $appearance) {
                        Text("System").tag("System")
                        Text("English").tag("English")
                    }
                }
                Section("My Info") {
                    TextField("Your name (shown on what you say in transcripts)", text: $name)
                        .macSettingsField("Your name (shown on what you say in transcripts)")
                }
            } else if scene == "lower" {
                Section {
                    Toggle("Vitals tracking (readiness, sleep, stress)", isOn: $enabled)
                    Picker("Reading interval", selection: $interval) {
                        ForEach([5, 10, 30], id: \.self) { Text("\($0) min").tag($0) }
                    }.disabled(!enabled)
                    Toggle("Share across my devices", isOn: $enabled)
                    Toggle("Morning brief notification", isOn: $enabled)
                } header: { Text("Vitals") } footer: {
                    Text("Macs don't have Apple Health. These numbers come from your iPhone, sent through your own relay store (arca-brain), the same path your meeting notes use. Turn off 'Share across my devices' and the Mac stops getting vitals. Your focus windows are built from this Mac's app switches and your ZONE sessions.")
                }
                Section("API keys") {
                    SecureField("OpenAI API key (starts with sk-)", text: $key).macSettingsField("OpenAI API key (starts with sk-)")
                    SecureField("ElevenLabs API key", text: $key).macSettingsField("ElevenLabs API key")
                    Button("Save keys") { }
                }
                Section {
                    Toggle("Recognize attendees (reads names from the call window)", isOn: $enabled)
                    Toggle("Save meeting notes to Obsidian automatically", isOn: $enabled)
                    Button("Run now") { }.disabled(true)
                } header: { Text("Summary email") } footer: {
                    Text("Sent with ARCA's Gmail connection (Composio) in ~/.arca. It includes the summary, decisions and action plan.")
                }
            } else {
                Section {
                    MacSettingsAccountSummary(name: "Preview account with a deliberately long display name",
                        isDefault: true, email: "synthetic-preview@example.invalid",
                        notice: "Restart ARCA to switch accounts.")
                    Button("Restart now") { }
                } header: { Text("Account") }
                cloud(linked: false)
                Section {
                    Toggle("Turn incoming mail into tasks and reply drafts — long localized label layout check", isOn: $enabled)
                    TextField("Slack handles that ping me", text: $key).macSettingsField("Slack handles that ping me")
                    Button("Connect") { }.disabled(true)
                } header: { Text("Connectors") } footer: {
                    Text("Preview error: the connection could not be refreshed. Existing records remain available on this device.")
                }
            }
        }
    }

    private func cloud(linked: Bool) -> some View {
        MacSettingsCloudSection(isFreeTier: linked,
            code: linked ? "PREVIEW-ONLY-NOT-A-DEVICE-LINK-CODE" : nil,
            status: linked ? .init(linked: true, email: "preview@example.invalid", plan: "free", sessionCount: 12, audioHours: 3.5) : nil,
            loading: false, copied: false, plan: linked ? "Companion" : nil,
            footer: linked ? "이 기기는 ARCA Cloud 계정에 연결돼 있어요. 사용량은 계정 기준으로 모아요." : "지금은 ARCA Cloud에 연결할 수 없어요. 녹음과 요약은 그대로 쓸 수 있어요.",
            onCopy: { _ in }, onOpen: { })
    }
}
#endif
