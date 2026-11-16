#if DEBUG
import SwiftUI
import ArcaVoiceKit

/// In-memory ARCA server and relay for previews, renders and Simulator
/// screenshots. Nothing here reaches the network; the data is invented.
enum ConnectFixtures {
    static let ownerId = "fixture-owner"
    static let card = ConnectCard(name: "Mira Rowan", role: "Founder", company: "Juniper Studio",
                                  bio: "Building thoughtful tools for people and their work.",
                                  links: ["https://juniper.example.com"], avatar: .int(4),
                                  socials: .object(["x": .string("https://x.com/mira")]))
    static let longCard = ConnectCard(name: "Alexandria Rowan Juniper Studio Lead",
                                      role: "Head of fictional research and community design partnerships",
                                      company: "Fictional Juniper Research and Community Design Studio",
                                      bio: "Building thoughtful tools for people and their work, one fictional research note and one careful talk.",
                                      links: ["https://juniper.example.com/research/notes/2026/community-design",
                                              "https://www.linkedin.com/in/fictional-alexandria-rowan",
                                              "https://rowan.example.org"])
    static let koreanCard = ConnectCard(name: "윤서하", role: "프로덕트 디자이너", company: "주니퍼 스튜디오",
                                        bio: "사람과 에이전트가 함께 일하는 방법을 만들어요.",
                                        links: ["https://juniper.example.com"])

    static func owner(_ card: ConnectCard = card, handle: String = "mira") -> ConnectOwnerCard {
        ConnectOwnerCard(ownerId: ownerId, handle: handle, card: card)
    }

    /// A client whose transport answers from `owners` and `pairings`.
    /// `holdsToken` stands for a card created on this device.
    static func client(owners: [ConnectOwnerCard] = [], pairings: [ConnectHandle] = [],
                       holdsToken: Bool = false) -> ConnectCardClient {
        let transport = ConnectTransport { request in
            let path = request.url?.path ?? ""
            func json(_ object: Any) -> Data { (try? JSONSerialization.data(withJSONObject: object)) ?? Data() }
            switch path {
            case "/api/brain/connect/proof":
                return (json(["proof": "fixture", "expiresAt": "2100-01-01T00:00:00Z"]), 200)
            case "/api/brain/people/connect-handle", "/api/brain/connect/sync":
                let rows = pairings.map { ["handle": $0.handle, "relayOwnerId": $0.relayOwnerId, "linkedAt": "2026-11-01T00:00:00Z"] }
                return (json(["handles": rows]), 200)
            case "/owners/mine":
                let rows: [[String: Any]] = owners.map { owner in
                    let card = owner.card.flatMap { try? JSONSerialization.jsonObject(with: JSONEncoder().encode($0)) } ?? NSNull()
                    return ["ownerId": owner.ownerId, "handle": owner.handle, "card": card, "photoUrl": owner.photoUrl ?? NSNull()]
                }
                return (json(["owners": rows]), 200)
            default:
                return (json(["error": "fixture"]), 503)
            }
        }
        return ConnectCardClient(transport: transport, relayBase: URL(string: "https://relay.fixture")!,
                                 serverRequest: { path, method in
                                     var request = URLRequest(url: URL(string: "https://arca.fixture/api/brain")!.appendingPathComponent(path))
                                     request.httpMethod = method
                                     return request
                                 },
                                 storedOwner: { id in holdsToken ? ConnectOwnerCredentials(ownerId: id, token: "fixture", handle: nil) : nil })
    }

    /// Profile card states. `pairing-*`: ARCA lists a pairing made by ARCA Connect,
    /// and the relay lists no card (main's link and actions stay on screen).
    /// `loading` and `unreachable` have no card and no pairing (the website link shows).
    static let profilePhases = ["loading", "signed-out", "create", "older", "card", "cards", "unreachable",
                                "pairing-signed-out", "pairing-unreachable", "refresh-failed"]

    static let pairing = ConnectHandle(handle: "mira-old", relayOwnerId: "fixture-old", linkedAt: .now)
    static let secondCard = ConnectOwnerCard(ownerId: "fixture-owner-2", handle: "mira-events",
                                             card: ConnectCard(name: "Mira Rowan", role: "Host", company: "Juniper Meetups",
                                                               bio: "Card for community events."))

    static func phase(_ name: String) -> ConnectPhase {
        switch name {
        case "loading": .loading
        case "signed-out", "pairing-signed-out": .notSignedIn
        case "card", "card-korean", "card-long": .cards([owner(name == "card-korean" ? koreanCard : name == "card-long" ? longCard : card,
                                                              handle: name == "card-long" ? "alexandria-rowan-juniper-lead" : "mira")])
        case "cards": .cards([owner(), secondCard])
        case "refresh-failed": .cards([owner()])
        case "unreachable", "pairing-unreachable": .unreachable
        default: .noCard
        }
    }

    static func pairings(_ name: String) -> [ConnectHandle] {
        name == "older" || name.hasPrefix("pairing-") ? [pairing] : []
    }

    @MainActor
    static func profileModel(_ name: String) -> ConnectCardModel {
        let phase = phase(name)
        let owners: [ConnectOwnerCard] = if case .cards(let cards) = phase { cards } else { [] }
        return .fixture(phase, pairings: pairings(name), refreshFailed: name == "refresh-failed",
                        client: client(owners: owners, pairings: pairings(name)))
    }

    /// `prefilled` is a new card opened from Profile: it starts from the ARCA profile.
    static let editorStates = ["new", "prefilled", "filled", "readonly", "key-lost", "long", "korean", "saving", "rename", "handle-taken", "bad-links",
                               "bad-card", "photo-too-large", "too-many-cards", "network", "loading", "load-failed"]

    /// One editor in a fixed state. Errors are what the client throws for that answer.
    @MainActor
    static func editor(_ state: String) -> ConnectEditorModel {
        if state == "prefilled" {
            var profile = ArcaProfileClient.Profile(displayName: "Mira Rowan", headline: "Building thoughtful tools for people and their work.",
                                                   company: "Juniper Studio")
            profile.avatarUrl = ""
            let editor = ConnectCardModel(client: client()).editorModel(for: ConnectEditorRequest(ownerId: nil), profile: profile)
            editor.fixed = true
            return editor
        }
        let isNew = ["new", "handle-taken", "too-many-cards", "bad-card"].contains(state)
        let base = state == "long" ? longCard : state == "korean" ? koreanCard : card
        let existing = owner(base, handle: state == "long" ? "alexandria-rowan-juniper-lead" : "mira")
        let editor = ConnectEditorModel(client: client(owners: [existing], holdsToken: state == "rename"),
                                        ownerId: isNew ? nil : ownerId)
        editor.stage = .ready
        editor.fixed = true
        if !isNew { editor.fill(existing, canRename: state == "rename") }
        switch state {
        case "new": break
        case "handle-taken":
            editor.card = ConnectCard(name: "Mira Rowan", role: "Founder", company: "Juniper Studio")
            editor.handle = "mira"
            editor.error = .handleTaken
        case "too-many-cards":
            editor.card = ConnectCard(name: "Mira Rowan")
            editor.handle = "mira-events"
            editor.error = .tooManyCards
        case "bad-card":
            editor.handle = "mira"
            editor.attempted = true
        case "saving": editor.saving = true
        case "rename":
            editor.handle = "mira-rowan"
            editor.confirmingRename = true
        case "bad-links":
            editor.links = ["http://juniper.example.com", "https://juniper.example.com/notes", "juniper"]
            editor.attempted = true
        case "photo-too-large": editor.error = .photoTooLarge
        case "key-lost":
            editor.keyLost = true
            editor.saved = true
        case "network": editor.error = .network
        case "loading": editor.stage = .loading
        case "load-failed":
            editor.stage = .failed
            editor.error = .unavailable
        default: break
        }
        return editor
    }

    /// `-arcaConnectScene <phase>` or `-arcaConnectScene editor-<state>` (Simulator screenshots).
    /// Without it, the seeded Profile (`-arcaProfileSeed`) shows a card, and its
    /// `unpaired` scene shows "create", like the pairing fixture it replaces.
    @MainActor
    static var launchModel: ConnectCardModel? {
        guard let scene = UserDefaults.standard.string(forKey: "arcaConnectScene") else {
            guard UserDefaults.standard.bool(forKey: "arcaProfileSeed") else { return nil }
            return profileModel(UserDefaults.standard.string(forKey: "arcaProfileScene") == "unpaired" ? "create" : "card")
        }
        if scene.hasPrefix("editor-") {
            let state = String(scene.dropFirst("editor-".count))
            let editor = editor(state)
            let model = profileModel(editor.ownerId == nil ? "create" : "card")
            model.fixtureEditor = (ConnectEditorRequest(ownerId: editor.ownerId), editor)
            return model
        }
        return profileModel(scene)
    }

    /// Render runs (`-arcaRenderPickleDocs`) never use the live client: a scene
    /// that does not pick a state shows "create".
    @MainActor
    static var renderModel: ConnectCardModel? {
        guard ProcessInfo.processInfo.arguments.contains("-arcaRenderPickleDocs") else { return nil }
        return profileModel("create")
    }

    /// Where an editor fixture scrolls to on the iPhone, so the state is on screen.
    static func scrollTarget(_ state: String) -> String? {
        switch state {
        case "bad-links": "links"
        case "rename": "confirm"
        case "readonly", "handle-taken", "too-many-cards", "photo-too-large", "network", "key-lost": "status"
        default: nil
        }
    }
}
#endif
