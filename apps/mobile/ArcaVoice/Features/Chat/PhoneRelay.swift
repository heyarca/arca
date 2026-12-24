#if os(iOS)
import ArcaVoiceKit
import Foundation
import Network
import SwiftData
import SwiftUI
import UserNotifications

enum RelayError: Error { case offline, signedOut }

struct RelayMessage: Codable, Identifiable {
    let id: String
    let role: String
    var text: String
    var attachments: [RelayAttachment]?
    var changedFiles: PhoneChangedFiles?
    var workSteps: PhoneWorkSteps?
}

struct RelayFrame: Codable {
    let type: String
    let request: String
    var thread: String?
    var text: String?
    var runInProgress: Bool?
    var details: Bool?
    var file: String?
    var question: String?
    var answers: [String: RelayAnswer]?
    var pendingQuestions: [RelayQuestionSet]?
    var data: String?
    var threads: [RelayThread]?
    var messages: [RelayMessage]?
    var pendingApprovals: [RelayApproval]?
    var approvals: [RelayApproval]?
    var approval: String?
    var decision: String?
    var child: String?
    /// Runs this phone starts keep approvals pending for its cards instead of declining them.
    var approvalCards: Bool?
    var title: String?
    var threadId: String?
}

struct RelayDestination: Identifiable, Equatable {
    let host: String
    let thread: String?
    let account: String?
    let id: UUID
    let initialDraft: String
    var title: String?

    init(host: String, thread: String?, account: String?, initialDraft: String = "", title: String? = nil) {
        self.host = host
        self.thread = thread
        self.account = account
        self.initialDraft = initialDraft
        self.title = title
        id = UUID()
    }
}

@MainActor @Observable
final class PhoneRelay {
    static let shared = PhoneRelay()
    var destination: RelayDestination?
    private var pushToken: String?
    private var lastCredential: String?
    private var registeredCredential: String?
    private var registeredLanguage: String?
    private var currentAccount: String?
    private var pending: RelayDestination?
    var hasPendingRoute: Bool { pending != nil }
    private static var origin: URL? {
        guard let raw = Bundle.main.object(forInfoDictionaryKey: "ArcaPhoneRelayURL") as? String,
              let url = URL(string: raw), url.scheme == "https", url.host != nil else { return nil }
        return url
    }

    private func request(_ path: String, credential: String) throws -> URLRequest {
        guard let origin = Self.origin else { throw RelayError.offline }
        var req = URLRequest(url: origin.appendingPathComponent(path))
        req.setValue(credential, forHTTPHeaderField: "x-arca-device")
        req.timeoutInterval = 12
        return req
    }

    private func data(_ req: URLRequest) async throws -> Data {
        let (bytes, response) = try await URLSession.shared.data(for: req)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw RelayError.offline }
        return bytes
    }

    func refresh() async {
        let credential = ArcaCloudAccount.storedToken
        if let old = lastCredential, old != credential {
            destination = nil
            currentAccount = nil
            actionConflictsByScope.removeAll()
            transcriptConflictsByScope.removeAll()
            registeredCredential = nil
            if var req = try? request("unregister", credential: old) {
                req.httpMethod = "DELETE"
                _ = try? await data(req)
            }
        }
        guard credential == ArcaCloudAccount.storedToken else { return }
        lastCredential = credential
        guard let credential, let req = try? request("identity", credential: credential),
              let bytes = try? await data(req),
              let value = try? JSONDecoder().decode([String: String].self, from: bytes),
              let account = value["account"], credential == ArcaCloudAccount.storedToken else { return }
        currentAccount = account
        if let route = pending {
            pending = nil
            if route.account == account { destination = route }
        }
        let center = UNUserNotificationCenter.current()
        let settings = await center.notificationSettings()
        if settings.authorizationStatus == .notDetermined {
            guard (try? await center.requestAuthorization(options: [.alert, .sound])) == true else { return }
        } else if settings.authorizationStatus == .denied { return }
        UIApplication.shared.registerForRemoteNotifications()
        await registerToken()
    }

    func receivedToken(_ bytes: Data) {
        let token = bytes.map { String(format: "%02x", $0) }.joined()
        if pushToken != token { registeredCredential = nil }
        pushToken = token
        Task { await registerToken() }
    }

    private func registerToken() async {
        guard let token = pushToken, let credential = lastCredential, currentAccount != nil,
              credential == ArcaCloudAccount.storedToken, (registeredCredential != credential || registeredLanguage != ArcaLang.code),
              var req = try? request("push", credential: credential) else { return }
        #if DEBUG
        let sandbox = true
        #else
        let sandbox = false
        #endif
        req.httpMethod = "PUT"
        let lang = ArcaLang.code
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["token": token, "sandbox": sandbox, "lang": lang])
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        if (try? await data(req)) != nil, credential == lastCredential, token == pushToken {
            registeredCredential = credential
            registeredLanguage = lang
        }
    }

    func tapped(host: String, thread: String, account: String) {
        pending = RelayDestination(host: host, thread: thread, account: account)
        Task { await refresh() }
    }

    func hosts(timeout: TimeInterval = 12) async throws -> [String] {
        guard let credential = ArcaCloudAccount.storedToken else { throw RelayError.signedOut }
        var req = try request("hosts", credential: credential)
        req.timeoutInterval = timeout
        let bytes = try await data(req)
        guard credential == ArcaCloudAccount.storedToken else { throw RelayError.signedOut }
        return try JSONDecoder().decode([String].self, from: bytes)
    }

    func connection(host: String, libraryAccount: String? = nil, allowsCellular: Bool = false) throws -> URLSessionWebSocketTask {
        guard let credential = ArcaCloudAccount.storedToken else { throw RelayError.signedOut }
        var req = try request("phone", credential: credential)
        guard var url = URLComponents(url: req.url!, resolvingAgainstBaseURL: false) else { throw RelayError.offline }
        url.scheme = "wss"
        url.queryItems = [URLQueryItem(name: "host", value: host)]
        req.url = url.url
        if let libraryAccount {
            req.setValue(libraryAccount, forHTTPHeaderField: "x-expected-account")
            req.allowsCellularAccess = allowsCellular
        }
        let task = URLSession.shared.webSocketTask(with: req)
        task.resume()
        return task
    }
    /// One library request and its reply on an open phone socket.
    private static func exchange(_ socket: URLSessionWebSocketTask, _ collection: String, _ body: [String: Any],
                                 check: () throws -> Void) async throws -> [String: Any] {
        try check()
        let id = UUID().uuidString
        let bytes = try JSONSerialization.data(withJSONObject: ["type":"librarySync","request":id,
            "collection":collection,"body":body] as [String:Any])
        guard bytes.count <= 256 * 1024 else { throw RelayError.offline }
        let deadline = Task {
            try await Task.sleep(for: .seconds(15))
            socket.cancel(with: .goingAway, reason: nil)
        }
        defer { deadline.cancel() }
        try await socket.send(.string(String(decoding: bytes, as: UTF8.self)))
        let response = try await socket.receive()
        try check()
        guard case .string(let raw) = response, raw.utf8.count <= 256 * 1024,
              let frame = try JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String:Any],
              frame["request"] as? String == id, frame["type"] as? String == "libraryResult",
              let result = frame["body"] as? [String:Any] else { throw RelayError.offline }
        return result
    }

    /// Trade notes with the Mac this phone writes notes with, over any network (they are small
    /// text, unlike meeting audio). The first Mac seen becomes that Mac.
    // ponytail: one Mac per phone; a second Mac's notes need a per-host base, add when someone has two.
    func syncNotes(_ store: NoteStore) async throws {
        guard AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId,
              let credential = ArcaCloudAccount.storedToken else { return }
        let key = "phoneNotesHost.v1"
        let online = try await hosts(timeout: 5)
        let saved = AccountDefaults.string(key)
        guard let host = saved.map({ online.contains($0) ? $0 : nil }) ?? online.sorted().first else { return }
        AccountDefaults.set(host, for: key)
        var identity = try request("identity", credential: credential)
        identity.timeoutInterval = 5
        guard let owner = try JSONDecoder().decode([String: String].self, from: await data(identity))["account"] else { return }
        let socket = try connection(host: host, libraryAccount: owner, allowsCellular: true)
        defer { socket.cancel(with: .goingAway, reason: nil) }
        let check = {
            try Task.checkCancellation()
            guard ArcaCloudAccount.storedToken == credential,
                  AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId else { throw RelayError.signedOut }
        }
        try await NoteSync.run(store: store) { body in try await Self.exchange(socket, "notes", body, check: check) }
    }

    private(set) var libraryScope: String?
    private var actionConflictsByScope: [String: Set<String>] = [:]
    private var transcriptConflictsByScope: [String: Set<String>] = [:]

    func hasActionConflict(meeting uid: String) -> Bool {
        let key = UUID(uuidString: uid)?.uuidString ?? uid
        return actionConflictsByScope.values.contains { $0.contains(key) }
    }

    func hasTranscriptConflict(meeting uid: String) -> Bool {
        let key = UUID(uuidString: uid)?.uuidString ?? uid
        return transcriptConflictsByScope.values.contains { $0.contains(key) }
    }
    private let libraryPath = NWPathMonitor()
    private var libraryLoop: Task<Void, Never>?
    private var privateMeetingsLoop: Task<Void, Never>?
    private var librarySocket: URLSessionWebSocketTask?

    func configureLibrary(_ container: ModelContainer) {
        libraryPath.pathUpdateHandler = { [weak self] path in
            Task { @MainActor in
                guard let self else { return }
                self.libraryLoop?.cancel()
                self.privateMeetingsLoop?.cancel()
                self.librarySocket?.cancel(with: .goingAway, reason: nil)
                guard path.status == .satisfied, path.usesInterfaceType(.wifi) else { return }
                self.libraryLoop = Task { @MainActor in
                    while !Task.isCancelled {
                        try? await self.syncLibraries(container.mainContext)
                        try? await Task.sleep(for: .seconds(30))
                    }
                }
                self.privateMeetingsLoop = Task { @MainActor in
                    while !Task.isCancelled {
                        await self.syncPrivateMeetings(container.mainContext)
                        try? await Task.sleep(for: .seconds(30))
                    }
                }
            }
        }
        libraryPath.start(queue: DispatchQueue(label: "app.heyarca.library-wifi"))
    }

    func pairPrivateMeetings(_ input: String) async throws {
        guard !SidebarFixtureMode.isActive, let pairing = PrivateMeetingInbox.parsePairingCode(input),
              let credential = ArcaCloudAccount.storedToken,
              let phone = PrivateMeetingInbox.device(credential) else { throw RelayError.signedOut }
        let localAccount = AccountStore.currentAccountId()
        func check() throws {
            try checkPrivatePhone(credential: credential, localAccount: localAccount)
        }
        try check()
        var identity = try request("identity", credential: credential)
        identity.allowsCellularAccess = false
        let owner = try JSONDecoder().decode([String: String].self, from: await data(identity))
        try check()
        guard let account = owner["account"], owner["device"] == phone,
              AccountDefaults.string("phoneLibraryCloudOwner.v1").map({ $0 == account }) ?? true else {
            throw RelayError.signedOut
        }
        let socket = try connection(host: pairing.host, libraryAccount: account)
        defer { socket.cancel(with: .goingAway, reason: nil) }
        let reply = try await Self.exchange(socket, "meetingPrivate", ["op": "pair", "code": pairing.code], check: check)
        guard reply["paired"] as? Bool == true else { throw RelayError.offline }
        try check()
        var pairs = PrivateMeetingInbox.pairs.filter { $0.owner == account && $0.phone == phone && $0.host != pairing.host }
        pairs.append(.init(owner: account, host: pairing.host, phone: phone))
        try PrivateMeetingInbox.savePairs(pairs)
    }

    func unpairPrivateMeetings(_ pair: PrivateMeetingInbox.Pair) async throws {
        let localAccount = AccountStore.currentAccountId()
        guard localAccount == ArcaVoiceApp.activeAccountId else { throw RelayError.signedOut }
        // Even if the Mac is offline, remove this phone's permission to fetch first.
        try PrivateMeetingInbox.savePairs(PrivateMeetingInbox.pairs.filter { $0 != pair })
        guard let credential = ArcaCloudAccount.storedToken, PrivateMeetingInbox.device(credential) == pair.phone else {
            throw RelayError.signedOut
        }
        func check() throws {
            try checkPrivatePhone(credential: credential, localAccount: localAccount)
        }
        try check()
        let socket = try connection(host: pair.host, libraryAccount: pair.owner)
        defer { socket.cancel(with: .goingAway, reason: nil) }
        _ = try await Self.exchange(socket, "meetingPrivate", ["op": "unpair"], check: check)
    }

    private func checkPrivatePhone(credential: String, localAccount: String) throws {
        try Task.checkCancellation()
        guard libraryPath.currentPath.usesInterfaceType(.wifi),
              ArcaCloudAccount.storedToken == credential,
              AccountStore.currentAccountId() == localAccount, localAccount == ArcaVoiceApp.activeAccountId else {
            throw RelayError.signedOut
        }
    }

    private func syncPrivateMeetings(_ context: ModelContext) async {
        guard !SidebarFixtureMode.isActive, let credential = ArcaCloudAccount.storedToken,
              let owner = AccountDefaults.string("phoneLibraryCloudOwner.v1"),
              let phone = PrivateMeetingInbox.device(credential) else { return }
        let localAccount = AccountStore.currentAccountId()
        for pair in PrivateMeetingInbox.pairs where pair.owner == owner && pair.phone == phone {
            func check() throws {
                try checkPrivatePhone(credential: credential, localAccount: localAccount)
                guard PrivateMeetingInbox.pairs.contains(pair),
                      AccountDefaults.string("phoneLibraryCloudOwner.v1") == owner else { throw RelayError.signedOut }
            }
            do {
                try check()
                var socket: URLSessionWebSocketTask?
                defer { socket?.cancel(with: .goingAway, reason: nil) }
                try await PrivateMeetingInbox.shared.run(context: context, pair: pair, sessions: SessionPaths.sessionsRoot,
                                                         accountID: localAccount, check: check) { body in
                    try check()
                    let active = try socket ?? connection(host: pair.host, libraryAccount: owner)
                    socket = active
                    do {
                        return try await withTaskCancellationHandler {
                            try await Self.exchange(active, "meetingPrivate", body, check: check)
                        } onCancel: {
                            active.cancel(with: .goingAway, reason: nil)
                        }
                    } catch {
                        active.cancel(with: .goingAway, reason: nil)
                        socket = nil
                        throw error
                    }
                }
            } catch { continue }
        }
    }

    private func syncLibraries(_ context: ModelContext) async throws {
        let localAccount = AccountStore.currentAccountId()
        guard localAccount == ArcaVoiceApp.activeAccountId,
              let credential = ArcaCloudAccount.storedToken else { return }
        func check() throws {
            try Task.checkCancellation()
            guard libraryPath.currentPath.usesInterfaceType(.wifi),
                  ArcaCloudAccount.storedToken == credential,
                  AccountStore.currentAccountId() == localAccount,
                  localAccount == ArcaVoiceApp.activeAccountId else { throw RelayError.signedOut }
        }
        var identity = try request("identity", credential: credential)
        identity.allowsCellularAccess = false
        let bytes = try await data(identity)
        try check()
        guard let owner = try JSONDecoder().decode([String:String].self, from: bytes)["account"] else { return }
        // A local SwiftData store may only replicate under its first authenticated cloud owner.
        let key = "phoneLibraryCloudOwner.v1"
        guard AccountDefaults.string(key).map({ $0 == owner }) ?? true else { throw RelayError.signedOut }
        AccountDefaults.set(owner, for: key)
        var discovery = try request("hosts", credential: credential)
        discovery.allowsCellularAccess = false
        discovery.setValue(owner, forHTTPHeaderField: "x-expected-account")
        let hosts = try JSONDecoder().decode([String].self, from: await data(discovery))
        try check()
        let scopes = Set(hosts.map { owner + "." + $0 })
        actionConflictsByScope = actionConflictsByScope.filter { scopes.contains($0.key) }
        transcriptConflictsByScope = transcriptConflictsByScope.filter { scopes.contains($0.key) }
        for host in Set(hosts).sorted() {
            try check()
            let socket = try connection(host: host, libraryAccount: owner)
            let scope = owner + "." + host
            libraryScope = scope
            librarySocket = socket
            defer { if librarySocket === socket { libraryScope = nil }; socket.cancel(with: .goingAway, reason: nil) }
            func exchange(_ collection: String, _ body: [String:Any]) async throws -> [String:Any] {
                try await Self.exchange(socket, collection, body, check: check)
            }
            func reportActionConflict(_ uid: String, _ conflict: Bool) {
                guard (try? check()) != nil else { return }
                if conflict { actionConflictsByScope[scope, default: []].insert(uid) }
                else { actionConflictsByScope[scope]?.remove(uid) }
            }
            func reportTranscriptConflict(_ uid: String, _ conflict: Bool) {
                guard (try? check()) != nil else { return }
                if conflict { transcriptConflictsByScope[scope, default: []].insert(uid) }
                else { transcriptConflictsByScope[scope]?.remove(uid) }
            }
            try? await MeetingLibrarySync.run(context: context, scope: scope, hostID: host, accountID: localAccount,
                                              audioExists: MeetingShareSend.localAudioExists,
                                              reportActionConflict: reportActionConflict,
                                              reportTranscriptConflict: reportTranscriptConflict) { try await exchange("meetings", $0) }
            try check()
            try? await ChatLibrarySync.run(context: context) { try await exchange("chats", $0) }
        }
    }

}

struct RelayAttachment: Codable, Identifiable {
    let id: String
    let type: String
    let name: String
}

enum RelayAnswer: Codable, Equatable {
    case text(String)
    case choices([String])

    init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if let text = try? value.decode(String.self) { self = .text(text) }
        else { self = .choices(try value.decode([String].self)) }
    }

    func encode(to encoder: Encoder) throws {
        var value = encoder.singleValueContainer()
        switch self {
        case .text(let text): try value.encode(text)
        case .choices(let choices): try value.encode(choices)
        }
    }
}

struct RelayQuestion: Codable, Identifiable {
    struct Option: Codable {
        let label: String
        let value: String?
        let description: String?
        var wire: String { value ?? label }
    }
    let id: String
    let question: String
    let header: String?
    let options: [Option]
    let multiSelect: Bool?
    let required: Bool?
    let allowCustomAnswer: Bool?
    let initialAnswer: String?
    var initial: RelayAnswer {
        if let initialAnswer { return .text(initialAnswer) }
        return multiSelect == true ? .choices([]) : .text("")
    }
}

struct RelayQuestionSet: Codable, Identifiable {
    let requestId: String
    let questions: [RelayQuestion]
    var id: String { requestId }
}

struct PhoneQuestionCard: View {
    let item: RelayQuestionSet
    let busy: Bool
    let failed: Bool
    let submit: ([String: RelayAnswer]) -> Void
    @State private var edits: [String: RelayAnswer] = [:]

    private var answers: [String: RelayAnswer] {
        var values: [String: RelayAnswer] = [:]
        for q in item.questions { values[q.id] = edits[q.id] ?? q.initial }
        return values
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(item.questions) { q in
                if let header = q.header, !header.isEmpty { Text(header).font(.caption) }
                Text(q.question).font(.headline)
                let answer = edits[q.id] ?? q.initial
                ForEach(q.options, id: \.wire) { option in
                    let choices: [String] = if case .choices(let list) = answer { list } else { [] }
                    let checked = answer == .text(option.wire) || choices.contains(option.wire)
                    Button {
                        if q.multiSelect == true {
                            edits[q.id] = .choices(checked ? choices.filter { $0 != option.wire } : choices + [option.wire])
                        } else { edits[q.id] = .text(option.wire) }
                    } label: {
                        Label {
                            VStack(alignment: .leading) {
                                Text(option.label)
                                if let detail = option.description, detail != option.label {
                                    Text(detail).font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        } icon: { Image(systemName: checked ? "checkmark.circle.fill" : "circle") }
                    }
                }
                if q.allowCustomAnswer != false {
                    TextField(L("직접 입력", "Custom answer"), text: Binding(get: {
                        guard case .text(let text) = edits[q.id] ?? q.initial,
                              !q.options.contains(where: { $0.wire == text }) else { return "" }
                        return text
                    }, set: { edits[q.id] = .text($0) }))
                    .textFieldStyle(.roundedBorder)
                }
            }
            if failed { Text(L("답변을 보낼 수 없어요. 다시 시도해 주세요.", "Couldn’t submit your answer. Try again.")).font(.caption) }
            Button(L("답변 보내기", "Submit answers")) { submit(answers) }
                .buttonStyle(.borderedProminent)
                .disabled(!item.questions.allSatisfy { q in
                    switch edits[q.id] ?? q.initial {
                    case .text(let value): !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || q.required == false
                    case .choices(let values): !values.isEmpty || q.required != true
                    }
                })
        }.padding().background(.thinMaterial, in: RoundedRectangle(cornerRadius: 14)).disabled(busy)
    }
}


#endif
