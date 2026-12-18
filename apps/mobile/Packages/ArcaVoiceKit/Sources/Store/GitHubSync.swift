import Foundation
import ArcaVoiceCore

// GitHub sync setup (#58). Everything a device needs to know about its sync
// connection lives here so the status logic can be tested without UI:
//
// - The repository choice and its last verification are stored per Arca
//   account (`AccountDefaults`), and the token in that account's Keychain slot.
//   Switching accounts therefore never inherits another account's repo or
//   authorization.
// - Transcripts and notes sync automatically once connected; audio moves only
//   when someone asks for one recording (`AudioAvailability`).
// - Nothing here logs or formats a token; `GitHubSyncError` messages are built
//   from status codes, never from response bodies.

/// What this device may do with the selected repository.
public enum SyncAccess: String, Codable, Sendable {
    case readWrite
    case readOnly
}

/// The connection-level state shown in Settings → Sync and on the setup card.
public enum SyncStatus: Equatable, Sendable {
    /// No repository chosen for this Arca account.
    case notConfigured
    /// A repository is chosen but this device has no usable authorization
    /// (never granted, revoked, or expired).
    case needsAuthorization(repo: String)
    /// Another device chose `expected`; this one is pointed at `actual`.
    case wrongRepo(expected: String, actual: String)
    /// The repository can be read but not written: nothing can be sent.
    case readOnly(repo: String)
    /// The repository is public. Arca refuses to sync there.
    case publicRepoRefused(repo: String)
    /// Configured and last verified, but the network is unreachable now.
    case offline(repo: String)
    /// Verified read/write access to a private repository.
    case connected(repo: String, lastMeetingSync: Date?)

    public enum NextAction: Equatable, Sendable {
        case connect, reconnect, chooseRepository, retry, none
    }

    public var nextAction: NextAction {
        switch self {
        case .notConfigured: return .connect
        case .needsAuthorization: return .reconnect
        case .wrongRepo, .publicRepoRefused, .readOnly: return .chooseRepository
        case .offline: return .retry
        case .connected: return .none
        }
    }

    /// Sync is allowed to run (automatic transcript sync, explicit audio).
    public var canTransfer: Bool {
        if case .connected = self { return true }
        return false
    }

    public var repository: String? {
        switch self {
        case .notConfigured: return nil
        case .needsAuthorization(let repo), .readOnly(let repo), .publicRepoRefused(let repo),
             .offline(let repo), .connected(let repo, _): return repo
        case .wrongRepo(_, let actual): return actual
        }
    }
}

/// Everything stored for one account's sync connection besides the token.
public struct SyncConnection: Codable, Equatable, Sendable {
    public var repo: String
    public var access: SyncAccess?
    public var isPrivate: Bool?
    public var login: String?
    public var verifiedAt: Date?
    public var lastMeetingSyncAt: Date?
    /// The repository another device asked this one to use (pairing link).
    public var expectedRepo: String?
    /// A newly authorized app token cannot reuse an earlier repository grant.
    public var requiresVerification: Bool?
    /// Setup only discloses meeting sync, not the older full-device relay.
    public var recordingsOnly: Bool?

    public var permitsLegacyRelay: Bool {
        !(recordingsOnly ?? (verifiedAt != nil))
    }

    public init(repo: String, access: SyncAccess? = nil, isPrivate: Bool? = nil, login: String? = nil,
                verifiedAt: Date? = nil, lastMeetingSyncAt: Date? = nil, expectedRepo: String? = nil,
                requiresVerification: Bool? = nil, recordingsOnly: Bool? = nil) {
        self.repo = repo
        self.access = access
        self.isPrivate = isPrivate
        self.login = login
        self.verifiedAt = verifiedAt
        self.lastMeetingSyncAt = lastMeetingSyncAt
        self.expectedRepo = expectedRepo
        self.requiresVerification = requiresVerification
        self.recordingsOnly = recordingsOnly
    }

    /// Pure status derivation. `hasToken` is whether this account's Keychain
    /// slot holds a token; `offline` is the last observed reachability.
    public func status(hasToken: Bool, offline: Bool = false) -> SyncStatus {
        if repo.isEmpty { return .notConfigured }
        if let expectedRepo, expectedRepo.lowercased() != repo.lowercased() {
            return .wrongRepo(expected: expectedRepo, actual: repo)
        }
        guard hasToken else { return .needsAuthorization(repo: repo) }
        if requiresVerification == true { return .notConfigured }
        if isPrivate == false { return .publicRepoRefused(repo: repo) }
        if access == .readOnly { return .readOnly(repo: repo) }
        if offline { return .offline(repo: repo) }
        return .connected(repo: repo, lastMeetingSync: lastMeetingSyncAt)
    }
}

/// Where a device keeps its token. The Keychain in the app; memory in tests.
public protocol SyncTokenVault: Sendable {
    func token(accountId: String) -> String?
    func setToken(_ token: String, accountId: String) throws
    func deleteToken(accountId: String)
}

public struct KeychainSyncTokenVault: SyncTokenVault {
    public init() {}
    public func token(accountId: String) -> String? {
        KeychainStore.get(.github, accountId: accountId).flatMap { $0.isEmpty ? nil : $0 }
    }
    public func setToken(_ token: String, accountId: String) throws {
        try KeychainStore.set(token, for: .github, accountId: accountId)
    }
    public func deleteToken(accountId: String) {
        KeychainStore.delete(.github, accountId: accountId)
    }
}

/// Per-account persistence. The repo name is also the legacy `relayRepo` key,
/// so `GitHubRelay(accountId:)` and every existing sync path keep working.
public struct SyncConnectionStore: @unchecked Sendable {
    public static let metaKey = "githubSyncConnection"
    public static let repoKey = "relayRepo"

    let defaults: UserDefaults
    let vault: SyncTokenVault

    public init(defaults: UserDefaults = .standard, vault: SyncTokenVault = KeychainSyncTokenVault()) {
        self.defaults = defaults
        self.vault = vault
    }

    public func connection(accountId: String) -> SyncConnection? {
        let repo = defaults.string(forKey: AccountDefaults.key(Self.repoKey, accountId: accountId)) ?? ""
        let meta = defaults.data(forKey: AccountDefaults.key(Self.metaKey, accountId: accountId))
            .flatMap { try? Self.decoder.decode(SyncConnection.self, from: $0) }
        if repo.isEmpty, meta?.expectedRepo == nil { return nil }
        // A personal build provisioned before this flow existed has a repo and
        // token but no metadata. It was working, so keep it connected
        // (unverified) rather than downgrading it to "not configured".
        guard let meta else { return SyncConnection(repo: repo) }
        guard meta.repo.caseInsensitiveCompare(repo) == .orderedSame else {
            return SyncConnection(repo: repo, expectedRepo: meta.expectedRepo, requiresVerification: true)
        }
        return meta
    }

    public func status(accountId: String, offline: Bool = false) -> SyncStatus {
        guard let connection = connection(accountId: accountId) else { return .notConfigured }
        return connection.status(hasToken: hasToken(accountId: accountId), offline: offline)
    }

    public func save(_ connection: SyncConnection, accountId: String) {
        if connection.repo.isEmpty {
            defaults.removeObject(forKey: AccountDefaults.key(Self.repoKey, accountId: accountId))
        } else {
            defaults.set(connection.repo, forKey: AccountDefaults.key(Self.repoKey, accountId: accountId))
        }
        if let data = try? Self.encoder.encode(connection) {
            defaults.set(data, forKey: AccountDefaults.key(Self.metaKey, accountId: accountId))
        }
    }

    public func saveToken(_ token: String, accountId: String) throws {
        try vault.setToken(token, accountId: accountId)
    }

    /// Called only for OAuth setup, not pre-provisioned legacy credentials.
    public func saveSetupToken(_ token: String, accountId: String) throws {
        if var existing = connection(accountId: accountId) {
            existing.requiresVerification = true
            existing.recordingsOnly = true
            existing.login = nil
            save(existing, accountId: accountId)
        }
        try saveToken(token, accountId: accountId)
    }

    /// A response from an old request may not revoke a replacement token.
    @discardableResult
    public func invalidateToken(_ token: String, accountId: String) -> Bool {
        guard vault.token(accountId: accountId) == token else { return false }
        vault.deleteToken(accountId: accountId)
        return true
    }

    public func token(accountId: String) -> String? { vault.token(accountId: accountId) }

    public func hasToken(accountId: String) -> Bool { vault.token(accountId: accountId) != nil }

    /// Remembers which repository another device asked for, without touching
    /// this device's current choice or authorization.
    public func expect(repo: String, accountId: String) {
        var connection = connection(accountId: accountId) ?? SyncConnection(repo: "")
        connection.expectedRepo = repo
        save(connection, accountId: accountId)
    }

    public func recordMeetingSync(at date: Date = .now, accountId: String) {
        guard var connection = connection(accountId: accountId), !connection.repo.isEmpty else { return }
        connection.lastMeetingSyncAt = date
        save(connection, accountId: accountId)
    }

    /// Stops future transfers for this account only. Files already committed
    /// stay in the repository's history; the UI says so before calling this.
    public func disconnect(accountId: String) {
        vault.deleteToken(accountId: accountId)
        defaults.removeObject(forKey: AccountDefaults.key(Self.repoKey, accountId: accountId))
        defaults.removeObject(forKey: AccountDefaults.key(Self.metaKey, accountId: accountId))
    }

    static let encoder: JSONEncoder = {
        let e = JSONEncoder(); e.dateEncodingStrategy = .iso8601; return e
    }()
    static let decoder: JSONDecoder = {
        let d = JSONDecoder(); d.dateDecodingStrategy = .iso8601; return d
    }()
}

/// Recording identifiers are used as both local and GitHub path components.
/// Keep generated UUIDs, Watch/import IDs and fixture slugs; reject anything
/// requiring path or URL interpretation at the sync boundary.
public enum SyncRecordingID {
    public static func isValid(_ id: String) -> Bool {
        !id.isEmpty && id.utf8.count <= 128 && id.utf8.allSatisfy {
            switch $0 {
            case 45, 48...57, 65...90, 95, 97...122: true
            default: false
            }
        }
    }

    public static func fromMetadataFilename(_ filename: String) -> String? {
        guard filename.hasSuffix(".json") else { return nil }
        let id = String(filename.dropLast(".json".count))
        return isValid(id) ? id : nil
    }
}

/// The "bring your other device in" link. It carries the repository name and
/// nothing else; the second device authorizes on its own.
public enum SyncPairing {
    public static func url(repo: String, scheme: String = "arca") -> URL? {
        guard isRepositoryName(repo) else { return nil }
        var components = URLComponents()
        components.scheme = scheme
        components.host = "sync-pair"
        components.queryItems = [URLQueryItem(name: "repo", value: repo)]
        return components.url
    }

    /// The repository named by a pairing link, or nil for anything else —
    /// including a link that tries to carry a credential.
    public static func repository(from url: URL) -> String? {
        guard url.host == "sync-pair",
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
              items.count == 1, items[0].name == "repo",
              let repo = items[0].value, isRepositoryName(repo), !looksLikeCredential(repo)
        else { return nil }
        return repo
    }

    public static func isRepositoryName(_ value: String) -> Bool {
        let parts = value.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 2 else { return false }
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-_."))
        return parts.allSatisfy { part in
            !part.isEmpty && part.count <= 100 && part != "." && part != ".."
                && part.unicodeScalars.allSatisfy { $0.isASCII && allowed.contains($0) }
        }
    }

    static func looksLikeCredential(_ value: String) -> Bool {
        let lower = value.lowercased()
        return ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"].contains { lower.contains($0) }
    }
}

/// Per-recording audio state. Separate from the connection: a meeting can be
/// synced while its audio stays on the device that recorded it.
public enum AudioAvailability: Equatable, Sendable {
    /// A nonempty audio file is on this device.
    case availableLocally
    /// Notes or a transcript only; there never was audio to move.
    case transcriptOnly
    /// No audio here and sync is not set up on this device.
    case notConfigured
    /// The remote listing has no downloadable audio or includes an empty file.
    case remoteAudioNotReady
    /// Sent, waiting to be brought here.
    case readyToDownload
    /// Not on this device; whether it was sent hasn't been checked yet.
    case notOnThisDevice
    case transferring(String)
    case downloadFailed(String)
    case uploadFailed(String)
    case tooLarge

    public enum NextAction: Equatable, Sendable {
        case play, connect, download, askSender, retryDownload, retrySend, none
    }

    public var nextAction: NextAction {
        switch self {
        case .availableLocally: return .play
        case .transcriptOnly, .transferring, .tooLarge: return .none
        case .notConfigured: return .connect
        case .remoteAudioNotReady: return .askSender
        case .readyToDownload, .notOnThisDevice: return .download
        case .downloadFailed: return .retryDownload
        case .uploadFailed: return .retrySend
        }
    }

    public enum TransferOutcome: Equatable, Sendable {
        case working(String)
        case downloadFailed(String)
        case uploadFailed(String)
        case tooLarge
    }

    /// Inputs are cheap, already-known facts — no file or network access, so
    /// this is safe to call while rendering a Library row.
    public static func resolve(hasLocalAudio: Bool, expectsAudio: Bool, syncReady: Bool,
                               remoteHasAudio: Bool?, transfer: TransferOutcome?) -> AudioAvailability {
        switch transfer {
        case .working(let message)?: return .transferring(message)
        case .downloadFailed(let reason)?: return hasLocalAudio ? .availableLocally : .downloadFailed(reason)
        case .uploadFailed(let reason)?: return .uploadFailed(reason)
        case .tooLarge?: return .tooLarge
        case nil: break
        }
        if hasLocalAudio { return .availableLocally }
        guard expectsAudio else { return .transcriptOnly }
        guard syncReady else { return .notConfigured }
        switch remoteHasAudio {
        case true?: return .readyToDownload
        case false?: return .remoteAudioNotReady
        case nil: return .notOnThisDevice
        }
    }
}

/// Errors with user-facing text that never echoes a response body or token.
public enum GitHubSyncError: Error, Equatable, LocalizedError, Sendable {
    case offline
    case unauthorized
    case forbidden
    case notFound
    case publicRepository
    case readOnly
    case creationNotAllowed
    case nameTaken
    case tooLarge
    case missingFile
    case markerMismatch
    case deviceFlowDenied
    case deviceFlowExpired
    case notAvailableInThisBuild
    case server(Int)

    public var errorDescription: String? {
        switch self {
        case .offline: return L("인터넷이 끊겼어요", "You're offline")
        case .unauthorized: return L("GitHub 연결이 끊겼어요", "GitHub access ended")
        case .forbidden: return L("이 저장소엔 권한이 없어요", "No access to this repo")
        case .notFound: return L("저장소가 안 보여요", "Can't see this repo")
        case .publicRepository: return L("공개 저장소는 안 써요", "Public repos aren't used")
        case .readOnly: return L("읽기 전용이라 못 보내요", "Read-only, can't send")
        case .creationNotAllowed: return L("여기선 저장소를 못 만들어요", "Can't create repos here")
        case .nameTaken: return L("같은 이름이 이미 있어요", "That name is taken")
        case .tooLarge: return L("90MB가 넘어요", "Over 90 MB")
        case .missingFile: return L("녹음 파일이 없어요", "No recording file here")
        case .markerMismatch: return L("테스트 파일이 안 돌아왔어요", "Test file didn't come back")
        case .deviceFlowDenied: return L("GitHub에서 허락하지 않았어요", "Not approved on GitHub")
        case .deviceFlowExpired: return L("코드가 만료됐어요", "That code expired")
        case .notAvailableInThisBuild: return L("이 빌드엔 GitHub 앱이 없어요", "No GitHub app in this build")
        case .server(let status): return L("GitHub 응답 없음 (\(status))", "GitHub didn't answer (\(status))")
        }
    }

    public static func classify(_ error: Error) -> GitHubSyncError {
        if let error = error as? GitHubSyncError { return error }
        if let error = error as? URLError {
            switch error.code {
            case .notConnectedToInternet, .networkConnectionLost, .cannotFindHost,
                 .cannotConnectToHost, .timedOut, .dataNotAllowed, .internationalRoamingOff:
                return .offline
            default: return .server(error.errorCode)
            }
        }
        return .server(-1)
    }

    static func from(status: Int) -> GitHubSyncError? {
        switch status {
        case 200..<300: return nil
        case 401: return .unauthorized
        case 403: return .forbidden
        case 404: return .notFound
        case 413: return .tooLarge
        default: return .server(status)
        }
    }
}
