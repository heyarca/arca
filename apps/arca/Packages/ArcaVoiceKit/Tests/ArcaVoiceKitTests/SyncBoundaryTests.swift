import Foundation
import Testing
@testable import ArcaVoiceCore
@testable import Store

struct SyncBoundaryTests {
    @Test func recordingMetadataRequiresASafeSingleComponent() {
        #expect(SyncRecordingID.isValid(UUID().uuidString))
        #expect(SyncRecordingID.isValid("fixture_recording-01"))
        #expect(SyncRecordingID.isValid(String(repeating: "a", count: 128)))
        #expect(SyncRecordingID.fromMetadataFilename("fixture_recording-01.json") == "fixture_recording-01")
        for invalid in ["", ".", "..", "x.y", "contains/slash", "contains\\backslash", "space here", "percent%", "query?", "non-ASCII-한", String(repeating: "a", count: 129)] {
            #expect(!SyncRecordingID.isValid(invalid))
            #expect(SyncRecordingID.fromMetadataFilename("\(invalid).json") == nil)
        }
        #expect(SyncRecordingID.fromMetadataFilename("fixture_recording-01.wav") == nil)
    }

    @Test func aStaleUnauthorizedResponseDoesNotRevokeTheNewTokenOrOtherAccount() throws {
        let (store, suite) = isolatedStore()
        defer { store.defaults.removePersistentDomain(forName: suite) }
        let repo = "owner/recordings"
        store.save(verified(repo), accountId: "a")
        store.save(verified(repo), accountId: "b")
        try store.saveToken("replacement-a", accountId: "a")
        try store.saveToken("token-b", accountId: "b")

        #expect(!store.invalidateToken("stale-a", accountId: "a"))
        #expect(store.status(accountId: "a").canTransfer)
        #expect(store.invalidateToken("replacement-a", accountId: "a"))
        #expect(store.status(accountId: "a") == .needsAuthorization(repo: repo))
        #expect(store.status(accountId: "b").canTransfer)
        #expect(store.connection(accountId: "a")?.repo == repo)
    }

    @Test func appAuthorizationDoesNotInheritPreviousRepositoryConsent() throws {
        let (store, suite) = isolatedStore()
        defer { store.defaults.removePersistentDomain(forName: suite) }
        let repo = "owner/recordings"
        store.save(verified(repo), accountId: "a")
        try store.saveSetupToken("new-app-token", accountId: "a")
        #expect(store.status(accountId: "a") == .notConfigured)
        #expect(store.hasToken(accountId: "a"))
        store.save(verified(repo), accountId: "a")
        #expect(store.status(accountId: "a").canTransfer)
        #expect(store.connection(accountId: "a")?.permitsLegacyRelay == false)
    }

    @Test func metadataCannotAuthorizeAnotherRepositoryButProvisionedLegacyStillWorks() throws {
        let (store, suite) = isolatedStore()
        defer { store.defaults.removePersistentDomain(forName: suite) }
        store.defaults.set("owner/legacy", forKey: AccountDefaults.key(SyncConnectionStore.repoKey, accountId: "legacy"))
        try store.saveToken("provisioned", accountId: "legacy")
        #expect(store.status(accountId: "legacy") == .connected(repo: "owner/legacy", lastMeetingSync: nil))
        #expect(store.connection(accountId: "legacy")?.permitsLegacyRelay == true)

        store.save(verified("owner/original"), accountId: "a")
        try store.saveToken("token-a", accountId: "a")
        store.defaults.set("owner/other", forKey: AccountDefaults.key(SyncConnectionStore.repoKey, accountId: "a"))
        #expect(store.status(accountId: "a") == .notConfigured)
    }

    private func isolatedStore() -> (SyncConnectionStore, String) {
        let suite = "arca-sync-boundary-\(UUID().uuidString)"
        return (SyncConnectionStore(defaults: UserDefaults(suiteName: suite)!, vault: TestSyncBoundaryVault()), suite)
    }

    private func verified(_ repo: String) -> SyncConnection {
        SyncConnection(repo: repo, access: .readWrite, isPrivate: true, verifiedAt: .now)
    }
}

private final class TestSyncBoundaryVault: SyncTokenVault, @unchecked Sendable {
    private let lock = NSLock()
    private var tokens: [String: String] = [:]

    func token(accountId: String) -> String? { lock.withLock { tokens[accountId] } }
    func setToken(_ token: String, accountId: String) throws { lock.withLock { tokens[accountId] = token } }
    func deleteToken(accountId: String) { lock.withLock { _ = tokens.removeValue(forKey: accountId) } }
}
