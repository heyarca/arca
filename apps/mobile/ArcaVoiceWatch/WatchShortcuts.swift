import AppIntents

struct ArcaWatchShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(intent: ToggleWatchRecording(),
                    phrases: ["Toggle recording in \(.applicationName)"],
                    shortTitle: "Toggle Recording",
                    systemImageName: "mic")
    }
}
