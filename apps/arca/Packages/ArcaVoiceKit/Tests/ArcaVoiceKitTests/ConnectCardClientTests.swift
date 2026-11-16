import CoreGraphics
import Foundation
import ImageIO
import Testing
@testable import ArcaVoiceCore

/// The ARCA Connect card client against an in-process fake of the ARCA server
/// and the relay (contract §4 and §7). Nothing here opens a socket.
@Suite struct ConnectCardClientTests {
    /// Records every request and answers from a small model of both services.
    final class Fake: @unchecked Sendable {
        private let lock = NSLock()
        var requests: [URLRequest] = []
        var bodies: [Data] = []
        var proofCalls = 0
        var proofStatus = 200
        var proofError: String?
        var proofLifetime: TimeInterval = 300
        var owners: [ConnectOwnerCard] = []
        var cards: [String: Data] = [:]
        var pairings: [ConnectHandle] = []
        var relayOverride: (status: Int, body: String)?
        var syncStatus = 200
        var failNetwork = false
        var rejectProofOnce = false
        var now = Date(timeIntervalSince1970: 2_000_000_000)

        func handle(_ request: URLRequest) throws -> (Data, Int) {
            lock.lock(); defer { lock.unlock() }
            requests.append(request)
            bodies.append(request.httpBody ?? Data())
            if failNetwork { throw URLError(.notConnectedToInternet) }
            let url = request.url!
            let method = request.httpMethod ?? "GET"
            if url.host == "arca.test" {
                switch (method, url.path) {
                case ("POST", "/api/brain/connect/proof"):
                    proofCalls += 1
                    if let proofError { return (json(["error": proofError]), proofStatus) }
                    let expires = ISO8601DateFormatter().string(from: now.addingTimeInterval(proofLifetime))
                    return (json(["proof": "proof-\(proofCalls)", "expiresAt": expires]), proofStatus)
                case ("POST", "/api/brain/connect/sync"):
                    guard syncStatus == 200 else { return (json(["error": "relay_unreachable"]), syncStatus) }
                    return (handlesJSON(owners.map { ConnectHandle(handle: $0.handle, relayOwnerId: $0.ownerId, linkedAt: now) }), 200)
                case ("GET", "/api/brain/people/connect-handle"):
                    return (handlesJSON(pairings), 200)
                default: return (json(["error": "not_found"]), 404)
                }
            }
            #expect(url.host == "relay.test")
            let bearer = request.value(forHTTPHeaderField: "authorization")
            if let bearer {
                // Owner-token scope: only a rename, and never together with a proof.
                #expect(request.value(forHTTPHeaderField: "x-arca-proof") == nil)
                #expect(method == "POST" && url.path == "/owners")
                let handle = (try! JSONSerialization.jsonObject(with: request.httpBody!) as! [String: String])["handle"]!
                guard let i = owners.firstIndex(where: { bearer == "Bearer test-token-\($0.ownerId)" }) else { return (json(["error": "unauthorized"]), 401) }
                if owners.contains(where: { $0.handle == handle && $0.ownerId != owners[i].ownerId }) { return (json(["error": "handle_taken"]), 409) }
                owners[i].handle = handle
                return (json(["ownerId": owners[i].ownerId, "handle": handle]), 200)
            }
            #expect(request.value(forHTTPHeaderField: "x-arca-proof")?.hasPrefix("proof-") == true)
            if rejectProofOnce { rejectProofOnce = false; return (json(["error": "bad_proof"]), 401) }
            if let relayOverride { return (Data(relayOverride.body.utf8), relayOverride.status) }
            let owner = request.value(forHTTPHeaderField: "x-arca-owner")
            switch (method, url.path) {
            case ("GET", "/owners/mine"):
                let rows = owners.map { o -> [String: Any] in
                    var row: [String: Any] = ["ownerId": o.ownerId, "handle": o.handle, "photoUrl": o.photoUrl ?? NSNull()]
                    row["card"] = cards[o.ownerId].flatMap { try? JSONSerialization.jsonObject(with: $0) } ?? NSNull()
                    return row
                }
                return (try! JSONSerialization.data(withJSONObject: ["owners": rows]), 200)
            case ("POST", "/owners"):
                let handle = (try! JSONSerialization.jsonObject(with: request.httpBody!) as! [String: String])["handle"]!
                // Contract §8: card scope never renames.
                if owner != nil { return (json(["error": "rename_needs_owner_token"]), 403) }
                if owners.contains(where: { $0.handle == handle }) { return (json(["error": "handle_taken"]), 409) }
                if owners.count >= 3 { return (json(["error": "too_many_cards"]), 409) }
                let id = "owner-\(owners.count + 1)"
                owners.append(ConnectOwnerCard(ownerId: id, handle: handle))
                return (json(["ownerId": id, "handle": handle, "token": "test-token-\(id)"]), 201)
            case ("PUT", "/profile"):
                guard let owner, owners.contains(where: { $0.ownerId == owner }) else { return (json(["error": "not_your_card"]), 403) }
                cards[owner] = request.httpBody
                return (request.httpBody!, 200)
            case ("PUT", "/photo"):
                guard let owner, let i = owners.firstIndex(where: { $0.ownerId == owner }) else { return (json(["error": "not_your_card"]), 403) }
                #expect(request.value(forHTTPHeaderField: "content-type") == "image/jpeg")
                owners[i].photoUrl = "https://relay.test/photo/\(owners[i].handle)?v=1"
                return (json(["photoUrl": owners[i].photoUrl!]), 200)
            case ("DELETE", "/photo"):
                guard let owner, let i = owners.firstIndex(where: { $0.ownerId == owner }) else { return (json(["error": "not_your_card"]), 403) }
                owners[i].photoUrl = nil
                return (Data(), 204)
            default: return (json(["error": "not_found"]), 404)
            }
        }

        func json(_ object: [String: String]) -> Data { try! JSONSerialization.data(withJSONObject: object) }
        func handlesJSON(_ handles: [ConnectHandle]) -> Data {
            let f = ISO8601DateFormatter()
            let rows = handles.map { ["handle": $0.handle, "relayOwnerId": $0.relayOwnerId, "linkedAt": f.string(from: $0.linkedAt)] }
            return try! JSONSerialization.data(withJSONObject: ["handles": rows])
        }
        func paths() -> [String] { lock.lock(); defer { lock.unlock() }; return requests.map { "\($0.httpMethod ?? "GET") \($0.url!.path)" } }
    }

    final class Keep: @unchecked Sendable {
        private let lock = NSLock()
        var stored: [String: ConnectOwnerCredentials] = [:]
        func save(_ c: ConnectOwnerCredentials) { lock.lock(); stored[c.ownerId] = c; lock.unlock() }
        func load(_ id: String) -> ConnectOwnerCredentials? { lock.lock(); defer { lock.unlock() }; return stored[id] }
    }

    func client(_ fake: Fake, keep: Keep = Keep(), signedIn: Bool = true) -> ConnectCardClient {
        ConnectCardClient(
            transport: ConnectTransport { try fake.handle($0) },
            relayBase: URL(string: "https://relay.test")!,
            serverRequest: { path, method in
                guard signedIn else { return nil }
                var r = URLRequest(url: URL(string: "https://arca.test/api/brain")!.appendingPathComponent(path))
                r.httpMethod = method
                r.setValue("d1.test.sig", forHTTPHeaderField: "x-arca-device")
                return r
            },
            storeOwner: { keep.save($0) }, storedOwner: { keep.load($0) },
            now: { fake.now })
    }

    // MARK: Card model

    @Test func cardRoundTripsAvatarAndSocialsUntouched() throws {
        let raw = #"{"name":"Min Park","role":"Founder","company":"Arca Labs","bio":"b","links":["https://arca.app"],"avatar":7,"socials":{"x":"https://x.com/min","linkedin":"https://www.linkedin.com/in/min"}}"#
        var card = try JSONDecoder().decode(ConnectCard.self, from: Data(raw.utf8))
        card.role = "CEO"
        let back = try JSONSerialization.jsonObject(with: JSONEncoder().encode(card)) as! [String: Any]
        #expect(back["avatar"] as? Int == 7)
        #expect((back["socials"] as? [String: String]) == ["x": "https://x.com/min", "linkedin": "https://www.linkedin.com/in/min"])
        #expect(back["role"] as? String == "CEO")
    }

    @Test func cardWithoutOptionalFieldsDecodes() throws {
        let card = try JSONDecoder().decode(ConnectCard.self, from: Data(#"{"name":"A","avatar":null}"#.utf8))
        #expect(card.links.isEmpty && card.role.isEmpty && card.avatar == .null && card.socials == .null)
    }

    @Test func validationFollowsTheRelayRules() {
        #expect(ConnectCard(name: "  ").problems == [.nameMissing])
        #expect(ConnectCard(name: String(repeating: "a", count: 40)).problems.isEmpty)
        #expect(ConnectCard(name: String(repeating: "a", count: 41)).problems == [.tooLong(.name)])
        #expect(ConnectCard(name: "a", role: String(repeating: "r", count: 81)).problems == [.tooLong(.role)])
        #expect(ConnectCard(name: "a", company: String(repeating: "c", count: 81)).problems == [.tooLong(.company)])
        #expect(ConnectCard(name: "a", bio: String(repeating: "b", count: 121)).problems == [.tooLong(.bio)])
        #expect(ConnectCard(name: "a", bio: String(repeating: "가", count: 120)).problems.isEmpty)
        // JavaScript counts UTF-16 units: an emoji is two.
        #expect(ConnectCard(name: String(repeating: "😀", count: 21)).problems == [.tooLong(.name)])
        let four = ["https://a.com", "https://b.com", "https://c.com", "https://d.com"]
        #expect(ConnectCard(name: "a", links: four).problems == [.tooManyLinks])
        #expect(ConnectCard(name: "a", links: ["http://a.com"]).problems == [.linkNotHTTPS(0)])
        #expect(ConnectCard(name: "a", links: ["https://localhost"]).problems == [.linkInvalid(0)])
        #expect(ConnectCard(name: "a", links: ["https://user@a.com"]).problems == [.linkInvalid(0)])
        #expect(ConnectCard(name: "a", links: ["https://a.com/" + String(repeating: "p", count: 187)]).problems == [.linkTooLong(0)])
        #expect(ConnectCard(name: "a", links: ["https://a.com/" + String(repeating: "p", count: 186)]).problems.isEmpty)
        #expect(ConnectCard(name: " a ", links: ["", " https://a.com/x "]).normalized.links == ["https://a.com/x"])
    }

    @Test func handleAndPhotoRules() {
        for ok in ["a", "min", "0x", "a_b-c", String(repeating: "a", count: 32)] { #expect(ConnectRules.isValidHandle(ok)) }
        for bad in ["", "_a", "-a", "Min", "a b", "민", String(repeating: "a", count: 33), "a.b"] { #expect(!ConnectRules.isValidHandle(bad)) }
        #expect(ConnectRules.isAcceptablePhoto(Data([0xFF, 0xD8, 0xFF, 0xE0])))
        #expect(!ConnectRules.isAcceptablePhoto(Data([0x89, 0x50, 0x4E, 0x47])))
        #expect(!ConnectRules.isAcceptablePhoto(Data([0xFF, 0xD8, 0xFF]) + Data(count: 150 * 1024)))
    }

    @Test func errorMapping() {
        func map(_ status: Int, _ code: String?, _ origin: ConnectError.Origin = .relay) -> ConnectError {
            let body = code.map { Data(#"{"error":"\#($0)"}"#.utf8) } ?? Data("<html>".utf8)
            return ConnectError.from(status: status, data: body, origin: origin)
        }
        #expect(map(403, "sign_in_required", .server) == .signInRequired)
        #expect(map(401, "unauthorized", .server) == .signInRequired)
        #expect(map(409, "handle_taken") == .handleTaken)
        #expect(map(400, "bad_handle") == .badHandle)
        #expect(map(400, "bad_card") == .badCard)
        #expect(map(400, "bad_links") == .badLinks)
        #expect(map(409, "too_many_cards") == .tooManyCards)
        #expect(map(403, "not_your_card") == .notYourCard)
        #expect(map(403, "rename_needs_owner_token") == .renameNeedsOwnerToken)
        #expect(map(401, "bad_proof") == .badProof)
        #expect(map(413, "too_large") == .photoTooLarge)
        #expect(map(503, "connect_proof_unconfigured", .server) == .unavailable)
        #expect(map(503, "account_login_unavailable") == .unavailable)
        #expect(map(502, "relay_unreachable", .server) == .unavailable)
        #expect(map(503, nil) == .unavailable)
        #expect(map(404, nil) == .unexpected(status: 404, code: nil))
        #expect(map(404, nil).isUnreachable && ConnectError.network.isUnreachable && ConnectError.unavailable.isUnreachable)
        #expect(!ConnectError.handleTaken.isUnreachable && !ConnectError.signInRequired.isUnreachable)
    }

    // MARK: Overview

    @Test func overviewStates() async throws {
        let fake = Fake()
        // No credential could be obtained: the cloud is unreachable, not "signed out".
        await #expect(throws: ConnectError.network) { try await client(fake, signedIn: false).overview() }
        fake.proofStatus = 403; fake.proofError = "sign_in_required"
        #expect(try await client(fake).overview() == .notSignedIn)
        fake.proofStatus = 200; fake.proofError = nil
        #expect(try await client(fake).overview() == .create)
        fake.pairings = [ConnectHandle(handle: "old", relayOwnerId: "r1", linkedAt: fake.now)]
        #expect(try await client(fake).overview() == .olderPairing(fake.pairings))
        fake.owners = [ConnectOwnerCard(ownerId: "o1", handle: "min")]
        fake.cards["o1"] = Data(#"{"name":"Min","links":[],"avatar":3,"socials":null}"#.utf8)
        guard case .cards(let cards) = try await client(fake).overview() else { Issue.record("expected cards"); return }
        #expect(cards.first?.card?.name == "Min" && cards.first?.card?.avatar == .int(3))
    }

    @Test func unreachableServicesThrowInsteadOfHanging() async {
        let fake = Fake()
        fake.failNetwork = true
        await #expect(throws: ConnectError.network) { try await client(fake).overview() }
        fake.failNetwork = false
        fake.proofStatus = 503; fake.proofError = "connect_proof_unconfigured"
        await #expect(throws: ConnectError.unavailable) { try await client(fake).overview() }
        fake.proofStatus = 200; fake.proofError = nil
        fake.relayOverride = (503, #"{"error":"account_login_unavailable"}"#)
        await #expect(throws: ConnectError.unavailable) { try await client(fake).overview() }
        // Routes not deployed yet: a 404 page is "cannot reach", not a crash.
        fake.relayOverride = (404, "Not Found")
        await #expect(throws: ConnectError.unexpected(status: 404, code: nil)) { try await client(fake).overview() }
    }

    // MARK: Proof

    @Test func proofIsCachedUntilSixtySecondsBeforeExpiry() async throws {
        let fake = Fake()
        let c = client(fake)
        _ = try await c.mine()
        _ = try await c.mine()
        #expect(fake.proofCalls == 1)
        fake.now = fake.now.addingTimeInterval(239)
        _ = try await c.mine()
        #expect(fake.proofCalls == 1)
        fake.now = fake.now.addingTimeInterval(2)
        _ = try await c.mine()
        #expect(fake.proofCalls == 2)
    }

    @Test func aRefusedProofIsRenewedOnce() async throws {
        let fake = Fake()
        let c = client(fake)
        _ = try await c.mine()
        fake.rejectProofOnce = true
        _ = try await c.mine()
        #expect(fake.proofCalls == 2)
        fake.relayOverride = (401, #"{"error":"bad_proof"}"#)
        await #expect(throws: ConnectError.badProof) { try await c.mine() }
    }

    // MARK: Create, rename, save

    @Test func createKeepsTheOwnerTokenAndSyncs() async throws {
        let fake = Fake(), keep = Keep()
        let c = client(fake, keep: keep)
        var card = ConnectCard(name: "Min Park", role: "Founder", company: "Arca Labs", bio: "Hi", links: ["https://arca.app"])
        card.avatar = .int(2)
        let saved = try await c.save(existing: nil, handle: "min", card: card, photo: .replace(Data([0xFF, 0xD8, 0xFF, 0xE0, 1])))
        #expect(saved.ownerId == "owner-1" && saved.handle == "min" && saved.card?.name == "Min Park")
        #expect(saved.photoUrl == "https://relay.test/photo/min?v=1")
        #expect(keep.load("owner-1") == ConnectOwnerCredentials(ownerId: "owner-1", token: "test-token-owner-1", handle: "min"))
        let relayAndServer = fake.paths().filter { $0 != "POST /api/brain/connect/proof" }
        #expect(relayAndServer == ["POST /owners", "PUT /profile", "PUT /photo", "POST /api/brain/connect/sync"])
        // Create sends no owner; the card calls name the new owner.
        #expect(fake.requests[1].value(forHTTPHeaderField: "x-arca-owner") == nil)
        #expect(fake.requests.last { $0.url!.path == "/profile" }?.value(forHTTPHeaderField: "x-arca-owner") == "owner-1")
    }

    @Test func editSendsAvatarAndSocialsBackUnchanged() async throws {
        let fake = Fake()
        fake.owners = [ConnectOwnerCard(ownerId: "o1", handle: "min")]
        fake.cards["o1"] = Data(#"{"name":"Min","role":"","company":"","bio":"","links":[],"avatar":5,"socials":{"x":"https://x.com/min"}}"#.utf8)
        let c = client(fake)
        let existing = try await c.mine()[0]
        var card = existing.card!
        card.bio = "New line"
        _ = try await c.save(existing: existing, handle: "min", card: card, photo: .keep)
        let sent = try JSONSerialization.jsonObject(with: fake.cards["o1"]!) as! [String: Any]
        #expect(sent["avatar"] as? Int == 5)
        #expect(sent["socials"] as? [String: String] == ["x": "https://x.com/min"])
        #expect(sent["bio"] as? String == "New line")
        #expect(!fake.paths().contains("POST /owners"))
    }

    @Test func renameUpdatesTheKeptHandle() async throws {
        let fake = Fake(), keep = Keep()
        let c = client(fake, keep: keep)
        let created = try await c.save(existing: nil, handle: "min", card: ConnectCard(name: "Min"), photo: .keep)
        let renamed = try await c.save(existing: created, handle: "minpark", card: ConnectCard(name: "Min"), photo: .remove)
        #expect(renamed.handle == "minpark" && renamed.photoUrl == nil)
        #expect(keep.load("owner-1")?.handle == "minpark")
        #expect(fake.paths().contains("DELETE /photo"))
        let rename = try #require(fake.requests.last { $0.httpMethod == "POST" && $0.url!.path == "/owners" })
        #expect(rename.value(forHTTPHeaderField: "authorization") == "Bearer test-token-owner-1")
        #expect(rename.value(forHTTPHeaderField: "x-arca-owner") == nil)
    }

    @Test func aCardMadeElsewhereCannotBeRenamedHere() async throws {
        let fake = Fake(), keep = Keep()
        fake.owners = [ConnectOwnerCard(ownerId: "o9", handle: "old")]
        let c = client(fake, keep: keep)
        #expect(await c.canRename(ownerId: "o9") == false)
        await #expect(throws: ConnectError.renameNeedsOwnerToken) { _ = try await c.rename(ownerId: "o9", handle: "new") }
        await #expect(throws: ConnectError.renameNeedsOwnerToken) {
            _ = try await c.save(existing: fake.owners[0], handle: "new", card: ConnectCard(name: "x"), photo: .keep)
        }
        #expect(fake.requests.isEmpty)
        #expect(fake.owners[0].handle == "old")
        // An unchanged handle saves the card without a rename.
        _ = try await c.save(existing: fake.owners[0], handle: "old", card: ConnectCard(name: "x"), photo: .keep)
        #expect(!fake.paths().contains("POST /owners"))
    }

    @Test func relayRefusalsSurfaceAsTypedErrors() async throws {
        let fake = Fake()
        fake.owners = [ConnectOwnerCard(ownerId: "o1", handle: "taken")]
        let c = client(fake)
        await #expect(throws: ConnectError.handleTaken) { _ = try await c.create(handle: "taken") }
        fake.owners += [ConnectOwnerCard(ownerId: "o2", handle: "b"), ConnectOwnerCard(ownerId: "o3", handle: "c")]
        await #expect(throws: ConnectError.tooManyCards) { _ = try await c.create(handle: "fourth") }
        await #expect(throws: ConnectError.notYourCard) { _ = try await c.saveCard(ownerId: "other", card: ConnectCard(name: "x")) }
        fake.relayOverride = (400, #"{"error":"bad_links"}"#)
        await #expect(throws: ConnectError.badLinks) { _ = try await c.saveCard(ownerId: "o1", card: ConnectCard(name: "x")) }
        fake.relayOverride = (400, #"{"error":"bad_card"}"#)
        await #expect(throws: ConnectError.badCard) { _ = try await c.saveCard(ownerId: "o1", card: ConnectCard(name: "x")) }
    }

    @Test func invalidInputNeverReachesTheRelay() async {
        let fake = Fake()
        let c = client(fake)
        await #expect(throws: ConnectError.badHandle) { _ = try await c.create(handle: "Bad Handle") }
        await #expect(throws: ConnectError.badCard) { _ = try await c.saveCard(ownerId: "o1", card: ConnectCard(name: "")) }
        await #expect(throws: ConnectError.badLinks) { _ = try await c.saveCard(ownerId: "o1", card: ConnectCard(name: "a", links: ["http://a.com"])) }
        await #expect(throws: ConnectError.photoTooLarge) { _ = try await c.putPhoto(ownerId: "o1", jpeg: Data([0xFF, 0xD8, 0xFF]) + Data(count: 150 * 1024)) }
        await #expect(throws: ConnectError.badPhoto) { _ = try await c.putPhoto(ownerId: "o1", jpeg: Data("png".utf8)) }
        #expect(fake.requests.isEmpty)
    }

    @Test func aFailedSyncDoesNotUndoTheSave() async throws {
        let fake = Fake()
        fake.syncStatus = 502
        let saved = try await client(fake).save(existing: nil, handle: "min", card: ConnectCard(name: "Min"), photo: .keep)
        #expect(saved.handle == "min" && fake.owners.count == 1)
        await #expect(throws: ConnectError.unavailable) { try await client(fake).sync() }
    }

    // MARK: Photo

    @Test func photoIsDownscaledAndCompressedUnderTheLimit() throws {
        // A noisy 3000x2000 image: incompressible enough to need several passes.
        let width = 3000, height = 2000
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        var seed: UInt32 = 1
        for i in stride(from: 0, to: pixels.count, by: 4) {
            seed = seed &* 1_664_525 &+ 1_013_904_223
            pixels[i] = UInt8(truncatingIfNeeded: seed >> 8); pixels[i + 1] = UInt8(truncatingIfNeeded: seed >> 16)
            pixels[i + 2] = UInt8(truncatingIfNeeded: seed >> 24); pixels[i + 3] = 255
        }
        let context = CGContext(data: &pixels, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        let png = ConnectPhoto.encode(context.makeImage()!, quality: 1)!
        #expect(png.count > 150 * 1024)
        let jpeg = try #require(ConnectPhoto.jpeg(from: png))
        #expect(ConnectRules.isAcceptablePhoto(jpeg))
        let source = CGImageSourceCreateWithData(jpeg as CFData, nil)!
        let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as! [CFString: Any]
        #expect((props[kCGImagePropertyPixelWidth] as! Int) <= 1024)
        #expect(ConnectPhoto.jpeg(from: Data("not an image".utf8)) == nil)
    }

    @Test func ownerCredentialsJSONMatchesTheSharedItem() throws {
        let json = try JSONSerialization.jsonObject(with: JSONEncoder().encode(
            ConnectOwnerCredentials(ownerId: "o", token: "t", handle: "h"))) as! [String: String]
        #expect(json == ["ownerId": "o", "token": "t", "handle": "h"])
        // A reader must accept an item written without `handle`.
        let old = try JSONDecoder().decode(ConnectOwnerCredentials.self, from: Data(#"{"ownerId":"o","token":"t"}"#.utf8))
        #expect(old.handle == nil)
    }
}
