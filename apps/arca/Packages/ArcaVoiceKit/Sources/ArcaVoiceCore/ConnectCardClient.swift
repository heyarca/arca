import Foundation

/// How the client reaches the network. Tests and DEBUG fixtures pass an
/// in-memory transport, so nothing there touches a server.
public struct ConnectTransport: Sendable {
    public var send: @Sendable (URLRequest) async throws -> (Data, Int)

    public init(send: @escaping @Sendable (URLRequest) async throws -> (Data, Int)) {
        self.send = send
    }

    /// URLSession with a hard limit per call: a blocked network or a server
    /// that never answers ends in `.network`, never in a spinner. Redirects are
    /// refused, so the account proof never reaches another host; the 3xx itself
    /// comes back and reads as "cannot reach".
    public static let live: ConnectTransport = {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 15
        configuration.timeoutIntervalForResource = 20
        configuration.waitsForConnectivity = false
        let session = URLSession(configuration: configuration, delegate: NoRedirects(), delegateQueue: nil)
        return ConnectTransport { request in
            let (data, response) = try await session.data(for: request)
            return (data, (response as? HTTPURLResponse)?.statusCode ?? 0)
        }
    }()

    final class NoRedirects: NSObject, URLSessionTaskDelegate, Sendable {
        func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                        newRequest request: URLRequest) async -> URLRequest? { nil }
    }
}

/// The relay owner token minted when ARCA creates a card. Only this device
/// keeps it; on iPhone it is also offered to ARCA Connect.
public struct ConnectOwnerCredentials: Codable, Sendable, Equatable {
    public var ownerId: String
    public var token: String
    public var handle: String?

    public init(ownerId: String, token: String, handle: String?) {
        self.ownerId = ownerId
        self.token = token
        self.handle = handle
    }
}

/// What the editor changes about the photo.
public enum ConnectPhotoChange: Sendable, Equatable {
    case keep
    case replace(Data)
    case remove
}

/// A finished editor save.
public struct ConnectSaveOutcome: Sendable, Equatable {
    public var card: ConnectOwnerCard
    /// False when a card was created here but this device could not keep its owner token.
    public var keyKept: Bool
}

/// A save that stopped part way. `card` is the relay's state after the steps
/// that succeeded (nil when nothing reached the relay), so a retry continues
/// instead of creating or renaming again.
public struct ConnectSaveFailure: Error, Sendable, Equatable {
    public var error: ConnectError
    public var card: ConnectOwnerCard?
    public var cardSaved: Bool
    public var photoSaved: Bool
    public var keyKept: Bool
}

/// ARCA Connect card management for a signed-in ARCA account (contract §4).
///
/// The ARCA server signs a short-lived proof of the account; the relay accepts
/// it for the card routes. The relay is the source of truth: the app reads
/// `mine` before editing and keeps no copy of its own.
public actor ConnectCardClient {
    public static let relayBaseURL = URL(string: "https://arca-connect.arca-labs.workers.dev")!

    private let transport: ConnectTransport
    private let relayBase: URL
    private let serverRequest: @Sendable (String, String) async -> URLRequest?
    private let storeOwner: @Sendable (ConnectOwnerCredentials) -> Bool
    private let storedOwner: @Sendable (String) -> ConnectOwnerCredentials?
    private let now: @Sendable () -> Date
    /// Keyed by the ARCA credentials that obtained it, so another credential never reuses it.
    private var proof: (value: String, expiresAt: Date, credential: String)?

    /// - Parameters:
    ///   - serverRequest: a request to `/api/brain/<path>` with this install's
    ///     ARCA credentials, or nil when none could be obtained. Only the
    ///     server's `sign_in_required` means "not signed in"; a missing
    ///     credential is the cloud being unreachable.
    ///   - storeOwner: keeps the owner token of a card created here; false when the Keychain refused.
    ///   - storedOwner: the owner token kept for an owner id, if this device created it.
    public init(transport: ConnectTransport,
                relayBase: URL = ConnectCardClient.relayBaseURL,
                serverRequest: @escaping @Sendable (String, String) async -> URLRequest?,
                storeOwner: @escaping @Sendable (ConnectOwnerCredentials) -> Bool = { _ in true },
                storedOwner: @escaping @Sendable (String) -> ConnectOwnerCredentials? = { _ in nil },
                now: @escaping @Sendable () -> Date = { Date() }) {
        self.transport = transport
        self.relayBase = relayBase
        self.serverRequest = serverRequest
        self.storeOwner = storeOwner
        self.storedOwner = storedOwner
        self.now = now
    }

    /// The app's client: `BrainClient` credentials, the Keychain owner store, the real network.
    public static func live() -> ConnectCardClient {
        ConnectCardClient(transport: .live,
                          serverRequest: { path, method in
                              if let request = BrainClient.request(path, method: method) { return request }
                              // A fresh install mints its device token first, as `ArcaProfileClient` does.
                              guard await ArcaCloudAccount.linkCode() != nil else { return nil }
                              return BrainClient.request(path, method: method)
                          },
                          storeOwner: { ConnectOwnerStore.save($0) },
                          storedOwner: { ConnectOwnerStore.load(ownerId: $0) })
    }

    // MARK: - ARCA server

    /// A cached proof, renewed 60 s before it expires.
    func currentProof() async throws -> String {
        guard let request = await serverRequest("connect/proof", "POST") else { throw ConnectError.network }
        let credential = [request.value(forHTTPHeaderField: "x-arca-device"), request.value(forHTTPHeaderField: "x-arca-token")]
            .map { $0 ?? "" }.joined(separator: "|")
        if let proof, proof.credential == credential, now() < proof.expiresAt.addingTimeInterval(-60) { return proof.value }
        struct Reply: Decodable { let proof: String; let expiresAt: Date }
        let (data, status) = try await send(request)
        guard status == 200 else { throw ConnectError.from(status: status, data: data, origin: .proof) }
        guard let reply = try? PeopleClient.decoder.decode(Reply.self, from: data) else {
            throw ConnectError.unexpected(status: 200, code: nil)
        }
        proof = (reply.proof, reply.expiresAt, credential)
        return reply.proof
    }

    /// Forgets the proof: the account behind this install changed (linked,
    /// signed in as someone else, switched).
    public func resetProof() { proof = nil }

    /// Asks the ARCA server to record the account's relay cards as its pairings.
    @discardableResult
    public func sync() async throws -> [ConnectHandle] {
        let data = try await server("connect/sync", method: "POST")
        return try decodeHandles(data)
    }

    /// Pairings ARCA already lists, including ones recorded by older Connect builds.
    public func pairings() async throws -> [ConnectHandle] {
        try decodeHandles(try await server("people/connect-handle", method: "GET"))
    }

    private func decodeHandles(_ data: Data) throws -> [ConnectHandle] {
        guard let reply = try? PeopleClient.decoder.decode(PeopleClient.ConnectHandlesReply.self, from: data) else {
            throw ConnectError.unexpected(status: 200, code: nil)
        }
        return reply.handles
    }

    private func server(_ path: String, method: String) async throws -> Data {
        guard let request = await serverRequest(path, method) else { throw ConnectError.network }
        let (data, status) = try await send(request)
        guard status == 200 else { throw ConnectError.from(status: status, data: data, origin: .server) }
        return data
    }

    // MARK: - Relay

    public func mine() async throws -> [ConnectOwnerCard] {
        struct Reply: Decodable { let owners: [ConnectOwnerCard] }
        let data = try await relay("owners/mine", method: "GET", ok: [200])
        guard let reply = try? JSONDecoder().decode(Reply.self, from: data) else {
            throw ConnectError.unexpected(status: 200, code: nil)
        }
        return reply.owners
    }

    /// Registers `handle` as a new card bound to the account and keeps its owner token.
    public func create(handle: String) async throws -> (card: ConnectOwnerCard, keyKept: Bool) {
        let handle = ConnectRules.normalizedHandle(handle)
        guard ConnectRules.isValidHandle(handle) else { throw ConnectError.badHandle }
        struct Reply: Decodable { let ownerId: String; let handle: String; let token: String }
        let data = try await relay("owners", method: "POST", ok: [200, 201], json: ["handle": handle])
        guard let reply = try? JSONDecoder().decode(Reply.self, from: data) else {
            throw ConnectError.unexpected(status: 201, code: nil)
        }
        let kept = storeOwner(ConnectOwnerCredentials(ownerId: reply.ownerId, token: reply.token, handle: reply.handle))
        return (ConnectOwnerCard(ownerId: reply.ownerId, handle: reply.handle), kept)
    }

    /// Whether this device can rename the card: only with the owner token it
    /// kept when it created the card (the relay refuses a rename by account proof).
    public func canRename(ownerId: String) -> Bool { storedOwner(ownerId) != nil }

    /// Renames a card created on this device, with its bearer owner token. The
    /// old handle becomes free for anyone.
    public func rename(ownerId: String, handle: String) async throws -> String {
        let handle = ConnectRules.normalizedHandle(handle)
        guard ConnectRules.isValidHandle(handle) else { throw ConnectError.badHandle }
        guard var kept = storedOwner(ownerId) else { throw ConnectError.renameNeedsOwnerToken }
        var request = URLRequest(url: relayBase.appendingPathComponent("owners"))
        request.httpMethod = "POST"
        request.setValue("Bearer \(kept.token)", forHTTPHeaderField: "authorization")
        // With a token the relay no longer knows, this makes it answer 401 instead of creating an owner.
        request.setValue(ownerId, forHTTPHeaderField: "x-arca-owner")
        request.setValue("application/json", forHTTPHeaderField: "content-type")
        request.httpBody = try JSONEncoder().encode(["handle": handle])
        let (data, status) = try await send(request)
        guard status == 200 else { throw ConnectError.from(status: status, data: data, origin: .relay) }
        struct Reply: Decodable { let handle: String }
        let renamed = (try? JSONDecoder().decode(Reply.self, from: data))?.handle ?? handle
        kept.handle = renamed
        _ = storeOwner(kept)
        return renamed
    }

    /// Replaces the whole public card. `avatar` and `socials` go back as read.
    public func saveCard(ownerId: String, card: ConnectCard) async throws -> ConnectCard {
        let card = card.normalized
        if let problem = card.problems.first {
            if case .nameMissing = problem { throw ConnectError.badCard }
            if case .tooLong = problem { throw ConnectError.badCard }
            throw ConnectError.badLinks
        }
        let body = try JSONEncoder().encode(card)
        let data = try await relay("profile", method: "PUT", owner: ownerId, ok: [200], body: body)
        return (try? JSONDecoder().decode(ConnectCard.self, from: data)) ?? card
    }

    /// Uploads a JPEG of at most 150 KB (see `ConnectPhoto.jpeg`). Returns the public photo URL.
    public func putPhoto(ownerId: String, jpeg: Data) async throws -> String? {
        guard jpeg.count <= ConnectRules.maxPhotoBytes else { throw ConnectError.photoTooLarge }
        guard ConnectRules.isAcceptablePhoto(jpeg) else { throw ConnectError.badPhoto }
        struct Reply: Decodable { let photoUrl: String? }
        let data = try await relay("photo", method: "PUT", owner: ownerId, ok: [200], body: jpeg, contentType: "image/jpeg")
        return (try? JSONDecoder().decode(Reply.self, from: data))?.photoUrl
    }

    public func deletePhoto(ownerId: String) async throws {
        _ = try await relay("photo", method: "DELETE", owner: ownerId, ok: [200, 204])
    }

    // MARK: - Editor save

    /// Applies one editor save: create or rename, card, photo, then `sync` on
    /// the ARCA server (also after a partial change). `existing` is the card as
    /// the relay has it (nil for a new card); `card` nil means the card text is
    /// already saved. A failure carries what already reached the relay.
    public func save(existing: ConnectOwnerCard?, handle: String, card: ConnectCard?,
                     photo: ConnectPhotoChange) async throws(ConnectSaveFailure) -> ConnectSaveOutcome {
        let handle = ConnectRules.normalizedHandle(handle)
        func fail(_ error: ConnectError) -> ConnectSaveFailure {
            ConnectSaveFailure(error: error, card: nil, cardSaved: false, photoSaved: false, keyKept: true)
        }
        let card = card?.normalized
        if let problem = card?.problems.first {
            switch problem {
            case .nameMissing, .tooLong: throw fail(.badCard)
            default: throw fail(.badLinks)
            }
        }
        guard ConnectRules.isValidHandle(handle) else { throw fail(.badHandle) }
        if case .replace(let jpeg) = photo, jpeg.count > ConnectRules.maxPhotoBytes { throw fail(.photoTooLarge) }
        if let existing, existing.handle != handle, storedOwner(existing.ownerId) == nil { throw fail(.renameNeedsOwnerToken) }

        var result = existing
        var changed = false, cardSaved = false, photoSaved = false, keyKept = true
        do {
            if let current = result {
                if current.handle != handle {
                    result?.handle = try await rename(ownerId: current.ownerId, handle: handle)
                    changed = true
                }
            } else {
                do {
                    let created = try await create(handle: handle)
                    result = created.card
                    keyKept = created.keyKept
                } catch ConnectError.handleTaken {
                    // The answer to an earlier create may have been lost: continue only
                    // with a card of this account that can only be that create's result,
                    // an owner with no card and no photo yet. Any card with content stays
                    // "taken", so it is never overwritten by this form. Its owner token
                    // never arrived, so this device holds no key for it.
                    guard let own = try await mine().first(where: { $0.handle == handle && $0.card == nil && $0.photoUrl == nil })
                    else { throw ConnectError.handleTaken }
                    result = own
                    keyKept = storedOwner(own.ownerId) != nil
                }
                changed = true
            }
            guard let ownerId = result?.ownerId else { throw ConnectError.unexpected(status: 0, code: nil) }
            if let card {
                result?.card = try await saveCard(ownerId: ownerId, card: card)
                cardSaved = true
                changed = true
            }
            switch photo {
            case .keep: break
            case .replace(let jpeg): result?.photoUrl = try await putPhoto(ownerId: ownerId, jpeg: jpeg)
            case .remove:
                try await deletePhoto(ownerId: ownerId)
                result?.photoUrl = nil
            }
            if photo != .keep { photoSaved = true; changed = true }
        } catch {
            if changed { _ = try? await sync() }
            throw ConnectSaveFailure(error: error as? ConnectError ?? .network, card: changed ? result : nil,
                                     cardSaved: cardSaved, photoSaved: photoSaved, keyKept: keyKept)
        }
        if changed { _ = try? await sync() }
        // `result` is set: either `existing` or the card created above.
        return ConnectSaveOutcome(card: result!, keyKept: keyKept)
    }

    // MARK: - Wire

    private func relay(_ path: String, method: String, owner: String? = nil, ok: Set<Int>,
                       json: [String: String]? = nil, body: Data? = nil,
                       contentType: String = "application/json", retried: Bool = false) async throws -> Data {
        var request = URLRequest(url: relayBase.appendingPathComponent(path))
        request.httpMethod = method
        request.setValue(try await currentProof(), forHTTPHeaderField: "x-arca-proof")
        if let owner { request.setValue(owner, forHTTPHeaderField: "x-arca-owner") }
        if let json { request.httpBody = try JSONEncoder().encode(json) }
        if let body { request.httpBody = body }
        if request.httpBody != nil { request.setValue(contentType, forHTTPHeaderField: "content-type") }
        let (data, status) = try await send(request)
        if ok.contains(status) { return data }
        let error = ConnectError.from(status: status, data: data, origin: .relay)
        if error == .badProof {
            // A proof the relay refuses is never reused; one fresh try covers clock drift.
            proof = nil
            if !retried {
                return try await relay(path, method: method, owner: owner, ok: ok, json: json, body: body,
                                       contentType: contentType, retried: true)
            }
        }
        throw error
    }

    private func send(_ request: URLRequest) async throws -> (Data, Int) {
        do { return try await transport.send(request) }
        catch let error as ConnectError { throw error }
        catch { throw ConnectError.network }
    }
}
