import Foundation
import SwiftData
import SwiftUI
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// Sets up GitHub sync for one Arca account. Meeting notes and transcripts
/// sync after repository confirmation; audio transfers are per recording.
@MainActor
@Observable
final class SyncCenter {
    static let shared = SyncCenter()

    enum Step: Int, CaseIterable, Comparable {
        case authorize, repository, done
        static func < (a: Step, b: Step) -> Bool { a.rawValue < b.rawValue }
    }

    enum Busy: Equatable { case none, starting, waiting, loading, creating, verifying }

    private(set) var status: SyncStatus = .notConfigured
    private(set) var connection: SyncConnection?
    var step: Step = .authorize
    private(set) var busy: Busy = .none
    private(set) var deviceCode: GitHubSyncClient.DeviceCode?
    private(set) var repositories: [GitHubSyncClient.Repository] = []
    private(set) var login: String?
    private(set) var problem: GitHubSyncError?
    /// Last observed reachability; cleared by the next successful request.
    private(set) var isOffline = false
    /// Repo the user picked or typed; confirmed before anything is written.
    var candidate: String = ""
    var newRepoName = "arca-sync"
    var showingSetup = false
    /// Screenshots keep "All set" up instead of closing it.
    var holdsDone = false

    /// Remote presence per recording, filled only by an explicit check.
    private(set) var remoteAudio: [String: Bool] = [:]
    private(set) var transfers: [String: AudioAvailability.TransferOutcome] = [:]

    private(set) var connectionRevision = 0
    private var storageIdentity: StorageIdentity?
    @ObservationIgnored private var flowRevision = 0
    @ObservationIgnored private var pollTask: Task<Void, Never>?

    private struct StorageIdentity: Equatable {
        let account: String
        let repo: String?
        let expected: String?
        let token: String?
    }

    struct RelayAccess: Sendable, Equatable {
        let account: String
        let repo: String
        let permitsLegacyRelay: Bool
        fileprivate let token: String
        fileprivate let revision: Int

        var relay: GitHubRelay {
            let transport = GitHubRelay.transport
            return GitHubRelay(token: token, repo: repo,
                apiBase: transport?.api ?? URL(string: "https://api.github.com")!,
                session: transport?.session ?? .shared, accountId: account)
        }
    }
    @ObservationIgnored private(set) var store = SyncConnectionStore()
    private var client: GitHubSyncClient

    var canAuthorize: Bool { client.clientID != nil }

    @ObservationIgnored private var fixtureAccountID: String?

    private var accountId: String { fixtureAccountID ?? AccountStore.currentAccountId() }
    private var isLaunchAccount: Bool { fixtureAccountID != nil || accountId == ArcaVoiceApp.activeAccountId }

    private init() {
        client = GitHubSyncClient(clientID: Self.bundledClientID)
        #if DEBUG
        let fallback = SidebarFixtureMode.isActive && SyncFixture.scenario == nil ? "isolated" : nil
        if let fixture = SyncFixture.activate(scenario: fallback) {
            fixtureAccountID = SyncFixture.accountID
            store = fixture.store
            client = fixture.client
            fixture.prepare(self)
        }
        #endif
        refresh()
    }

    /// The GitHub App's public client ID for this build (Info.plist
    /// `ArcaGitHubAppClientID`). Missing means this build can't authorize yet,
    /// and the Authorize step says so instead of pretending.
    static var bundledClientID: String? {
        (Bundle.main.object(forInfoDictionaryKey: "ArcaGitHubAppClientID") as? String)
            .flatMap { id in
                guard !id.isEmpty, id == id.trimmingCharacters(in: .whitespacesAndNewlines), !id.hasPrefix("$(") else { return nil }
                return id
            }
    }

    static var deviceName: String {
        #if os(macOS)
        Host.current().localizedName ?? "Mac"
        #else
        UIDevice.current.name
        #endif
    }

    // MARK: Status

    func refresh(offline: Bool? = nil) {
        let account = accountId
        let saved = store.connection(accountId: account)
        let token = store.token(accountId: account)
        let identity = StorageIdentity(account: account, repo: saved?.repo.lowercased(),
                                       expected: saved?.expectedRepo?.lowercased(), token: token)
        if storageIdentity != identity {
            if let previous = storageIdentity, previous.account != account {
                cancelAuthorization()
                repositories = []
                candidate = ""
                login = nil
                problem = nil
            }
            storageIdentity = identity
            connectionRevision += 1
            remoteAudio = [:]
            transfers = [:]
            localAudioRevisions = [:]
            inFlight = [:]
            isOffline = false
        }
        if let offline { isOffline = offline }
        connection = saved
        status = saved?.status(hasToken: token != nil, offline: isOffline) ?? .notConfigured
        login = saved?.login ?? login
        if let expected = saved?.expectedRepo, candidate.isEmpty { candidate = expected }
    }

    /// The same stored account, repository and credential must authorize both
    /// the start and later commits of an async operation.
    #if os(macOS)
    func invalidateHandoffAccess() { connectionRevision += 1 }
    #endif

    func relayAccess(allowOffline: Bool = false) -> RelayAccess? {
        let account = accountId
        #if os(macOS)
        guard !MacHandoffRelayPause.shared.isPaused(account: account) else { return nil }
        #endif
        guard isLaunchAccount,
              let connection = store.connection(accountId: account),
              SyncPairing.isRepositoryName(connection.repo),
              let token = store.token(accountId: account) else { return nil }
        let state = connection.status(hasToken: true, offline: isOffline)
        if !state.canTransfer {
            guard allowOffline, case .offline = state else { return nil }
        }
        return RelayAccess(account: account, repo: connection.repo, permitsLegacyRelay: connection.permitsLegacyRelay,
                           token: token, revision: connectionRevision)
    }

    func isCurrent(_ access: RelayAccess) -> Bool {
        !Task.isCancelled && relayAccess(allowOffline: true) == access
    }

    /// Repository privacy can change after setup. This is a read, not a
    /// setup verification or a marker write.
    func checkRepository(_ access: RelayAccess) async throws {
        let repository = try await client.repository(access.repo, token: access.token)
        guard isCurrent(access) else { throw CancellationError() }
        guard repository.fullName.caseInsensitiveCompare(access.repo) == .orderedSame else { throw GitHubSyncError.notFound }
        guard repository.isPrivate else { throw GitHubSyncError.publicRepository }
        guard repository.canPush else { throw GitHubSyncError.readOnly }
        if isOffline { refresh(offline: false) }
    }

    func recordMeetingSync(_ access: RelayAccess) {
        guard isCurrent(access) else { return }
        store.recordMeetingSync(accountId: access.account)
        refresh(offline: false)
    }

    func recordRelayFailure(_ error: Error, access: RelayAccess) {
        guard isCurrent(access) else { return }
        let mapped: GitHubSyncError
        if case GitHubRelay.RelayError.api(let code, _) = error { mapped = code == 401 ? .unauthorized : .server(code) }
        else { mapped = GitHubSyncError.classify(error) }
        if mapped == .publicRepository || mapped == .readOnly {
            if var saved = store.connection(accountId: access.account) {
                if mapped == .publicRepository { saved.isPrivate = false }
                else { saved.access = .readOnly }
                store.save(saved, accountId: access.account)
            }
        }
        recordFailure(mapped, account: access.account, token: access.token)
    }

    private func recordFailure(_ error: GitHubSyncError, account: String, token: String) {
        if error == .unauthorized {
            store.invalidateToken(token, accountId: account)
            login = nil
            refresh(offline: false)
            if showingSetup, step == .repository { step = .authorize }
        } else if error == .offline {
            refresh(offline: true)
        } else if error == .publicRepository || error == .readOnly {
            refresh(offline: false)
        }
    }

    // MARK: Flow

    var setupEntry: Step {
        switch status {
        case .notConfigured: return storageIdentity?.token != nil ? .repository : .authorize
        case .needsAuthorization: return .authorize
        case .wrongRepo, .readOnly, .publicRepoRefused: return .repository
        case .offline, .connected: return .done
        }
    }

    func beginSetup(from entry: Step? = nil) {
        refresh()
        problem = nil
        step = entry ?? setupEntry
        if step == .repository { Task { await chooseRepository() } }
        showingSetup = true
    }

    func advance(to next: Step) {
        problem = nil
        step = next
        if next == .repository { Task { await chooseRepository() } }
    }

    /// Suggest one repository but leave verification and its marker write to
    /// the explicit confirmation action, even if the choice looks obvious.
    func chooseRepository() async {
        await loadRepositories()
    }

    func confirmRepository() async {
        guard step == .repository, await verify(repo: candidate, configuring: true) else { return }
        step = .done
    }

    func startAuthorization() async {
        guard busy == .none else { return }
        cancelAuthorization()
        let account = accountId
        let flow = flowRevision
        let client = client
        problem = nil
        busy = .starting
        do {
            let code = try await client.startDeviceFlow()
            guard isCurrentFlow(flow, account: account) else { return }
            deviceCode = code
            busy = .waiting
            pollTask = Task { [weak self] in await self?.poll(code, account: account, flow: flow) }
        } catch {
            guard isCurrentFlow(flow, account: account) else { return }
            busy = .none
            problem = GitHubSyncError.classify(error)
        }
    }

    func cancelAuthorization() {
        flowRevision += 1
        pollTask?.cancel()
        pollTask = nil
        deviceCode = nil
        busy = .none
    }

    private func isCurrentFlow(_ flow: Int, account: String, token: String? = nil) -> Bool {
        guard !Task.isCancelled, flowRevision == flow, accountId == account,
              isLaunchAccount else { return false }
        return token == nil || store.token(accountId: account) == token
    }

    private func poll(_ code: GitHubSyncClient.DeviceCode, account: String, flow: Int) async {
        var interval = max(code.interval, 1)
        while isCurrentFlow(flow, account: account), Date() < code.expiresAt {
            try? await Task.sleep(for: .seconds(interval))
            guard isCurrentFlow(flow, account: account) else { return }
            do {
                let result = try await client.pollToken(code)
                guard isCurrentFlow(flow, account: account) else { return }
                switch result {
                case .pending: continue
                case .slowDown(let next): interval = next
                case .token(let token):
                    try store.saveSetupToken(token, accountId: account)
                    login = nil
                    deviceCode = nil
                    busy = .none
                    refresh(offline: false)
                    advance(to: .repository)
                    return
                }
            } catch {
                guard isCurrentFlow(flow, account: account) else { return }
                busy = .none
                deviceCode = nil
                problem = GitHubSyncError.classify(error)
                return
            }
        }
        if isCurrentFlow(flow, account: account) {
            busy = .none
            deviceCode = nil
            problem = .deviceFlowExpired
        }
    }

    func loadRepositories() async {
        let account = accountId
        let flow = flowRevision
        guard busy == .none, isCurrentFlow(flow, account: account),
              let token = store.token(accountId: account) else { return }
        busy = .loading
        problem = nil
        defer { if flowRevision == flow { busy = .none } }
        do {
            let user = try await client.login(token: token)
            guard isCurrentFlow(flow, account: account, token: token) else { return }
            login = user
            let available = try await client.repositories(token: token)
            guard isCurrentFlow(flow, account: account, token: token) else { return }
            repositories = available
            if candidate.isEmpty, let pick = SyncAutopilot.pickRepository(available, expected: connection?.expectedRepo ?? connection?.repo) {
                candidate = pick
            }
            refresh(offline: false)
        } catch {
            guard isCurrentFlow(flow, account: account, token: token) else { return }
            let mapped = GitHubSyncError.classify(error)
            problem = mapped
            recordFailure(mapped, account: account, token: token)
        }
    }

    func createRepository() async {
        let account = accountId
        #if os(macOS)
        guard !MacHandoffRelayPause.shared.isPaused(account: account) else { return }
        #endif
        let flow = flowRevision
        guard busy == .none, login != nil, isCurrentFlow(flow, account: account),
              let token = store.token(accountId: account) else { return }
        busy = .creating
        defer { if flowRevision == flow { busy = .none } }
        do {
            let repo = try await client.createPrivateRepository(named: newRepoName, token: token)
            guard isCurrentFlow(flow, account: account, token: token) else { return }
            repositories.append(repo)
            candidate = repo.fullName
            problem = nil
        } catch {
            guard isCurrentFlow(flow, account: account, token: token) else { return }
            let mapped = GitHubSyncError.classify(error)
            problem = mapped
            recordFailure(mapped, account: account, token: token)
        }
    }

    /// Checks privacy and write access with a synthetic marker, then saves the
    /// confirmed choice for this account. A stale setup result cannot save.
    @discardableResult
    private func verify(repo: String, configuring: Bool) async -> Bool {
        let target = repo.trimmingCharacters(in: .whitespacesAndNewlines)
        let account = accountId
        #if os(macOS)
        guard !MacHandoffRelayPause.shared.isPaused(account: account) else { return false }
        #endif
        let flow = flowRevision
        guard busy == .none, isCurrentFlow(flow, account: account) else { return false }
        guard let token = store.token(accountId: account) else {
            refresh()
            problem = .unauthorized
            return false
        }
        let before = store.connection(accountId: account)
        if let expected = before?.expectedRepo, expected.caseInsensitiveCompare(target) != .orderedSame {
            problem = .notFound
            return false
        }
        busy = .verifying
        defer { if flowRevision == flow { busy = .none } }
        do {
            var verified = try await client.verify(target, token: token, deviceName: Self.deviceName, isCurrent: { [weak self] in
                guard let self else { return false }
                return await self.isCurrentVerification(flow, account: account, token: token, target: target,
                                                        beforeRepo: before?.repo, usesCandidate: configuring)
            })
            guard isCurrentVerification(flow, account: account, token: token, target: target,
                                        beforeRepo: before?.repo, usesCandidate: configuring) else { return false }
            verified.login = login
            verified.recordingsOnly = configuring || before?.permitsLegacyRelay == false
            if before?.repo.caseInsensitiveCompare(target) == .orderedSame {
                verified.lastMeetingSyncAt = store.connection(accountId: account)?.lastMeetingSyncAt
            }
            store.save(verified, accountId: account)
            problem = nil
            refresh(offline: false)
            if configuring, fixtureAccountID == nil, status.canTransfer { RelaySync.shared.scheduleSync() }
            return status.canTransfer
        } catch {
            guard isCurrentFlow(flow, account: account, token: token) else { return false }
            let mapped = GitHubSyncError.classify(error)
            problem = mapped
            if let access = relayAccess(allowOffline: true), access.repo.caseInsensitiveCompare(target) == .orderedSame {
                recordRelayFailure(mapped, access: access)
            } else {
                recordFailure(mapped, account: account, token: token)
            }
            return false
        }
    }

    private func isCurrentVerification(_ flow: Int, account: String, token: String, target: String,
                                       beforeRepo: String?, usesCandidate: Bool) -> Bool {
        guard isCurrentFlow(flow, account: account, token: token),
              store.connection(accountId: account)?.repo == beforeRepo else { return false }
        return !usesCandidate || candidate.trimmingCharacters(in: .whitespacesAndNewlines) == target
    }

    func retry() async {
        guard let access = relayAccess(allowOffline: true) else { refresh(); return }
        do {
            try await checkRepository(access)
            if fixtureAccountID == nil { RelaySync.shared.scheduleSync() }
        } catch {
            recordRelayFailure(error, access: access)
        }
    }

    func testConnection() async {
        guard let access = relayAccess(allowOffline: true) else { return }
        await verify(repo: access.repo, configuring: false)
    }

    func disconnect() {
        cancelAuthorization()
        store.disconnect(accountId: accountId)
        remoteAudio = [:]
        transfers = [:]
        repositories = []
        candidate = ""
        login = nil
        problem = nil
        step = .authorize
        refresh()
    }

    /// A pairing link opened on this device: remember the repo it names and
    /// open setup. Credentials are never in the link.
    @discardableResult
    func handlePairing(_ url: URL) -> Bool {
        guard let repo = SyncPairing.repository(from: url), isLaunchAccount else { return false }
        cancelAuthorization()
        store.expect(repo: repo, accountId: accountId)
        candidate = repo
        refresh()
        beginSetup(from: store.hasToken(accountId: accountId) ? .repository : .authorize)
        return true
    }

    var pairingURL: URL? {
        guard let repo = status.repository else { return nil }
        return SyncPairing.url(repo: repo, scheme: Self.urlScheme)
    }

    static var urlScheme: String {
        ((Bundle.main.object(forInfoDictionaryKey: "CFBundleURLTypes") as? [[String: Any]])?
            .first?["CFBundleURLSchemes"] as? [String])?.first ?? "arca"
    }

    // MARK: Per-recording audio

    func availability(for session: RecordingSession, hasLocalAudio: Bool) -> AudioAvailability {
        AudioAvailability.resolve(
            hasLocalAudio: hasLocalAudio,
            expectsAudio: Self.expectsAudio(session),
            syncReady: status.canTransfer,
            remoteHasAudio: remoteAudio[session.directoryName],
            transfer: transfers[session.directoryName])
    }

    /// Library rows: cheap, no file or network access. Non-empty
    /// `audioAssets` is the local signal; the audio bar checks the files.
    func libraryChip(for session: RecordingSession) -> AudioAvailability? {
        guard Self.expectsAudio(session) else { return nil }
        let availability = availability(for: session, hasLocalAudio: !session.audioAssets.isEmpty)
        return availability == .availableLocally ? nil : availability
    }

    static func expectsAudio(_ session: RecordingSession) -> Bool {
        if !session.audioAssets.isEmpty { return true }
        guard session.duration > 0, session.state == .ready else { return false }
        switch session.source {
        case .macMeeting, .voiceMemo, .watchMemo, .imported: return true
        case .dayLog, .screenshot, .shared: return false
        }
    }

    @ObservationIgnored private var inFlight: [String: RelayAccess] = [:]

    private func finishTransfer(_ uid: String, access: RelayAccess) {
        guard inFlight[uid] == access else { return }
        inFlight[uid] = nil
        if case .working? = transfers[uid] { transfers[uid] = nil }
    }

    /// A detail view may check whether audio was shared, but never fetch it.
    func checkRemote(_ session: RecordingSession) async {
        let uid = session.directoryName
        guard SyncRecordingID.isValid(uid), let access = relayAccess(), inFlight[uid] == nil else { return }
        do {
            let present = try await AudioTransfer(relay: access.relay).remoteHasAudio(uid: uid)
            guard isCurrent(access), inFlight[uid] == nil else { return }
            remoteAudio[uid] = present
            if isOffline { refresh(offline: false) }
        } catch {
            recordRelayFailure(error, access: access)
        }
    }

    /// The caller must pass the destination disclosed when the user confirmed.
    func send(_ session: RecordingSession, to repo: String) async {
        let uid = session.directoryName
        guard SyncRecordingID.isValid(uid), let access = relayAccess(),
              access.repo.caseInsensitiveCompare(repo) == .orderedSame, inFlight[uid] == nil else { return }
        inFlight[uid] = access
        defer { finishTransfer(uid, access: access) }
        transfers[uid] = .working(L("보내는 중", "Sending"))
        do {
            let directory = SessionPaths.sessionsRoot.resolvingSymlinksInPath().appendingPathComponent(uid, isDirectory: true)
            guard directory.resolvingSymlinksInPath().path == directory.path else { throw GitHubSyncError.missingFile }
            let files = try session.audioAssets.map { asset -> URL in
                let parts = asset.relativePath.split(separator: "/", omittingEmptySubsequences: false)
                guard parts.count == 2, parts[0] == uid,
                      let name = parts.last, name != ".", name != "..", !name.isEmpty else { throw GitHubSyncError.missingFile }
                let url = directory.appendingPathComponent(String(name))
                guard url.resolvingSymlinksInPath().path == url.path else { throw GitHubSyncError.missingFile }
                return url
            }
            let title = session.title
            // Legacy credentials are retained for existing metadata sync, but
            // neither legacy nor app setup is proof a repo is still private.
            try await checkRepository(access)
            guard isCurrent(access) else { return }
            try await AudioTransfer(relay: access.relay).upload(uid: uid, files: files, title: title,
                isCurrent: { [weak self] in await self?.isCurrent(access) == true })
            guard isCurrent(access) else { return }
            transfers[uid] = nil
            remoteAudio[uid] = true
        } catch {
            guard isCurrent(access) else { return }
            let mapped = GitHubSyncError.classify(error)
            transfers[uid] = mapped == .tooLarge ? .tooLarge : .uploadFailed(mapped.localizedDescription)
            recordRelayFailure(mapped, access: access)
        }
    }

    /// Download is initiated only by the Download action. An expired or
    /// replaced connection must not install staged files or save asset rows.
    func download(_ session: RecordingSession) async {
        let uid = session.directoryName
        guard SyncRecordingID.isValid(uid), let access = relayAccess(),
              let context = session.modelContext, inFlight[uid] == nil else { return }
        inFlight[uid] = access
        defer { finishTransfer(uid, access: access) }
        transfers[uid] = .working(L("가져오는 중", "Bringing it here"))
        do {
            try await downloadOnce(session, context: context, transfer: AudioTransfer(relay: access.relay)) {
                self.isCurrent(access) && session.modelContext === context
            }
            guard isCurrent(access) else { return }
            transfers[uid] = nil
            remoteAudio[uid] = true
        } catch {
            guard isCurrent(access) else { return }
            let mapped = GitHubSyncError.classify(error)
            if mapped == .notFound {
                remoteAudio[uid] = false
                transfers[uid] = nil
            } else {
                transfers[uid] = .downloadFailed((error as? AudioDownloadTransaction.Failure)?.localizedDescription ?? mapped.localizedDescription)
                recordRelayFailure(mapped, access: access)
            }
        }
    }

    private(set) var localAudioRevisions: [String: UUID] = [:]

    func localAudioRevision(for uid: String) -> UUID? { localAudioRevisions[uid] }

    private func downloadOnce(_ session: RecordingSession, context: ModelContext,
                              transfer: AudioTransfer, isCurrent: @escaping @MainActor @Sendable () -> Bool) async throws {
        let uid = session.directoryName
        guard SyncRecordingID.isValid(uid), isCurrent() else { throw CancellationError() }
        let directory = SessionPaths.directory(for: uid)
        let staged = try await transfer.stageDownload(uid: uid, into: directory, isCurrent: { await isCurrent() })
        guard !Task.isCancelled, isCurrent(), !session.isDeleted, session.modelContext === context,
              uid == session.directoryName, directory == SessionPaths.directory(for: uid) else {
            staged.discard()
            throw CancellationError()
        }
        try SessionAudioDownloadCommit.install(staged, for: session, save: { try context.save() })
        localAudioRevisions[uid] = UUID()
    }

    #if DEBUG
    /// Fixture-only: swap in a fresh mock scenario (Mac screenshot renders).
    func useFixture(_ scenario: String) {
        guard let fixture = SyncFixture.activate(scenario: scenario) else { return }
        cancelAuthorization()
        fixtureAccountID = SyncFixture.accountID
        store = fixture.store
        client = fixture.client
        remoteAudio = [:]
        transfers = [:]
        repositories = []
        candidate = ""
        login = nil
        problem = nil
        showingSetup = false
        fixture.server.autoApproveDevices(token: SyncFixture.accountToken, after: 4)
        refresh(offline: scenario == "offline")
    }

    /// Fixture-only: put the flow in a given state for screenshots.
    func fixtureSet(step: Step, busy: Busy = .none, deviceCode: GitHubSyncClient.DeviceCode? = nil,
                    problem: GitHubSyncError? = nil, repositories: [GitHubSyncClient.Repository]? = nil,
                    remoteAudio: [String: Bool]? = nil, transfers: [String: AudioAvailability.TransferOutcome]? = nil) {
        self.step = step
        self.busy = busy
        self.deviceCode = deviceCode
        self.problem = problem
        if let repositories { self.repositories = repositories }
        if let remoteAudio { self.remoteAudio = remoteAudio }
        if let transfers { self.transfers = transfers }
    }
    #endif
}
