#if DEBUG && os(macOS)
import SwiftUI
import AppKit
import ArcaVoiceKit

@MainActor
enum MacSettingsPreviews {
    static func render(to directory: URL) {
        verifySectionLifecycle(to: directory)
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
    private static func verifySectionLifecycle(to directory: URL) {
        var results: [String: [String: Int]] = [:]
        for crafted in [false, true] {
            let state = MacSettingsLifecycleState()
            let size = NSSize(width: 760, height: 900)
            let window = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            let host = NSHostingView(rootView: MacSettingsLifecycleProbe(state: state, crafted: crafted))
            window.contentView = host
            host.frame = NSRect(origin: .zero, size: size)
            window.setFrameOrigin(NSPoint(x: -10_000, y: -10_000))
            window.orderBack(nil)
            func drain(until ready: () -> Bool) {
                let deadline = Date().addingTimeInterval(1)
                repeat {
                    host.layoutSubtreeIfNeeded()
                    window.displayIfNeeded()
                    RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
                } while !ready() && Date() < deadline
            }
            drain { state.counts["sectionTask", default: 0] > 0 && state.counts["emitterTask", default: 0] > 0 }
            state.enabled = true
            state.interval = 10
            drain { state.counts["toggleChange", default: 0] > 0 && state.counts["pickerChange", default: 0] > 0 }
            NotificationCenter.default.post(name: MacSettingsLifecycleState.notification, object: nil)
            drain { state.counts["notification", default: 0] > 0 }
            results[crafted ? "crafted" : "form"] = state.counts
            window.contentView = nil
            window.close()
        }
        let data = try? JSONSerialization.data(withJSONObject: results, options: [.prettyPrinted, .sortedKeys])
        try? data?.write(to: directory.appendingPathComponent("mac-settings-lifecycle.json"))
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
                    }.macSettingsPicker("Appearance", value: appearance)
                }
                Section {
                    ForEach(["Connectors", "Skins", "Memory Brain", "Storage"], id: \.self) { title in
                        Button { } label: {
                            HStack { Text(title); Spacer(); Image(systemName: "chevron.right") }
                        }
                    }
                    Toggle("Floating Arca (drag anywhere)", isOn: $enabled)
                    Button { } label: {
                        Label("Open chat in its own window (⇧⌘J)", systemImage: "macwindow.on.rectangle")
                    }
                } footer: {
                    Text("Link Gmail, Calendar, Drive and Slack so Arca knows the context ahead of time.")
                }
                cloud(linked: true)
            } else if scene == "cloud" {
                cloud(linked: true)
                Section("Language") {
                    Picker("Language", selection: $appearance) {
                        Text("System").tag("System")
                        Text("English").tag("English")
                    }.macSettingsPicker("Language", value: appearance)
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
                    }.macSettingsPicker("Reading interval", value: "\(interval) min").disabled(!enabled)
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
                    Text("Sent with Arca's Gmail connection (Composio) in ~/.arca. It includes the summary, decisions and action plan.")
                }
            } else {
                Section {
                    MacSettingsAccountSummary(name: "Preview account with a deliberately long display name",
                        isDefault: true, email: "synthetic-preview@example.invalid",
                        notice: "Restart Arca to switch accounts.")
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
            footer: linked ? "이 기기는 Arca Cloud 계정에 연결돼 있어요. 사용량은 계정 기준으로 모아요." : "지금은 Arca Cloud에 연결할 수 없어요. 녹음과 요약은 그대로 쓸 수 있어요.",
            onCopy: { _ in }, onOpen: { })
    }
}
@MainActor @Observable
private final class MacSettingsLifecycleState {
    var enabled = false
    var interval = 5
    @ObservationIgnored var counts: [String: Int] = [:]
    static let notification = Notification.Name("arca.preview.settings-lifecycle")
    func record(_ key: String) { counts[key, default: 0] += 1 }
}

private struct MacSettingsLifecycleProbe: View {
    @Bindable var state: MacSettingsLifecycleState
    let crafted: Bool

    var body: some View {
        if crafted { MacSettingsPage { sections } }
        else { Form { sections }.formStyle(.grouped) }
    }

    @ViewBuilder private var sections: some View {
        Section {
            Toggle("Probe toggle", isOn: $state.enabled)
            Picker("Probe picker", selection: $state.interval) {
                ForEach([5, 10], id: \.self) { Text("\($0)").tag($0) }
            }.macSettingsPicker("Probe picker", value: "\(state.interval)")
            if state.enabled { Text("Conditional row") }
        } header: { Text("Probe header") } footer: { Text("Probe footer") }
            .onAppear { state.record("sectionAppear") }
            .onChange(of: state.enabled) { _, _ in state.record("toggleChange") }
            .onChange(of: state.interval) { _, _ in state.record("pickerChange") }
            .task { state.record("sectionTask") }
        MacSettingsSectionEmitterProbe(state: state)
            .onAppear { state.record("emitterAppear") }
            .task { state.record("emitterTask") }
            .onReceive(NotificationCenter.default.publisher(for: MacSettingsLifecycleState.notification)) { _ in
                state.record("notification")
            }
    }
}

private struct MacSettingsSectionEmitterProbe: View {
    let state: MacSettingsLifecycleState
    var body: some View {
        Section {
            Text("Section emitted by a child view")
            if state.enabled { Text("Conditional emitted row") }
        } footer: { Text("Empty-header footer") }
    }
}

#endif
