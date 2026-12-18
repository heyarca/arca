import Foundation
import Testing
@testable import ArcaVoiceCore

struct NowCardStoreTests {
    private let testCard = Data(#"{"title":"Test card","subtitle":"Synthetic details","kind":"plan","updated_at":"2026-11-19T00:00:00Z","next":[]}"#.utf8)

    private func withStore(_ test: (NowCardStore) throws -> Void) throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: directory) }
        try test(NowCardStore(directory: directory))
    }

    @Test func onlyKeepsOfflineCacheForCurrentAuthorization() throws {
        try withStore { store in
            #expect(store.presentation().notLinked)
            #expect(store.publishToken("d1.alice.synthetic"))
            let alice = try #require(store.authorization())
            #expect(store.apply(status: 200, data: testCard, for: alice))
            #expect(!store.apply(status: 503, data: Data(), for: alice))
            #expect(store.presentation().card?.title == "Test card")

            #expect(store.publishToken("d1.bob.synthetic"))
            #expect(store.presentation().card == nil)
            #expect(!store.apply(status: 200, data: testCard, for: alice))
            #expect(!store.withdrawToken(ifMatching: alice.token))
            let bob = try #require(store.authorization())
            #expect(store.apply(status: 200, data: testCard, for: bob))
            #expect(store.withdrawToken(ifMatching: bob.token))
            #expect(store.presentation().notLinked)
            #expect(!store.apply(status: 200, data: testCard, for: bob))
            #expect(store.presentation().card == nil)
        }
    }

    @Test(arguments: [401, 403]) func denialInvalidatesCacheAndOverlappingResponse(status: Int) throws {
        try withStore { store in
            #expect(store.publishToken("d1.alice.synthetic"))
            let request = try #require(store.authorization())
            #expect(store.apply(status: 200, data: testCard, for: request))
            #expect(store.apply(status: status, data: Data(), for: request))
            #expect(store.presentation().notLinked)
            #expect(store.presentation().card == nil)
            #expect(!store.apply(status: 200, data: testCard, for: request))
            let relinked = try #require(store.authorization())
            #expect(store.apply(status: 200, data: testCard, for: relinked))
            #expect(store.publishToken(request.token, reset: true))
            #expect(store.presentation().card == nil)
        }
    }
}
