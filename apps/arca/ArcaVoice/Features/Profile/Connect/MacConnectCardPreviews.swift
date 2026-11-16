#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

/// ARCA Connect card scenes: every Profile card state and every editor state,
/// light and dark, with the in-memory transport of `ConnectFixtures`.
@MainActor
enum MacConnectCardPreviews {
    private static let container: ModelContainer = {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
            SpeakerRecord.self, SessionNote.self, TodoTask.self, TaskStep.self, ChatLogEntry.self,
            MemoryFact.self, ReplyProposal.self, ActionProposal.self])
        return try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }()

    static func render(to directory: URL) {
        let oldLanguage = ArcaLanguage.shared.choice
        defer { ArcaLanguage.shared.set(oldLanguage) }
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for phase in ConnectFixtures.profilePhases + ["card-korean", "card-long"] {
                ArcaLanguage.shared.set(phase == "card-korean" ? .korean : .english)
                MacWindowPreviews.capture(MacProfileView.fixture(phase == "card-long" ? "long" : "ready", connectState: phase)
                    .modelContainer(container),
                    size: NSSize(width: 1206, height: 898), scheme: scheme,
                    to: directory.appendingPathComponent("mac-connect-profile-\(phase)-\(suffix).png"))
            }
            for state in ConnectFixtures.editorStates where state != "filled" {
                ArcaLanguage.shared.set(state == "korean" ? .korean : .english)
                let editor = ConnectFixtures.editor(state)
                MacWindowPreviews.capture(
                    NavigationStack { ConnectCardEditor(model: nil, editor: editor).macProfileDestination() }
                        .modelContainer(container),
                    size: NSSize(width: 1206, height: 1440), scheme: scheme, settleNativeLayout: true,
                    to: directory.appendingPathComponent("mac-connect-editor-\(state)-\(suffix).png"))
            }
        }
    }
}
#endif
