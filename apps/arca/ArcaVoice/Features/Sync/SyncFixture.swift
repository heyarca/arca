#if DEBUG
import Foundation
import SwiftData
import ArcaVoiceKit

/// `-arcaSyncFixture <scenario>`: runs the sync setup against the in-memory
/// `GitHubMockServer` with an isolated defaults suite and token vault, so the
/// simulator and screenshot runs never touch a real GitHub account, the real
/// Keychain or the user's settings. Device-flow approval happens on its own a
/// moment after the code appears.
///
/// Scenarios: fresh, ambiguous (two Arca repos), connected, readonly, public,
/// wrong, revoked, offline. `-arcaSyncStep authorize|code|repository|done`
/// opens the flow on that step.
@MainActor
struct SyncFixture {
    let store: SyncConnectionStore
    let client: GitHubSyncClient
    let server: GitHubMockServer
    let scenario: String

    static let accountID = "fixture-sync-account"
    static let accountToken = "fixture-token-this-device"

    private nonisolated static func argument(after flag: String) -> String? {
        let args = ProcessInfo.processInfo.arguments
        guard let index = args.firstIndex(of: flag), args.indices.contains(index + 1) else { return nil }
        return args[index + 1]
    }

    nonisolated static var scenario: String? {
        #if os(macOS)
        argument(after: "-arcaSyncFixture")
            ?? (ProcessInfo.processInfo.arguments.contains("-arcaRenderSyncSetup") ? "fresh" : nil)
        #elseif targetEnvironment(simulator)
        argument(after: "-arcaSyncFixture")
        #else
        nil
        #endif
    }
    static var requestedStep: String? { argument(after: "-arcaSyncStep") }

    static func activate(scenario override: String? = nil) -> SyncFixture? {
        // Other isolated UI fixtures can open a sync card too. Give them a
        // disconnected mock without adding any of the Sync fixture rows.
        let fallback = SidebarFixtureMode.isActive ? "isolated" : nil
        guard let scenario = override ?? scenario ?? fallback else { return nil }
        let server = GitHubMockServer()
        server.addUser(login: "min", token: accountToken)
        server.addRepo(.init(fullName: "min/arca-sync", isPrivate: true, writers: [accountToken]), grantedTo: [accountToken])
        server.addRepo(.init(fullName: "min/dotfiles", isPrivate: false, writers: [accountToken]), grantedTo: [accountToken])
        server.addRepo(.init(fullName: "thezone/team-notes", isPrivate: true, writers: []), grantedTo: [accountToken])
        if scenario == "ambiguous" {
            server.addRepo(.init(fullName: "min/arca-notes", isPrivate: true, writers: [accountToken]), grantedTo: [accountToken])
        }
        if scenario != "isolated" {
            server.setFile("min/arca-sync", "audio/fixture-sync-ready/microphone.wav", SessionAudioFixture.tone(seconds: 200))
        }

        let defaults = UserDefaults(suiteName: "arca-sync-fixture-\(UUID().uuidString)")!
        let store = SyncConnectionStore(defaults: defaults, vault: FixtureVault())
        let account = accountID
        let verified = SyncConnection(repo: "min/arca-sync", access: .readWrite, isPrivate: true, login: "min",
                                      verifiedAt: Date().addingTimeInterval(-90),
                                      lastMeetingSyncAt: Date().addingTimeInterval(-240))
        var connection: SyncConnection?
        var token = true
        switch scenario {
        case "connected", "offline": connection = verified
        case "readonly":
            connection = verified; connection?.repo = "thezone/team-notes"; connection?.access = .readOnly
        case "public":
            connection = verified; connection?.repo = "min/dotfiles"; connection?.isPrivate = false
        case "wrong":
            connection = verified; connection?.repo = "thezone/team-notes"; connection?.expectedRepo = "min/arca-sync"
        case "revoked":
            connection = verified; token = false
        default:
            token = false
        }
        if let connection { store.save(connection, accountId: account) }
        if token { try? store.saveToken(accountToken, accountId: account) }
        if scenario == "offline" { server.setOffline(true) }

        let session = server.session()
        GitHubRelay.transport = (GitHubMockServer.api, session)
        let client = GitHubSyncClient(clientID: scenario == "unconfigured-build" ? nil : "Iv1.fixture",
                                      endpoints: .init(api: GitHubMockServer.api, web: GitHubMockServer.web),
                                      session: session)
        return SyncFixture(store: store, client: client, server: server, scenario: scenario)
    }

    func prepare(_ center: SyncCenter) {
        // Stand in for the person tapping Approve on github.com.
        server.autoApproveDevices(token: Self.accountToken, after: 4)
        let offline = scenario == "offline"
        let store = store
        Task { @MainActor in
            center.refresh(offline: offline)
            guard let step = Self.requestedStep else { return }
            try? await Task.sleep(for: .milliseconds(600))
            switch step {
            case "authorize": center.beginSetup(from: .authorize)
            case "code":
                center.beginSetup(from: .authorize)
                await center.startAuthorization()
            case "repository":
                try? store.saveToken(Self.accountToken, accountId: Self.accountID)
                center.refresh()
                center.beginSetup(from: .repository)
            case "done": center.beginSetup(from: .done)
            default: break
            }
        }
    }

    /// Library rows that show each audio state. Fictional content only.
    static func seedLibrary(in context: ModelContext) {
        // Same day and times on every capture, whatever the clock says, so
        // screenshots from different runs compare like for like.
        let anchor = Calendar.current.date(bySettingHour: 14, minute: 30, second: 0, of: .now) ?? .now
        func meeting(_ uid: String, _ title: String, _ summary: String, minutesAgo: Double, minutes: Double,
                     audio: Data? = nil, notesOnly: Bool = false, missingLocalFile: Bool = false) {
            let session = RecordingSession(title: title, source: notesOnly ? .shared : .voiceMemo, directoryName: uid,
                                           createdAt: anchor.addingTimeInterval(-minutesAgo * 60))
            session.state = .ready
            session.duration = notesOnly ? 0 : minutes * 60
            let note = SessionNote()
            note.summaryMarkdown = summary
            session.note = note
            context.insert(session)
            session.segments = [StoredSegment(text: "A fictional line from the meeting.", start: 0, end: 3, channel: .microphone)]
            if let audio {
                let directory = SyncFixtureAudioRoot.url.appendingPathComponent(uid, isDirectory: true)
                do {
                    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                    try audio.write(to: directory.appendingPathComponent("microphone.wav"), options: .atomic)
                    session.audioAssets = [AudioAsset(channel: .microphone, relativePath: "\(uid)/microphone.wav", duration: session.duration)]
                } catch {
                    assertionFailure("Can't write the disposable sync audio fixture")
                }
            } else if missingLocalFile {
                session.audioAssets = [AudioAsset(channel: .microphone, relativePath: "\(uid)/microphone.wav", duration: session.duration)]
            }
        }
        // Enough bytes per second that the silence check sees real sound.
        meeting("fixture-sync-local", "Juniper weekly", "Launch moved to Friday; Dana owns the checklist.",
                minutesAgo: 30, minutes: 18, audio: SessionAudioFixture.tone(seconds: 150))
        meeting("fixture-sync-ready", "Rowan design review", "Two layouts left; picking one after user tests.",
                minutesAgo: 90, minutes: 42, missingLocalFile: true)
        meeting("fixture-sync-notsent", "Customer call", "Wants export to CSV before renewing in March.",
                minutesAgo: 150, minutes: 7)
        // A second of tone stretched over 25 minutes reads as digital silence.
        meeting("fixture-sync-silent", "Studio standup", "",
                minutesAgo: 180, minutes: 25, audio: SessionAudioFixture.tone())
        // What the recorder writes on a silent recording (the Mac heartbeat
        // labels older ones the same way).
        if let silent = try? context.fetch(FetchDescriptor<RecordingSession>()).first(where: { $0.directoryName == "fixture-sync-silent" }) {
            silent.processingError = FinalPassRunner.silentRecordingMessage
            silent.segments = []
            silent.note = nil
        }
        meeting("fixture-sync-notes", "Shared notes", "Reading list for the offsite.",
                minutesAgo: 210, minutes: 0, notesOnly: true)
        try? context.save()
    }
}

enum SyncFixtureAudioRoot {
    static let url: URL = {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-sync-fixture-\(UUID().uuidString)", isDirectory: true)
        atexit { SyncFixtureAudioRoot.cleanup() }
        return root
    }()

    static func cleanup() {
        try? FileManager.default.removeItem(at: url)
    }
}

private final class FixtureVault: SyncTokenVault, @unchecked Sendable {
    private var tokens: [String: String] = [:]
    private let lock = NSLock()
    func token(accountId: String) -> String? { lock.withLock { tokens[accountId] } }
    func setToken(_ token: String, accountId: String) throws { lock.withLock { tokens[accountId] = token } }
    func deleteToken(accountId: String) { lock.withLock { _ = tokens.removeValue(forKey: accountId) } }
}

/// A one-second 440 Hz WAV so a "downloaded" fixture actually plays.
enum SessionAudioFixture {
    static func tone(seconds: Double = 1, rate: Int = 8000) -> Data {
        let samples = Int(seconds * Double(rate))
        var pcm = Data(capacity: samples * 2)
        for index in 0..<samples {
            let value = Int16(sin(Double(index) / Double(rate) * 2 * .pi * 440) * 3000)
            withUnsafeBytes(of: value.littleEndian) { pcm.append(contentsOf: $0) }
        }
        var header = Data()
        func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { header.append(contentsOf: $0) } }
        func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { header.append(contentsOf: $0) } }
        header.append(contentsOf: Array("RIFF".utf8)); u32(UInt32(36 + pcm.count))
        header.append(contentsOf: Array("WAVEfmt ".utf8)); u32(16); u16(1); u16(1)
        u32(UInt32(rate)); u32(UInt32(rate * 2)); u16(2); u16(16)
        header.append(contentsOf: Array("data".utf8)); u32(UInt32(pcm.count))
        return header + pcm
    }
}
#endif
