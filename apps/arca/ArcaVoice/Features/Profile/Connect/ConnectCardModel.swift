import SwiftUI
import ArcaVoiceKit

/// What the relay said about the account's cards (contract §4).
enum ConnectPhase: Equatable {
    case loading
    case notSignedIn
    /// Signed in, and the relay lists no card for the account.
    case noCard
    case cards([ConnectOwnerCard])
    case unreachable
}

/// Opens the card editor: an existing card by owner id, or a new card.
struct ConnectEditorRequest: Identifiable, Hashable {
    var ownerId: String?
    var id: String { ownerId ?? "new" }
}

/// The Profile card's state. The relay is the source of truth for cards:
/// every load asks it again, and nothing is cached on disk. Pairings that ARCA
/// already lists (`GET people/connect-handle`) load on their own, so a user
/// keeps their link and its actions while the relay cannot answer (contract §10).
@MainActor @Observable
final class ConnectCardModel {
    var phase: ConnectPhase = .loading
    var pairings: [ConnectHandle] = []
    /// Whether the last pairings call answered. While unknown and no card is
    /// listed, the card says "cannot reach", never "create" (a paired user must
    /// not be led to make a second card).
    var pairingsKnown = false
    /// The pairings call of the current load has not answered yet.
    var pairingsLoading = false
    /// The last refresh failed while cards were on screen; they stay.
    var refreshFailed = false
    /// A photo uploaded in this session, shown until the relay's copy loads.
    var uploadedPhotos: [String: Data] = [:]
    let client: ConnectCardClient
    #if DEBUG
    /// A fixture keeps its state; `load()` does not replace it.
    private var fixed = false
    /// The editor a fixture opens on appear (Simulator screenshots).
    var fixtureEditor: (ConnectEditorRequest, ConnectEditorModel)?
    #endif

    init(client: ConnectCardClient) {
        self.client = client
    }

    /// The app's model. DEBUG render runs and Simulator screenshot launches get
    /// an in-memory fixture instead (`ConnectFixtures`).
    static func app() -> ConnectCardModel {
        #if DEBUG
        if SidebarFixtureMode.isActive { return ConnectFixtures.profileModel("signed-out") }
        if let fixture = ConnectFixtures.launchModel ?? ConnectFixtures.renderModel { return fixture }
        #endif
        return ConnectCardModel(client: .live())
    }

    var cards: [ConnectOwnerCard] {
        if case .cards(let cards) = phase { return cards }
        return []
    }

    /// Pairings shown with main's actions: every pairing that is not one of the relay's cards.
    var shownPairings: [ConnectHandle] { pairings.filter { pairing in !cards.contains { $0.ownerId == pairing.relayOwnerId } } }

    /// What the state sentence says without a card: "checking" while the pairings
    /// call is in flight, "cannot reach" once it failed, otherwise the relay's answer.
    var shownPhase: ConnectPhase {
        if case .noCard = phase, !pairingsKnown { return pairingsLoading ? .loading : .unreachable }
        return phase
    }

    /// Counts saves and account changes, so an older load never replaces a newer result.
    private var generation = 0
    private var syncedOwners: Set<String> = []

    func load() async {
        #if DEBUG
        if fixed { return }
        #endif
        guard BrainClient.isAvailable else {
            phase = .notSignedIn
            pairings = []
            return
        }
        let client = client
        let started = generation
        // A state already on screen stays while it reloads; only a first load shows "checking".
        // Pairings are applied as soon as the ARCA server answers, not after the relay.
        pairingsLoading = true
        let pairingsTask = Task { @MainActor in
            let loaded = try? await client.pairings()
            guard generation == started else { return loaded }
            pairingsLoading = false
            pairingsKnown = loaded != nil
            if let loaded { pairings = Self.sorted(loaded) }
            return loaded
        }
        var found: [ConnectOwnerCard]?
        do {
            found = try await client.mine()
        } catch ConnectError.signInRequired {
            if generation == started { phase = .notSignedIn }
        } catch {
            // A cancelled load (the view went away) says nothing about the service.
            if Task.isCancelled || error is CancellationError {
            } else if generation == started {
                // Cards already on screen stay; the line under them says the refresh failed.
                if cards.isEmpty { phase = .unreachable } else { refreshFailed = true }
            }
        }
        if let found, generation == started {
            phase = found.isEmpty ? .noCard : .cards(found)
            refreshFailed = false
            // The relay's copy is loaded now; a photo uploaded in this session gives way to it.
            uploadedPhotos = uploadedPhotos.filter { id, _ in found.contains { $0.ownerId == id && $0.photoUrl == nil } }
        }
        if let loaded = await pairingsTask.value, generation == started {
            // A relay card ARCA does not list yet: ask the server to record it, once per card.
            let missing = (found ?? []).filter { card in !loaded.contains { $0.relayOwnerId == card.ownerId } && !syncedOwners.contains(card.ownerId) }
            if !missing.isEmpty {
                syncedOwners.formUnion(missing.map(\.ownerId))
                if let synced = try? await client.sync(), generation == started { pairings = Self.sorted(synced) }
            }
        }
    }

    private static func sorted(_ handles: [ConnectHandle]) -> [ConnectHandle] {
        handles.sorted {
            let order = $0.handle.localizedStandardCompare($1.handle)
            return order == .orderedSame ? $0.relayOwnerId < $1.relayOwnerId : order == .orderedAscending
        }
    }

    /// The account behind this install changed: forget the proof and everything
    /// shown for the previous account, then reload.
    func accountChanged() async {
        await client.resetProof()
        generation += 1
        syncedOwners = []
        phase = .loading
        pairings = []
        pairingsKnown = false
        pairingsLoading = false
        refreshFailed = false
        uploadedPhotos = [:]
        await load()
    }

    /// Shows a saved card at once; the next load reads it back from the relay.
    func adopt(_ saved: ConnectOwnerCard, photo: Data?) {
        generation += 1
        if let photo { uploadedPhotos[saved.ownerId] = photo } else if saved.photoUrl == nil { uploadedPhotos[saved.ownerId] = nil }
        var current = cards
        if let index = current.firstIndex(where: { $0.ownerId == saved.ownerId }) { current[index] = saved } else { current.append(saved) }
        phase = .cards(current)
    }

    /// A new card's form starts with the ARCA profile the "My card" preview shows.
    func editorModel(for request: ConnectEditorRequest, profile: ArcaProfileClient.Profile? = nil) -> ConnectEditorModel {
        #if DEBUG
        if let fixtureEditor, fixtureEditor.0 == request { return fixtureEditor.1 }
        #endif
        // The same name the Profile header shows, without its "Me" placeholder.
        let name = [profile?.displayName, AccountDefaults.string("cloudAccountName"), UserDefaults.standard.string(forKey: "ownerName")]
            .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }.first { !$0.isEmpty } ?? ""
        let prefill = request.ownerId == nil
            ? ConnectCard(name: String(name.prefix(ConnectCard.nameLimit)),
                          company: String((profile?.company ?? "").prefix(ConnectCard.companyLimit)),
                          bio: String((profile?.headline ?? "").prefix(ConnectCard.bioLimit)))
            : nil
        return ConnectEditorModel(client: client, ownerId: request.ownerId, prefill: prefill)
    }

    #if DEBUG
    static func fixture(_ phase: ConnectPhase, pairings: [ConnectHandle] = [], refreshFailed: Bool = false,
                        client: ConnectCardClient) -> ConnectCardModel {
        let model = ConnectCardModel(client: client)
        model.phase = phase
        model.pairings = pairings
        model.pairingsKnown = true
        model.refreshFailed = refreshFailed
        model.fixed = true
        return model
    }
    #endif
}

/// One editor visit: loads the card from the relay, edits it, saves it.
@MainActor @Observable
final class ConnectEditorModel {
    enum Stage: Equatable { case loading, ready, failed }

    let client: ConnectCardClient
    var stage: Stage
    /// The card as the relay has it. Set as soon as a create or rename succeeds,
    /// so a retry continues instead of starting over.
    var existing: ConnectOwnerCard?
    var handle = ""
    var card = ConnectCard()
    /// Three rows; empty rows are dropped when saving.
    var links = ["", "", ""]
    var photo: ConnectPhotoChange = .keep
    /// The JPEG that will be uploaded, for the preview.
    var pickedPhoto: Data?
    var canRename = false
    var saving = false
    var error: ConnectError?
    /// Shown after the first save attempt so an untouched new card isn't red.
    var attempted = false
    /// The rename confirmation is open; only "Change handle" renames.
    var confirmingRename = false
    var saved = false
    /// A card was created here but the Keychain refused its owner token.
    var keyLost = false
    /// The card text the relay already has, so a retry does not resend it.
    private var savedCard: ConnectCard?
    #if DEBUG
    /// A fixture keeps its stage; `start()` does not load.
    var fixed = false
    #endif

    init(client: ConnectCardClient, ownerId: String?, prefill: ConnectCard? = nil) {
        self.client = client
        stage = ownerId == nil ? .ready : .loading
        if let ownerId { existing = ConnectOwnerCard(ownerId: ownerId, handle: "") }
        if let prefill { card = prefill }
    }

    var ownerId: String? { existing?.ownerId }
    /// No card exists on the relay yet: the editor creates one.
    var isNew: Bool { existing == nil }
    var handleChanged: Bool { existing.map { $0.handle != ConnectRules.normalizedHandle(handle) } ?? false }
    var handleEditable: Bool { isNew || canRename }
    var composed: ConnectCard {
        var out = card
        out.links = links
        return out.normalized
    }
    var problems: [ConnectCardProblem] { composed.problems }
    var handleValid: Bool { ConnectRules.isValidHandle(ConnectRules.normalizedHandle(handle)) }
    var photoURL: String? {
        if case .remove = photo { return nil }
        return existing?.photoUrl
    }
    var hasPhoto: Bool {
        if case .remove = photo { return false }
        return pickedPhoto != nil || existing?.photoUrl != nil
    }
    /// Done / Save do nothing while saving or while the rename confirmation is open.
    var canSubmit: Bool { !saving && !confirmingRename }

    /// Reads the card from the relay before anything can be edited.
    func start() async {
        #if DEBUG
        if fixed { return }
        #endif
        guard let ownerId, stage != .ready else { return }
        stage = .loading
        do {
            guard let found = try await client.mine().first(where: { $0.ownerId == ownerId }) else {
                error = .notYourCard
                stage = .failed
                return
            }
            fill(found, canRename: await client.canRename(ownerId: ownerId))
            stage = .ready
        } catch is CancellationError {
            stage = .loading
        } catch let failure as ConnectError {
            if Task.isCancelled { return }
            error = failure
            stage = .failed
        } catch {
            if Task.isCancelled { return }
            self.error = .network
            stage = .failed
        }
    }

    func fill(_ found: ConnectOwnerCard, canRename: Bool) {
        existing = found
        handle = found.handle
        card = found.card ?? ConnectCard()
        savedCard = found.card?.normalized
        links = Array((card.links + ["", "", ""]).prefix(max(3, card.links.count)))
        self.canRename = canRename
    }

    func pick(_ data: Data) {
        guard let jpeg = ConnectPhoto.jpeg(from: data) else {
            error = .badPhoto
            return
        }
        error = nil
        pickedPhoto = jpeg
        photo = .replace(jpeg)
        saved = false
    }

    func removePhoto() {
        pickedPhoto = nil
        photo = existing?.photoUrl == nil ? .keep : .remove
        saved = false
    }

    /// Done / Save: validates, and opens the rename confirmation instead of
    /// saving when the handle changed. True when the save may start now.
    func requestSave() -> Bool {
        guard canSubmit else { return false }
        attempted = true
        saved = false
        guard problems.isEmpty, handleValid else { return false }
        if handleChanged {
            confirmingRename = true
            return false
        }
        return true
    }

    func cancelRename() {
        confirmingRename = false
        if let existing { handle = existing.handle }
    }

    /// Runs one save; a second call while one runs does nothing. "Change handle"
    /// passes `confirmedRename`; every other caller is refused while the
    /// confirmation is open.
    func save(into model: ConnectCardModel?, confirmedRename: Bool = false) async -> Bool {
        guard !saving, !confirmingRename || confirmedRename else { return false }
        guard !handleChanged || confirmedRename else {
            confirmingRename = true
            return false
        }
        saving = true
        error = nil
        defer { saving = false }
        let text = composed
        let sendCard: ConnectCard? = savedCard == text ? nil : text
        do {
            let outcome = try await client.save(existing: existing, handle: handle, card: sendCard, photo: photo)
            finish(outcome.card, cardSent: true, photoSent: true, keyKept: outcome.keyKept, model: model)
            confirmingRename = false
            saved = true
            return true
        } catch {
            if let card = error.card {
                finish(card, cardSent: error.cardSaved, photoSent: error.photoSaved, keyKept: error.keyKept, model: model)
                confirmingRename = false
            }
            self.error = error.error
            return false
        }
    }

    /// Where the iPhone editor scrolls after Done: the first field the user must fix.
    var problemAnchor: String? {
        switch error {
        case .handleTaken?, .badHandle?, .tooManyCards?, .renameNeedsOwnerToken?: return "ring"
        case .badLinks?: return "links"
        case .badCard?: return "about"
        case .some: return "status"
        case nil: break
        }
        guard attempted else { return keyLost ? "status" : nil }
        if problems.contains(where: { if case .nameMissing = $0 { true } else if case .tooLong = $0 { true } else { false } }) { return "about" }
        if !problems.isEmpty { return "links" }
        if !handleValid { return "ring" }
        return keyLost ? "status" : nil
    }

    /// Remembers what reached the relay.
    private func finish(_ result: ConnectOwnerCard, cardSent: Bool, photoSent: Bool, keyKept: Bool, model: ConnectCardModel?) {
        // A card created here can be renamed here, as long as its key was kept.
        if existing == nil { canRename = keyKept }
        var result = result
        if !cardSent { result.card = existing?.card }
        existing = result
        handle = result.handle
        if cardSent { savedCard = composed }
        if photoSent { photo = .keep }
        if !keyKept { keyLost = true }
        model?.adopt(result, photo: photoSent ? pickedPhoto : nil)
    }
}
