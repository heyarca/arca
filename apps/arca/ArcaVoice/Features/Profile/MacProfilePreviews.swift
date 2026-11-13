#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

extension MacProfileView {
    static func fixture(_ state: String) -> MacProfileView {
        var profile = ArcaProfileClient.Profile()
        profile.displayName = state == "korean" ? "서하 윤" : state == "long" ? "Alexandria Rowan Juniper Research Studio" : "Mira Rowan"
        profile.company = state == "long" ? "Fictional Juniper Research and Community Design Studio" : "Juniper Studio"
        profile.headline = state == "korean" ? "사람과 에이전트가 함께 일하는 방법을 만들어요." : "Building thoughtful tools for people and their work."
        return MacProfileView(onNavigate: { _ in }, onTry: { _ in },
            profile: profile,
            handles: state == "empty" ? [] : [ProfileCraftFixtures.handle],
            recentPeople: state == "empty" ? [] : people(state),
            peopleCount: state == "empty" ? 0 : people(state).count,
            loading: state == "loading", failed: state == "error", loaded: true)
    }

    private static func people(_ state: String) -> [BrainPerson] {
        guard state == "many" else { return ProfileCraftFixtures.people }
        return (1...40).map { index in
            BrainPerson(id: "fictional-\(index)", slug: "people/fictional-\(index)", name: "Fictional guest \(index)", encounterCount: 1)
        }
    }
}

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
        defer {
            UserDefaults.standard.set(oldSeed, forKey: "arcaProfileSeed")
            UserDefaults.standard.set(oldScene, forKey: "arcaProfileScene")
        }
        ProfileCraftFixtures.seedSession(in: container.mainContext)
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for state in ["ready", "empty", "loading", "error", "long", "korean", "many"] {
                MacWindowPreviews.capture(MacProfileView.fixture(state).modelContainer(container),
                    size: NSSize(width: 1206, height: 898), scheme: scheme,
                    to: directory.appendingPathComponent("mac-profile-pane-\(state)-\(suffix).png"))
            }
            MacWindowPreviews.capture(MacProfileView.fixture("long").modelContainer(container),
                size: NSSize(width: 822, height: 698), scheme: scheme,
                to: directory.appendingPathComponent("mac-profile-pane-compact-\(suffix).png"))
            UserDefaults.standard.set(true, forKey: "arcaProfileSeed")
            for scene in ["person", "person-declined", "person-unknown", "person-empty", "person-failure"] {
                UserDefaults.standard.set(scene, forKey: "arcaProfileScene")
                MacWindowPreviews.capture(NavigationStack { ProfilePersonView(person: ProfileCraftFixtures.person) }.modelContainer(container),
                    size: NSSize(width: 1206, height: 898), scheme: scheme,
                    to: directory.appendingPathComponent("mac-profile-\(scene)-\(suffix).png"))
            }
            MacWindowPreviews.capture(NavigationStack { ProfilePeopleView() }.modelContainer(container),
                size: NSSize(width: 1206, height: 898), scheme: scheme,
                to: directory.appendingPathComponent("mac-profile-people-\(suffix).png"))
            UserDefaults.standard.set(oldSeed, forKey: "arcaProfileSeed")
            UserDefaults.standard.set(oldScene, forKey: "arcaProfileScene")
            for (name, content) in [("skills", AnyView(SkillsView())), ("shop", AnyView(ShopView())),
                                     ("skins", AnyView(SkinsView())), ("connectors", AnyView(ConnectorsView()))] {
                MacWindowPreviews.capture(NavigationStack { content }.modelContainer(container),
                    size: NSSize(width: 1206, height: 898), scheme: scheme,
                    to: directory.appendingPathComponent("mac-profile-\(name)-\(suffix).png"))
            }
        }
    }
}
#endif
