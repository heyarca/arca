#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

@MainActor
enum MacProfilePreviews {
    private static let container: ModelContainer = {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
            SpeakerRecord.self, SessionNote.self, TodoTask.self, TaskStep.self, ChatLogEntry.self,
            MemoryFact.self, ReplyProposal.self, ActionProposal.self])
        return try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }()

    static func render(to directory: URL) {
        let oldSeed = UserDefaults.standard.object(forKey: "arcaProfileSeed")
        let oldScene = UserDefaults.standard.object(forKey: "arcaProfileScene")
        let oldLanguage = ArcaLanguage.shared.choice
        defer {
            ArcaLanguage.shared.set(oldLanguage)
            UserDefaults.standard.set(oldSeed, forKey: "arcaProfileSeed")
            UserDefaults.standard.set(oldScene, forKey: "arcaProfileScene")
        }
        ProfileCraftFixtures.seedSession(in: container.mainContext)
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for state in ["ready", "empty", "loading", "error", "long", "korean", "many", "connected", "photo"] {
                ArcaLanguage.shared.set(state == "korean" ? .korean : .english)
                MacWindowPreviews.capture(MacProfileView.fixture(state).modelContainer(container),
                    size: NSSize(width: 1206, height: 898), scheme: scheme,
                    to: directory.appendingPathComponent("mac-profile-pane-\(state)-\(suffix).png"))
            }
            ArcaLanguage.shared.set(.english)
            MacWindowPreviews.capture(MacProfileView.fixture("long").modelContainer(container),
                size: NSSize(width: 822, height: 698), scheme: scheme,
                to: directory.appendingPathComponent("mac-profile-pane-compact-\(suffix).png"))
            MacWindowPreviews.capture(MacProfileDevicesCard.fixture().padding(16).background(ArcaTheme.bg),
                size: NSSize(width: 374, height: 176), scheme: scheme,
                to: directory.appendingPathComponent("mac-profile-two-devices-\(suffix).png"))
            UserDefaults.standard.set(true, forKey: "arcaProfileSeed")
            for scene in ["person", "person-declined", "person-unknown", "person-empty", "person-failure"] {
                UserDefaults.standard.set(scene, forKey: "arcaProfileScene")
                MacWindowPreviews.capture(NavigationStack { ProfilePersonView.fixture(scene) }.modelContainer(container),
                    size: NSSize(width: 1206, height: 898), scheme: scheme,
                    to: directory.appendingPathComponent("mac-profile-\(scene)-\(suffix).png"))
            }
            MacWindowPreviews.capture(NavigationStack { ProfilePeopleView.fixture() }.modelContainer(container),
                size: NSSize(width: 1206, height: 898), scheme: scheme,
                to: directory.appendingPathComponent("mac-profile-people-\(suffix).png"))
            UserDefaults.standard.set(oldSeed, forKey: "arcaProfileSeed")
            UserDefaults.standard.set(oldScene, forKey: "arcaProfileScene")
            for width in [1206, 822] {
                MacWindowPreviews.capture(
                    MacProfileDestinationPushPreview(destination: AnyView(BrainView()
                        .background(ArcaTheme.bg.ignoresSafeArea())
                        .macProfileDestination(placement: .leadingOverlay))).modelContainer(container),
                    size: NSSize(width: width, height: 898), scheme: scheme,
                    to: directory.appendingPathComponent("mac-profile-memory-pushed-\(width)-\(suffix).png"))
            }
            for (state, recordingDirectory) in [("saved", "profile-preview-meeting"), ("unavailable", "fictional-missing-recording")] {
                MacWindowPreviews.capture(MacProfileDestinationPushPreview(destination: AnyView(
                    ProfileCraftFixtures.recordingDestination(directory: recordingDirectory)))
                    .modelContainer(container),
                    size: NSSize(width: 1206, height: 898), scheme: scheme,
                    to: directory.appendingPathComponent("mac-profile-recording-pushed-\(state)-\(suffix).png"))
            }
            for (name, content) in [("skills", AnyView(SkillsView())), ("shop", AnyView(ShopView())),
                                     ("skins", AnyView(SkinsView())), ("connectors", AnyView(ConnectorsView())),
                                     ("calendar", AnyView(CalendarConnectView())), ("storage", AnyView(StorageSettingsView())),
                                     ("edit", AnyView(ProfileView()))] {
                MacWindowPreviews.capture(NavigationStack { content.macProfileDestination() }.modelContainer(container),
                    size: NSSize(width: 1206, height: 898), scheme: scheme,
                    to: directory.appendingPathComponent("mac-profile-\(name)-\(suffix).png"))
            }
        }
        MacSettingsPreviews.render(to: directory)
        MacProfileEditorPreviews.render(to: directory)
        MacStoragePreviews.render(to: directory)
        MacPeopleGrowthPreviews.render(to: directory)
        MacConnectorsSkinsPreviews.render(to: directory)
        MacConnectCardPreviews.render(to: directory)
    }
}

private struct MacProfileDestinationPushPreview: View {
    let destination: AnyView
    @State private var path = [true]

    var body: some View {
        NavigationStack(path: $path) {
            Text("Profile navigation fixture")
                .navigationDestination(for: Bool.self) { _ in destination }
        }
    }
}
#endif
