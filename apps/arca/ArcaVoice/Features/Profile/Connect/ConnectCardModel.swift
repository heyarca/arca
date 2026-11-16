import SwiftUI
import ArcaVoiceKit

/// What the Profile "ARCA Connect" card shows (contract §4).
enum ConnectPhase: Equatable {
    case loading
    case notSignedIn
    case create
    case olderPairing([ConnectHandle])
    case cards([ConnectOwnerCard])
    case unreachable
}

/// Opens the card editor: an existing card by owner id, or a new card.
struct ConnectEditorRequest: Identifiable, Hashable {
    var ownerId: String?
    var id: String { ownerId ?? "new" }
}

/// The Profile card's state. The relay is the source of truth: every load asks
/// it again (`ConnectCardClient.overview`), and nothing is cached on disk.
@MainActor @Observable
final class ConnectCardModel {
    var phase: ConnectPhase = .loading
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
        if let fixture = ConnectFixtures.launchModel ?? ConnectFixtures.renderModel { return fixture }
        #endif
        return ConnectCardModel(client: .live())
    }

    var card: ConnectOwnerCard? {
        if case .cards(let cards) = phase { return cards.first }
        return nil
    }

    func load() async {
        #if DEBUG
        if fixed { return }
        #endif
        // A card already on screen stays while it refreshes.
        if card == nil { phase = .loading }
        do {
            phase = switch try await client.overview() {
            case .notSignedIn: .notSignedIn
            case .create: .create
            case .olderPairing(let handles): .olderPairing(handles)
            case .cards(let cards): .cards(cards)
            }
        } catch {
            phase = .unreachable
        }
    }

    /// Shows a saved card at once; the next load reads it back from the relay.
    func adopt(_ saved: ConnectOwnerCard, photo: Data?) {
        if let photo { uploadedPhotos[saved.ownerId] = photo } else if saved.photoUrl == nil { uploadedPhotos[saved.ownerId] = nil }
        var cards: [ConnectOwnerCard] = if case .cards(let current) = phase { current } else { [] }
        if let index = cards.firstIndex(where: { $0.ownerId == saved.ownerId }) { cards[index] = saved } else { cards.insert(saved, at: 0) }
        phase = .cards(cards)
    }

    func editorModel(for request: ConnectEditorRequest) -> ConnectEditorModel {
        #if DEBUG
        if let fixtureEditor, fixtureEditor.0 == request { return fixtureEditor.1 }
        #endif
        return ConnectEditorModel(client: client, ownerId: request.ownerId)
    }

    #if DEBUG
    static func fixture(_ phase: ConnectPhase, client: ConnectCardClient) -> ConnectCardModel {
        let model = ConnectCardModel(client: client)
        model.phase = phase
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
    let ownerId: String?
    var stage: Stage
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
    var confirmingRename = false
    var saved = false
    #if DEBUG
    /// A fixture keeps its stage; `start()` does not load.
    var fixed = false
    #endif

    init(client: ConnectCardClient, ownerId: String?) {
        self.client = client
        self.ownerId = ownerId
        stage = ownerId == nil ? .ready : .loading
    }

    var isNew: Bool { ownerId == nil }
    var handleChanged: Bool { existing.map { $0.handle != handle } ?? false }
    var handleEditable: Bool { isNew || canRename }
    var composed: ConnectCard {
        var out = card
        out.links = links
        return out.normalized
    }
    var problems: [ConnectCardProblem] { composed.problems }
    var handleValid: Bool { ConnectRules.isValidHandle(handle) }
    var photoURL: String? {
        if case .remove = photo { return nil }
        return existing?.photoUrl
    }
    var hasPhoto: Bool {
        if case .remove = photo { return false }
        return pickedPhoto != nil || existing?.photoUrl != nil
    }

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
        } catch let failure as ConnectError {
            error = failure
            stage = .failed
        } catch {
            self.error = .network
            stage = .failed
        }
    }

    func fill(_ found: ConnectOwnerCard, canRename: Bool) {
        existing = found
        handle = found.handle
        card = found.card ?? ConnectCard()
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
    }

    func removePhoto() {
        pickedPhoto = nil
        photo = existing?.photoUrl == nil ? .keep : .remove
    }

    /// First step of saving: validates, and asks to confirm a handle change.
    func requestSave() -> Bool {
        attempted = true
        saved = false
        guard problems.isEmpty, handleValid else { return false }
        if handleChanged && !confirmingRename {
            confirmingRename = true
            return false
        }
        return true
    }

    func cancelRename() {
        confirmingRename = false
        if let existing { handle = existing.handle }
    }

    func save(into model: ConnectCardModel?) async -> Bool {
        saving = true
        error = nil
        defer { saving = false }
        do {
            let result = try await client.save(existing: existing, handle: handle, card: composed, photo: photo)
            model?.adopt(result, photo: pickedPhoto)
            existing = result
            handle = result.handle
            photo = .keep
            confirmingRename = false
            saved = true
            return true
        } catch let failure as ConnectError {
            error = failure
        } catch {
            self.error = .network
        }
        return false
    }
}
