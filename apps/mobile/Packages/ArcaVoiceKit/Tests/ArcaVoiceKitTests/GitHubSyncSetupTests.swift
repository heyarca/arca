import Foundation
import SwiftData
import Testing
@testable import ArcaVoiceCore
@testable import Store

/// #58: GitHub sync setup. Everything runs against `GitHubMockServer`; no real
/// GitHub account, token or network is used.
@Suite(.serialized) struct GitHubSyncSetupTests {
    // MARK: Status model

    @Test func statusCoversEveryConnectionState() {
        let base = SyncConnection(repo: "min/arca-sync", access: .readWrite, isPrivate: true)
        #expect(base.status(hasToken: true) == .connected(repo: "min/arca-sync", lastMeetingSync: nil))
        #expect(base.status(hasToken: false) == .needsAuthorization(repo: "min/arca-sync"))
        #expect(base.status(hasToken: true, offline: true) == .offline(repo: "min/arca-sync"))

        var publicRepo = base; publicRepo.isPrivate = false
        #expect(publicRepo.status(hasToken: true) == .publicRepoRefused(repo: "min/arca-sync"))

        var readOnly = base; readOnly.access = .readOnly
        #expect(readOnly.status(hasToken: true) == .readOnly(repo: "min/arca-sync"))

        var wrong = base; wrong.expectedRepo = "min/other"
        #expect(wrong.status(hasToken: true) == .wrongRepo(expected: "min/other", actual: "min/arca-sync"))
        var sameDifferentCase = base; sameDifferentCase.expectedRepo = "MIN/Arca-Sync"
        #expect(sameDifferentCase.status(hasToken: true).canTransfer)

        #expect(SyncConnection(repo: "").status(hasToken: true) == .notConfigured)
    }

    @Test func onlyConnectedAllowsTransferAndEveryOtherStateHasANextAction() {
        let states: [SyncStatus] = [
            .notConfigured, .needsAuthorization(repo: "a/b"), .wrongRepo(expected: "a/b", actual: "a/c"),
            .readOnly(repo: "a/b"), .publicRepoRefused(repo: "a/b"), .offline(repo: "a/b"),
            .connected(repo: "a/b", lastMeetingSync: nil),
        ]
        for state in states {
            if case .connected = state {
                #expect(state.canTransfer)
                #expect(state.nextAction == .none)
            } else {
                #expect(!state.canTransfer, "\(state)")
                #expect(state.nextAction != .none, "\(state)")
            }
        }
    }

    @Test func audioAvailabilityDistinguishesTheFourAcceptanceStates() {
        func resolve(local: Bool = false, expects: Bool = true, ready: Bool = true,
                     remote: Bool? = nil, transfer: AudioAvailability.TransferOutcome? = nil) -> AudioAvailability {
            AudioAvailability.resolve(hasLocalAudio: local, expectsAudio: expects, syncReady: ready,
                                      remoteHasAudio: remote, transfer: transfer)
        }
        #expect(resolve(ready: false) == .notConfigured)
        #expect(resolve(remote: false) == .remoteAudioNotReady)
        #expect(resolve(transfer: .downloadFailed("x")) == .downloadFailed("x"))
        #expect(resolve(local: true) == .availableLocally)
        // A transcript-only row is not "audio deleted" and offers no transfer.
        #expect(resolve(expects: false) == .transcriptOnly)
        #expect(resolve(expects: false).nextAction == .none)
        #expect(resolve(remote: true) == .readyToDownload)
        #expect(resolve() == .notOnThisDevice)
        #expect(resolve(transfer: .tooLarge) == .tooLarge)
        // A failed retry never hides a file that is already here.
        #expect(resolve(local: true, transfer: .downloadFailed("x")) == .availableLocally)
        #expect(resolve(ready: false).nextAction == .connect)
        #expect(resolve(remote: false).nextAction == .askSender)
    }

    // MARK: Account isolation

    @Test func switchingAccountsDoesNotInheritRepoOrToken() throws {
        let (store, defaults) = try makeStore()
        store.save(SyncConnection(repo: "min/arca-sync", access: .readWrite, isPrivate: true), accountId: "default")
        try store.saveToken("fixture-token-a", accountId: "default")

        #expect(store.status(accountId: "default").canTransfer)
        #expect(store.status(accountId: "team42") == .notConfigured)
        #expect(store.token(accountId: "team42") == nil)
        #expect(defaults.string(forKey: "acct.team42.relayRepo") == nil)

        store.save(SyncConnection(repo: "team/notes", access: .readWrite, isPrivate: true), accountId: "team42")
        try store.saveToken("fixture-token-b", accountId: "team42")
        #expect(store.connection(accountId: "default")?.repo == "min/arca-sync")
        #expect(store.token(accountId: "default") == "fixture-token-a")

        // Withdrawing consent on one account leaves the other untouched.
        store.disconnect(accountId: "team42")
        #expect(store.status(accountId: "team42") == .notConfigured)
        #expect(store.token(accountId: "team42") == nil)
        #expect(store.status(accountId: "default").canTransfer)
    }

    @Test func legacyProvisionedRepoStaysConnected() throws {
        let (store, defaults) = try makeStore()
        defaults.set("min/arca-brain", forKey: "relayRepo")
        try store.saveToken("fixture-legacy", accountId: "default")
        #expect(store.status(accountId: "default") == .connected(repo: "min/arca-brain", lastMeetingSync: nil))
    }

    // MARK: Pairing link

    @Test func pairingLinkCarriesOnlyTheRepositoryName() throws {
        let url = try #require(SyncPairing.url(repo: "min/arca-sync"))
        #expect(SyncPairing.repository(from: url) == "min/arca-sync")
        #expect(url.query?.contains("token") == false)

        #expect(SyncPairing.repository(from: URL(string: "arca://sync-pair?repo=min/arca-sync&token=x")!) == nil)
        #expect(SyncPairing.repository(from: URL(string: "arca://sync-pair?repo=ghp_abc/def")!) == nil)
        #expect(SyncPairing.repository(from: URL(string: "arca://sync-pair?repo=../etc")!) == nil)
        #expect(SyncPairing.repository(from: URL(string: "arca://record")!) == nil)
        #expect(SyncPairing.url(repo: "not a repo") == nil)
    }

    @Test func pairingLinkOnSecondDeviceFlagsADifferentRepo() throws {
        let (store, _) = try makeStore()
        store.save(SyncConnection(repo: "min/old", access: .readWrite, isPrivate: true), accountId: "default")
        try store.saveToken("fixture-b", accountId: "default")
        store.expect(repo: "min/arca-sync", accountId: "default")
        #expect(store.status(accountId: "default") == .wrongRepo(expected: "min/arca-sync", actual: "min/old"))
        #expect(store.token(accountId: "default") == "fixture-b", "a pairing link never touches credentials")
    }

    // MARK: Authorization and repository checks (mocked GitHub)

    @Test func deviceFlowPendingApprovedDeniedAndMissingClientID() async throws {
        let server = GitHubMockServer()
        let client = mockClient(server)
        let code = try await client.startDeviceFlow()
        #expect(code.userCode.hasPrefix("ARCA-"))
        #expect(try await client.pollToken(code) == .pending)
        server.approveDevice(code: code.deviceCode, token: "fixture-device-token")
        #expect(try await client.pollToken(code) == .token("fixture-device-token"))

        let denied = try await client.startDeviceFlow()
        server.denyDevice(code: denied.deviceCode)
        await #expect(throws: GitHubSyncError.deviceFlowDenied) { try await client.pollToken(denied) }

        let unconfigured = GitHubSyncClient(clientID: nil, endpoints: client.endpoints, session: server.session())
        await #expect(throws: GitHubSyncError.notAvailableInThisBuild) { try await unconfigured.startDeviceFlow() }
    }

    @Test func verifyWritesOnlyASyntheticMarker() async throws {
        let server = fixtureServer()
        let connection = try await mockClient(server).verify("min/arca-sync", token: "tok-a", deviceName: "Min's Mac")
        #expect(connection.access == .readWrite)
        #expect(connection.isPrivate == true)
        #expect(server.paths("min/arca-sync") == [".arca/connection-test/Min-s-Mac.json"])
        let marker = try #require(server.file("min/arca-sync", ".arca/connection-test/Min-s-Mac.json"))
        let text = String(decoding: marker, as: UTF8.self)
        #expect(text.contains("nonce"))
        #expect(!text.contains("tok-a"), "the marker never contains a credential")
        // Running the test again updates the same small file.
        _ = try await mockClient(server).verify("min/arca-sync", token: "tok-a", deviceName: "Min's Mac")
        #expect(server.paths("min/arca-sync").count == 1)
    }

    @Test func cancelledSetupDoesNotWriteTheConnectionMarker() async throws {
        let server = fixtureServer()
        let client = mockClient(server)
        await #expect(throws: CancellationError.self) {
            try await client.verify("min/arca-sync", token: "tok-a", deviceName: "Fixture Mac") {
                server.tokensSeen.count < 2
            }
        }
        #expect(server.tokensSeen.count == 2)
        #expect(server.paths("min/arca-sync").isEmpty)
    }

    @Test func verifyRefusesPublicReadOnlyUnknownRevokedAndOffline() async throws {
        let server = fixtureServer()
        server.addRepo(.init(fullName: "min/open-notes", isPrivate: false, writers: ["tok-a"]), grantedTo: ["tok-a"])
        server.addRepo(.init(fullName: "team/shared", isPrivate: true, writers: []), grantedTo: ["tok-a"])
        let client = mockClient(server)

        await #expect(throws: GitHubSyncError.publicRepository) {
            try await client.verify("min/open-notes", token: "tok-a", deviceName: "A")
        }
        #expect(server.paths("min/open-notes").isEmpty, "nothing is written to a public repo")
        await #expect(throws: GitHubSyncError.readOnly) {
            try await client.verify("team/shared", token: "tok-a", deviceName: "A")
        }
        await #expect(throws: GitHubSyncError.notFound) {
            try await client.verify("min/not-installed", token: "tok-a", deviceName: "A")
        }
        server.setOffline(true)
        await #expect(throws: GitHubSyncError.offline) {
            try await client.verify("min/arca-sync", token: "tok-a", deviceName: "A")
        }
        server.setOffline(false)
        server.revoke(token: "tok-a")
        await #expect(throws: GitHubSyncError.unauthorized) {
            try await client.verify("min/arca-sync", token: "tok-a", deviceName: "A")
        }
    }

    @Test func listsEveryPageOfInstallationsAndRepositories() async throws {
        let server = fixtureServer()
        server.setPageSizeLimit(1)
        for name in ["min/second-page", "team/shared"] {
            server.addRepo(.init(fullName: name, isPrivate: true, writers: ["tok-a"]), grantedTo: ["tok-a"])
        }
        server.addRepo(.init(fullName: "someone/else", isPrivate: true, writers: []), grantedTo: [])
        let repos = try await mockClient(server).repositories(token: "tok-a")
        #expect(repos.map(\.fullName) == ["min/arca-sync", "min/second-page", "team/shared"])
    }

    @Test func paginationStaysOnTheSameAPIEndpoint() throws {
        let first = GitHubMockServer.api.appendingPathComponent("user/installations")
        let next = try GitHubSyncClient.nextPage("<?page=2>; rel=\"next\"", from: first, first: first)
        #expect(next == URL(string: "\(first.absoluteString)?page=2"))
        #expect(try GitHubSyncClient.nextPage("<?page=1>; rel=\"prev\"", from: first, first: first) == nil)

        for target in ["https://other.invalid/api/user/installations?page=2",
                       "http://\(GitHubMockServer.host)/api/user/installations?page=2",
                       "https://\(GitHubMockServer.host):8443/api/user/installations?page=2",
                       "/api/user/repos?page=2"] {
            #expect(throws: GitHubSyncError.server(0)) {
                try GitHubSyncClient.nextPage("<\(target)>; rel=\"next\"", from: first, first: first)
            }
        }
    }

    @Test func createKeepsExistingInstallationScopeAndDistinguishesValidationFailures() async throws {
        let server = fixtureServer()
        let client = mockClient(server)
        let created = try await client.createPrivateRepository(named: "arca-notes", token: "tok-a")
        #expect(created == .init(fullName: "min/arca-notes", isPrivate: true, canPush: true))
        #expect(try await client.repositories(token: "tok-a").map(\.fullName) == ["min/arca-sync"])
        await #expect(throws: GitHubSyncError.notFound) {
            try await client.verify(created.fullName, token: "tok-a", deviceName: "Fixture Mac")
        }
        #expect(server.paths(created.fullName).isEmpty)

        await #expect(throws: GitHubSyncError.nameTaken) {
            try await client.createPrivateRepository(named: "arca-notes", token: "tok-a")
        }
        await #expect(throws: GitHubSyncError.server(422)) {
            try await client.createPrivateRepository(named: "invalid repo", token: "tok-a")
        }
        server.setCreateAllowed(false)
        await #expect(throws: GitHubSyncError.creationNotAllowed) {
            try await client.createPrivateRepository(named: "arca-other", token: "tok-a")
        }
    }

    @Test func verifyRequiresExplicitPrivateVisibilityBeforeWritingAMarker() async throws {
        let server = fixtureServer()
        let client = mockClient(server)
        for visibility in ["internal", nil] as [String?] {
            var repo = GitHubMockServer.Repo(fullName: "min/unverified", isPrivate: true, writers: ["tok-a"])
            repo.visibility = visibility
            server.addRepo(repo, grantedTo: ["tok-a"])
            await #expect(throws: GitHubSyncError.publicRepository) {
                try await client.verify(repo.fullName, token: "tok-a", deviceName: "Fixture Mac")
            }
            #expect(server.paths(repo.fullName).isEmpty)
        }
    }

    // MARK: Two devices, one synthetic meeting, explicit audio

    @Test @MainActor func twoDeviceMeetingSyncsTranscriptButAudioOnlyWhenSent() async throws {
        let server = fixtureServer()
        server.addUser(login: "min", token: "tok-b")
        server.addRepo(.init(fullName: "min/arca-sync", isPrivate: true, writers: ["tok-a", "tok-b"]),
                       grantedTo: ["tok-a", "tok-b"])
        let relayA = GitHubRelay(token: "tok-a", repo: "min/arca-sync", apiBase: GitHubMockServer.api,
                                 session: server.session())
        let relayB = GitHubRelay(token: "tok-b", repo: "min/arca-sync", apiBase: GitHubMockServer.api,
                                 session: server.session())

        // Device A: a finished synthetic meeting with a local audio file.
        let a = try container()
        let meeting = RecordingSession(title: "Fictional sync check", source: .voiceMemo, directoryName: "fixture-meeting-1")
        meeting.state = .ready
        meeting.duration = 12
        a.mainContext.insert(meeting)
        meeting.segments = [StoredSegment(text: "Synthetic line one.", start: 0, end: 2, channel: .microphone)]
        let dirA = try scratch("device-a")
        let audioA = dirA.appendingPathComponent("microphone.m4a")
        let audioBytes = Data((0..<4096).map { UInt8($0 % 251) })
        try audioBytes.write(to: audioA)

        // Automatic part: only the transcript/notes payload crosses.
        let wire = try #require(SessionWire.forFinishedSession(meeting))
        try await relayA.push(wire, path: "sessions/fixture-meeting-1.json", sha: nil, message: "session sync")
        #expect(server.paths("min/arca-sync").filter { $0.hasPrefix("audio/") }.isEmpty,
                "audio is never uploaded automatically")

        // Device B: the meeting shows up; audio is "not uploaded", not "deleted".
        let b = try container()
        let pulled = try #require(try await relayB.pull(SessionWire.self, path: "sessions/fixture-meeting-1.json").value)
        let received = RecordingSession(title: pulled.title, source: .voiceMemo, directoryName: pulled.uid)
        b.mainContext.insert(received)
        pulled.apply(to: received, context: b.mainContext)
        #expect(received.segments.map(\.text) == ["Synthetic line one."])
        #expect(received.audioAssets.isEmpty)
        let transferB = AudioTransfer(relay: relayB)
        let remoteBefore = try await transferB.remoteHasAudio(uid: pulled.uid)
        #expect(AudioAvailability.resolve(hasLocalAudio: false, expectsAudio: true, syncReady: true,
                                          remoteHasAudio: remoteBefore, transfer: nil) == .remoteAudioNotReady)
        let dirB = try scratch("device-b")
        await #expect(throws: GitHubSyncError.notFound) {
            try await transferB.download(uid: pulled.uid, into: dirB)
        }
        #expect(try FileManager.default.contentsOfDirectory(atPath: dirB.path).isEmpty, "no file, no success")

        // A explicitly sends the recording.
        try await AudioTransfer(relay: relayA).upload(uid: "fixture-meeting-1", files: [audioA], title: meeting.title)
        #expect(server.file("min/arca-sync", "audio/fixture-meeting-1/microphone.m4a") == audioBytes)

        // B downloads; the bytes on disk match.
        #expect(try await transferB.remoteHasAudio(uid: pulled.uid))
        let names = try await transferB.download(uid: pulled.uid, into: dirB)
        #expect(names == ["microphone.m4a"])
        let local = dirB.appendingPathComponent("microphone.m4a")
        #expect(try Data(contentsOf: local) == audioBytes)

        // Offline afterwards: the downloaded copy stays and a failed retry
        // doesn't mask it.
        server.setOffline(true)
        await #expect(throws: GitHubSyncError.offline) { try await transferB.remoteHasAudio(uid: pulled.uid) }
        #expect(try Data(contentsOf: local) == audioBytes)
        #expect(AudioAvailability.resolve(hasLocalAudio: true, expectsAudio: true, syncReady: true,
                                          remoteHasAudio: nil, transfer: .downloadFailed("offline")) == .availableLocally)
        // Only each device's own token was ever presented.
        #expect(Set(server.tokensSeen.compactMap { $0 }) == ["tok-a", "tok-b"])
    }

    @Test func uploadRejectsMissingAndOversizedBeforeSendingAnything() async throws {
        let server = fixtureServer()
        let relay = GitHubRelay(token: "tok-a", repo: "min/arca-sync", apiBase: GitHubMockServer.api,
                                session: server.session())
        let dir = try scratch("upload")
        let missing = dir.appendingPathComponent("missing.m4a")
        let empty = dir.appendingPathComponent("empty.m4a")
        try Data().write(to: empty)
        let big = dir.appendingPathComponent("big.m4a")
        try Data(count: 2048).write(to: big)
        let ok = dir.appendingPathComponent("ok.m4a")
        try Data([1, 2, 3]).write(to: ok)

        let transfer = AudioTransfer(relay: relay, maxBytes: 1024)
        await #expect(throws: GitHubSyncError.missingFile) { try await transfer.upload(uid: "u", files: [ok, missing], title: "t") }
        await #expect(throws: GitHubSyncError.missingFile) { try await transfer.upload(uid: "u", files: [empty], title: "t") }
        await #expect(throws: GitHubSyncError.tooLarge) { try await transfer.upload(uid: "u", files: [ok, big], title: "t") }
        await #expect(throws: GitHubSyncError.missingFile) { try await transfer.upload(uid: "u", files: [], title: "t") }
        #expect(server.paths("min/arca-sync").isEmpty)
    }

    @Test func emptyRemoteFileIsNotReadyAndDownloadInstallsNothing() async throws {
        let server = fixtureServer()
        server.setFile("min/arca-sync", "audio/u/microphone.m4a", Data([9, 9]))
        server.setFile("min/arca-sync", "audio/u/system.m4a", Data())
        let relay = GitHubRelay(token: "tok-a", repo: "min/arca-sync", apiBase: GitHubMockServer.api,
                                session: server.session())
        let dir = try scratch("partial")
        let transfer = AudioTransfer(relay: relay)
        let beforeCheck = server.tokensSeen.count
        let ready = try await transfer.remoteHasAudio(uid: "u")
        #expect(server.tokensSeen.count == beforeCheck + 1, "readiness checks the listing, not the audio blobs")
        let availability = AudioAvailability.resolve(hasLocalAudio: false, expectsAudio: true, syncReady: true,
                                                     remoteHasAudio: ready, transfer: nil)
        #expect(availability == .remoteAudioNotReady)
        #expect(availability.nextAction == .askSender)
        await #expect(throws: GitHubSyncError.missingFile) {
            try await transfer.download(uid: "u", into: dir)
        }
        #expect(try FileManager.default.contentsOfDirectory(atPath: dir.path).isEmpty)
    }

    @Test func downloadKeepsAnExistingNonemptyFile() async throws {
        let server = fixtureServer()
        server.setFile("min/arca-sync", "audio/u/microphone.m4a", Data([1]))
        let relay = GitHubRelay(token: "tok-a", repo: "min/arca-sync", apiBase: GitHubMockServer.api,
                                session: server.session())
        let dir = try scratch("keep")
        try Data([7, 7, 7]).write(to: dir.appendingPathComponent("microphone.m4a"))
        _ = try await AudioTransfer(relay: relay).download(uid: "u", into: dir)
        #expect(try Data(contentsOf: dir.appendingPathComponent("microphone.m4a")) == Data([7, 7, 7]))
    }

    @Test func errorTextNeverIncludesResponseBodiesOrTokens() {
        let all: [GitHubSyncError] = [.offline, .unauthorized, .forbidden, .notFound, .publicRepository, .readOnly,
                                      .creationNotAllowed, .nameTaken, .tooLarge, .missingFile, .markerMismatch,
                                      .deviceFlowDenied, .deviceFlowExpired, .notAvailableInThisBuild, .server(500)]
        for error in all {
            let text = error.localizedDescription
            #expect(!text.isEmpty)
            #expect(!text.contains("ghp_") && !text.contains("Bearer") && !text.contains("{"))
        }
    }

    // MARK: Helpers

    private func fixtureServer() -> GitHubMockServer {
        let server = GitHubMockServer()
        server.addUser(login: "min", token: "tok-a")
        server.addRepo(.init(fullName: "min/arca-sync", isPrivate: true, writers: ["tok-a"]), grantedTo: ["tok-a"])
        return server
    }

    private func mockClient(_ server: GitHubMockServer) -> GitHubSyncClient {
        GitHubSyncClient(clientID: "Iv1.fixture",
                         endpoints: .init(api: GitHubMockServer.api, web: GitHubMockServer.web),
                         session: server.session())
    }

    private func makeStore() throws -> (SyncConnectionStore, UserDefaults) {
        let defaults = try #require(UserDefaults(suiteName: "arca-sync-tests-\(UUID().uuidString)"))
        return (SyncConnectionStore(defaults: defaults, vault: MemoryVault()), defaults)
    }

    @MainActor private func container() throws -> ModelContainer {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self, SessionNote.self])
        return try ModelContainer(for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }

    private func scratch(_ name: String) throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-sync-\(name)-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }
}

private final class MemoryVault: SyncTokenVault, @unchecked Sendable {
    private var tokens: [String: String] = [:]
    private let lock = NSLock()
    func token(accountId: String) -> String? { lock.withLock { tokens[accountId] } }
    func setToken(_ token: String, accountId: String) throws { lock.withLock { tokens[accountId] = token } }
    func deleteToken(accountId: String) { lock.withLock { _ = tokens.removeValue(forKey: accountId) } }
}
