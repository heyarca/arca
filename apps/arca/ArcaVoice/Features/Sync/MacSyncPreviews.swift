#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

/// `-arcaRenderSyncSetup <dir>`: renders the #58 sync setup on the Mac —
/// every status, every flow step, Library chips and recording audio cards —
/// against the in-memory mock GitHub, then quits. No real account is used.
@MainActor
enum MacSyncPreviews {
    private static let container: ModelContainer = {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self, TodoTask.self, TaskStep.self,
                             ChatLogEntry.self, MemoryFact.self, ReplyProposal.self, ActionProposal.self])
        return try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }()

    static func render(to directory: URL) {
        defer { SyncFixtureAudioRoot.cleanup() }
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let center = SyncCenter.shared
        let settingsSize = NSSize(width: 760, height: 900)
        let flowSize = NSSize(width: 520, height: 680)

        for scheme in [ColorScheme.dark, .light] {
            let suffix = scheme == .light ? "light" : "dark"
            for scenario in ["fresh", "connected", "wrong", "readonly", "public", "revoked", "offline"] {
                center.useFixture(scenario)
                capture(NavigationStack { SyncSettingsView() }, settingsSize, scheme,
                        directory.appendingPathComponent("mac-sync-settings-\(scenario)-\(suffix).png"))
            }
            center.useFixture("connected")
            capture(SyncDetailsSheet(center: center), NSSize(width: 460, height: 600), scheme,
                    directory.appendingPathComponent("mac-sync-details-\(suffix).png"))

            // Connect → approve → confirm → All set, against the mock.
            center.useFixture("fresh")
            center.holdsDone = true
            center.beginSetup(from: .authorize)
            flow(center, flowSize, scheme, directory, "1-connect-\(suffix)")
            wait { await center.startAuthorization() }
            flow(center, flowSize, scheme, directory, "2-approve-\(suffix)")
            waitUntil(seconds: 20) { center.step == .repository && center.busy == .none && !center.candidate.isEmpty }
            if center.step == .repository, !center.candidate.isEmpty {
                wait { await center.confirmRepository() }
                if center.step == .done { flow(center, flowSize, scheme, directory, "3-all-set-\(suffix)") }
            }
            // A second repo gives the recommended choice more context.
            center.useFixture("ambiguous")
            center.holdsDone = true
            try? center.store.saveToken(SyncFixture.accountToken, accountId: SyncFixture.accountID)
            center.refresh()
            center.beginSetup(from: .repository)
            waitUntil(seconds: 15) { center.busy == .none && !center.repositories.isEmpty }
            flow(center, flowSize, scheme, directory, "4-picker-\(suffix)")
            center.holdsDone = false
            center.useFixture("connected")
            capture(SyncPairSheet(center: center), NSSize(width: 420, height: 520), scheme,
                    directory.appendingPathComponent("mac-sync-pair-\(suffix).png"))

            // Library: recorded here, sent from another device, not sent, notes only.
            center.useFixture("connected")
            let context = container.mainContext
            if ((try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []).isEmpty {
                SyncFixture.seedLibrary(in: context)
            }
            let sessions = (try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []
            guard let ready = sessions.first(where: { $0.directoryName == "fixture-sync-ready" }),
                  let notSent = sessions.first(where: { $0.directoryName == "fixture-sync-notsent" }) else { return }
            wait { await center.checkRemote(ready) }
            library(ready, scheme, directory, "mac-sync-library-ready-to-download-\(suffix)")
            wait { await center.download(ready) }
            library(ready, scheme, directory, "mac-sync-library-downloaded-\(suffix)")
            wait { await center.checkRemote(notSent) }
            library(notSent, scheme, directory, "mac-sync-library-not-sent-\(suffix)")
            // Only ever remove the known disposable fixture's downloaded audio.
            try? FileManager.default.removeItem(at: SyncFixtureAudioRoot.url.appendingPathComponent("fixture-sync-ready", isDirectory: true))
            for asset in ready.audioAssets { context.delete(asset) }
            ready.audioAssets = []
            try? context.save()

            center.useFixture("fresh")
            library(ready, scheme, directory, "mac-sync-library-not-configured-\(suffix)")
        }
    }

    private static func library(_ session: RecordingSession, _ scheme: ColorScheme, _ directory: URL, _ name: String) {
        MacWindowPreviews.capture(
            CompanionHomeView.preview(initialSection: .library, selectedSession: session).modelContainer(container),
            size: NSSize(width: 1440, height: 900), scheme: scheme, settleNativeLayout: true,
            to: directory.appendingPathComponent("\(name).png"))
    }

    private static func flow(_ center: SyncCenter, _ size: NSSize, _ scheme: ColorScheme, _ directory: URL, _ name: String) {
        capture(SyncSetupFlow(center: center), size, scheme, directory.appendingPathComponent("mac-sync-step\(name).png"))
    }

    private static func capture<V: View>(_ view: V, _ size: NSSize, _ scheme: ColorScheme, _ url: URL) {
        MacWindowPreviews.capture(view, size: size, scheme: scheme, settleNativeLayout: true, to: url)
    }

    private static func wait(_ work: @escaping @MainActor () async -> Void) {
        var done = false
        Task { @MainActor in await work(); done = true }
        let deadline = Date().addingTimeInterval(20)
        while !done, Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05)) }
    }

    private static func waitUntil(seconds: TimeInterval, _ condition: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !condition(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05)) }
    }
}
#endif
