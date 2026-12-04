#if os(iOS)
import ArcaVoiceKit
import Foundation
import Network
import SwiftData
import SwiftUI
import UserNotifications

private enum RelayError: Error { case offline, signedOut }

private struct RelayMessage: Codable, Identifiable {
    let id: String
    let role: String
    var text: String
    var attachments: [RelayAttachment]?
    var changedFiles: PhoneChangedFiles?
    var workSteps: PhoneWorkSteps?
}

private struct RelayFrame: Codable {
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
              credential == ArcaCloudAccount.storedToken, registeredCredential != credential,
              var req = try? request("push", credential: credential) else { return }
        #if DEBUG
        let sandbox = true
        #else
        let sandbox = false
        #endif
        req.httpMethod = "PUT"
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["token": token, "sandbox": sandbox])
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        if (try? await data(req)) != nil, credential == lastCredential, token == pushToken { registeredCredential = credential }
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

    /// The Mac's main chat, if one is online and has a chat titled like the desktop's main chat.
    func macMainChat(timeout: TimeInterval = 3) async -> RelayDestination? {
        guard let host = (try? await hosts(timeout: timeout))?.sorted().first,
              let socket = try? connection(host: host) else { return nil }
        defer { socket.cancel(with: .goingAway, reason: nil) }
        let request = UUID().uuidString
        let deadline = Task {
            try await Task.sleep(for: .seconds(timeout))
            socket.cancel(with: .goingAway, reason: nil)
        }
        defer { deadline.cancel() }
        guard let bytes = try? JSONEncoder().encode(RelayFrame(type: "list", request: request, details: true)),
              (try? await socket.send(.string(String(decoding: bytes, as: UTF8.self)))) != nil,
              case .string(let raw)? = try? await socket.receive(),
              let frame = try? JSONDecoder().decode(RelayFrame.self, from: Data(raw.utf8)),
              frame.request == request,
              let main = frame.threads?.first(where: { PhoneLastSpot.isMacMainTitle($0.title) }) else { return nil }
        return RelayDestination(host: host, thread: main.id, account: nil, title: main.title)
    }

    private(set) var libraryScope: String?
    private let libraryPath = NWPathMonitor()
    private var libraryLoop: Task<Void, Never>?
    private var librarySocket: URLSessionWebSocketTask?

    func configureLibrary(_ container: ModelContainer) {
        libraryPath.pathUpdateHandler = { [weak self] path in
            Task { @MainActor in
                guard let self else { return }
                self.libraryLoop?.cancel()
                self.librarySocket?.cancel(with: .goingAway, reason: nil)
                guard path.status == .satisfied, path.usesInterfaceType(.wifi) else { return }
                self.libraryLoop = Task { @MainActor in
                    while !Task.isCancelled {
                        try? await self.syncLibraries(container.mainContext)
                        try? await Task.sleep(for: .seconds(30))
                    }
                }
            }
        }
        libraryPath.start(queue: DispatchQueue(label: "app.heyarca.library-wifi"))
    }

    private func syncLibraries(_ context: ModelContext) async throws {
        guard AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId,
              let credential = ArcaCloudAccount.storedToken else { return }
        func check() throws {
            try Task.checkCancellation()
            guard libraryPath.currentPath.usesInterfaceType(.wifi),
                  ArcaCloudAccount.storedToken == credential,
                  AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId else { throw RelayError.signedOut }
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
        for host in Set(hosts).sorted() {
            try check()
            let socket = try connection(host: host, libraryAccount: owner)
            libraryScope = owner + "." + host
            librarySocket = socket
            defer { if librarySocket === socket { libraryScope = nil }; socket.cancel(with: .goingAway, reason: nil) }
            func exchange(_ collection: String, _ body: [String:Any]) async throws -> [String:Any] {
                try await Self.exchange(socket, collection, body, check: check)
            }
            try? await MeetingLibrarySync.run(context: context, scope: owner + "." + host) { try await exchange("meetings", $0) }
            try check()
            try? await ChatLibrarySync.run(context: context) { try await exchange("chats", $0) }
        }
    }

}

struct PhoneRelayHosts: View {
    let hosts: [String]
    var body: some View {
        ForEach(hosts, id: \.self) { host in
            Button {
                PhoneRelay.shared.destination = RelayDestination(host: host, thread: nil, account: nil)
            } label: {
                Label(hosts.count == 1 ? L("내 Mac 대화", "Chats on my Mac") : "Mac · " + host.suffix(6), systemImage: "desktopcomputer")
                    .font(.headline).padding(.horizontal, 20).padding(.vertical, 8)
            }.buttonStyle(.plain)
        }
    }
}

private struct RelayAttachment: Codable, Identifiable {
    let id: String
    let type: String
    let name: String
}

private enum RelayAnswer: Codable, Equatable {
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

private struct RelayQuestion: Codable, Identifiable {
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

private struct RelayQuestionSet: Codable, Identifiable {
    let requestId: String
    let questions: [RelayQuestion]
    var id: String { requestId }
}

private struct PhoneQuestionCard: View {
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


struct PhoneRelayChat: View {
    let route: RelayDestination
    let sendOnIPhone: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var threads: [RelayThread] = []
    @State private var selected: RelayThread?
    @State private var messages: [RelayMessage] = []
    @State private var questions: [RelayQuestionSet] = []
    @State private var draft = ""
    @State private var streaming = false
    @State private var ready = false
    @State private var retrying = false
    @State private var stopped = false
    @State private var generation = 0
    @State private var socket: URLSessionWebSocketTask?
    @State private var activeRequest = ""
    @State private var answering: [String: String] = [:]
    @State private var failedAnswers = Set<String>()
    @State private var previews: [String: Data] = [:]
    @State private var fetching: [String: String] = [:]
    @State private var waiting: [String] = []
    @State private var failedFiles = Set<String>()
    @State private var ownerCredential: String?

    init(route: RelayDestination, sendOnIPhone: @escaping (String) -> Void = { _ in }) {
        self.route = route
        self.sendOnIPhone = sendOnIPhone
        _draft = State(initialValue: route.initialDraft)
        _selected = State(initialValue: route.thread.map { RelayThread(id: $0, title: route.title ?? L("Mac 대화", "Mac chat")) })
        _ownerCredential = State(initialValue: ArcaCloudAccount.storedToken)
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if stopped {
                    ContentUnavailableView {
                        Label(L("Mac에 연결할 수 없어요", "Mac unavailable"), systemImage: "desktopcomputer")
                    } actions: {
                        Button(L("다시 시도", "Try again")) { navigate(to: selected) }
                    }
                } else {
                    if !ready {
                        HStack {
                            ProgressView()
                            Text(retrying ? L("Mac에 다시 연결하는 중", "Reconnecting to Mac") : L("Mac에 연결하는 중", "Connecting to Mac"))
                        }.font(.footnote).padding(8)
                    }
                    if selected == nil { threadList } else { conversation }
                }
                if stopped || retrying || (ready && selected == nil && threads.isEmpty) {
                    Button(L("이 iPhone에서 대화", "Chat on this iPhone")) {
                        fallbackToIPhone()
                    }
                    .padding()
                }
            }
            .navigationTitle(selected?.title ?? L("내 Mac 대화", "Chats on my Mac"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(L("닫기", "Close")) { dismiss() } }
                if selected != nil {
                    ToolbarItem(placement: .primaryAction) {
                        Button(L("목록", "Threads")) { navigate(to: nil) }
                    }
                }
            }
        }
        .task(id: "\(generation)/\(phase == .active)") {
            if phase == .active { await connect() }
        }
        // Reopened on the next cold launch while the Mac is online (PhoneLastSpot).
        .onChange(of: selected?.id, initial: true) { _, id in
            PhoneLastSpot.update {
                $0.macHost = id == nil ? nil : route.host
                $0.macThread = id
                $0.macTitle = selected?.title
            }
        }
        .onChange(of: retrying || stopped) { _, disconnected in
            guard disconnected, !route.initialDraft.isEmpty, draft == route.initialDraft else { return }
            fallbackToIPhone()
        }
    }

    private func fallbackToIPhone() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft = ""
        dismiss()
        sendOnIPhone(text)
    }

    private var threadList: some View {
        List {
            ForEach(PhoneThreadSections.group(threads)) { section in
                Section(section.title ?? L("기타 대화", "Other chats")) {
                    ForEach(section.threads) { thread in
                        Button(thread.title) { navigate(to: thread) }.foregroundStyle(ArcaTheme.ink)
                    }
                }
            }
        }.overlay { if ready && threads.isEmpty { Text(L("Mac 대화가 없어요", "No Mac chats")).foregroundStyle(ArcaTheme.mute) } }
    }

    private var conversation: some View {
        VStack {
            if !messages.isEmpty { PhoneChatSourceChip(onIPhone: false) }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(messages) { message in
                        VStack(alignment: .leading) {
                            if !message.text.isEmpty { Text(message.text).textSelection(.enabled) }
                            ForEach(message.attachments ?? []) { file in
                                if file.type == "image" {
                                    if let bytes = previews[file.id], let image = UIImage(data: bytes) {
                                        Image(uiImage: image).resizable().scaledToFit()
                                            .frame(maxWidth: 220, maxHeight: 180).accessibilityLabel(file.name)
                                    } else {
                                        Button { failedFiles.remove(file.id); enqueue(file.id) } label: {
                                            Label(file.name, systemImage: failedFiles.contains(file.id) ? "arrow.clockwise" : "photo")
                                        }.task(id: ready) { if ready { enqueue(file.id) } }
                                    }
                                } else { Label(file.name, systemImage: "paperclip") }
                            }
                            if let changed = message.changedFiles, changed.count > 0 { PhoneChangedFilesRow(changed: changed) }
                            if let work = message.workSteps, work.count > 0 { PhoneWorkStepsRow(work: work) }
                            if message.role == "user" { PhoneReactionChip(reaction: .of(message.text)) }
                        }.padding(12).background(message.role == "user" ? ArcaTheme.surface : Color.clear, in: RoundedRectangle(cornerRadius: 14))
                    }
                    ForEach(questions) { item in
                        PhoneQuestionCard(item: item, busy: !ready || answering.values.contains(item.id), failed: failedAnswers.contains(item.id)) { values in
                            Task { await answer(item.id, values: values) }
                        }
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).padding()
            }
            HStack {
                TextField(L("메시지", "Message"), text: $draft, axis: .vertical)
                Button {
                    if ready { Task { await send() } }
                    else { fallbackToIPhone() }
                } label: { Image(systemName: "arrow.up.circle.fill") }
                    .accessibilityLabel(L("보내기", "Send"))
                    .disabled((!ready && !retrying) || streaming || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }.padding().background(ArcaTheme.surface)
        }
    }

    private func navigate(to thread: RelayThread?) {
        socket?.cancel(with: .goingAway, reason: nil)
        socket = nil
        if selected != nil { draft = "" }
        selected = thread
        messages = []; questions = []; previews = [:]
        ready = false; stopped = false; retrying = false
        generation += 1
    }

    private func write(_ frame: RelayFrame, to task: URLSessionWebSocketTask) async throws {
        guard ownerCredential != nil, ownerCredential == ArcaCloudAccount.storedToken, socket === task else { throw RelayError.signedOut }
        let bytes = try JSONEncoder().encode(frame)
        try await task.send(.string(String(decoding: bytes, as: UTF8.self)))
    }

    private func connect() async {
        var backoff = 2.0
        while !Task.isCancelled {
            guard ownerCredential != nil, ownerCredential == ArcaCloudAccount.storedToken else {
                threads = []; messages = []; questions = []; previews = [:]; draft = ""; stopped = true; dismiss(); return
            }
            let task: URLSessionWebSocketTask
            do { task = try PhoneRelay.shared.connection(host: route.host) }
            catch { stopped = true; return }
            socket = task
            ready = false; streaming = false
            fetching = [:]; waiting = []; failedFiles = []; answering = [:]; failedAnswers = []
            activeRequest = UUID().uuidString
            let started = ContinuousClock.now
            // The account object stops routing to a phone after five minutes,
            // including on an otherwise healthy, idle connection.
            let expiry = Task {
                try await Task.sleep(for: .seconds(285))
                task.cancel(with: .goingAway, reason: nil)
            }
            do {
                try await withTaskCancellationHandler {
                    try await write(RelayFrame(type: selected == nil ? "list" : "open", request: activeRequest, thread: selected?.id, details: true), to: task)
                    while !Task.isCancelled {
                        let received = try await task.receive()
                        try Task.checkCancellation()
                        guard socket === task else { return }
                        guard ownerCredential == ArcaCloudAccount.storedToken else { throw RelayError.signedOut }
                        guard case let .string(raw) = received else { throw RelayError.offline }
                        let frame = try JSONDecoder().decode(RelayFrame.self, from: Data(raw.utf8))
                        try handle(frame)
                    }
                } onCancel: { task.cancel(with: .goingAway, reason: nil) }
            } catch { /* Inspect the socket close reason below before retrying. */ }
            expiry.cancel()
            guard socket === task else { return }
            let denied = task.closeCode == .policyViolation && task.closeReason.map { String(decoding: $0, as: UTF8.self) } == "Device disconnected"
            let status = (task.response as? HTTPURLResponse)?.statusCode
            task.cancel(with: .goingAway, reason: nil)
            socket = nil; ready = false; streaming = false
            guard !Task.isCancelled else { return }
            if ownerCredential != ArcaCloudAccount.storedToken || denied || status == 401 || status == 403 || stopped {
                messages = []; questions = []; previews = [:]; threads = []; stopped = true; return
            }
            retrying = true
            if started.duration(to: .now) >= .seconds(30) { backoff = 2 }
            if await pause(backoff) { backoff = 2 } else { backoff = min(backoff * 2, 60) }
        }
    }

    /// Sleeps the jittered backoff, but wakes early when the network comes back.
    /// Returns true if it woke early so the caller can reset its backoff.
    private func pause(_ backoff: Double) async -> Bool {
        let delay = backoff * Double.random(in: 0.8...1.0)
        return await withTaskGroup(of: Bool.self) { group in
            group.addTask { try? await Task.sleep(for: .seconds(delay)); return false }
            group.addTask {
                let paths = AsyncStream<Bool> { continuation in
                    let monitor = NWPathMonitor()
                    monitor.pathUpdateHandler = { continuation.yield($0.status == .satisfied) }
                    continuation.onTermination = { _ in monitor.cancel() }
                    monitor.start(queue: DispatchQueue(label: "com.thezone.arca.relay.path"))
                }
                var path = NetworkReturn()
                for await satisfied in paths where path.update(satisfied: satisfied) { return true }
                return false
            }
            let woke = await group.next() ?? false
            group.cancelAll()
            return woke
        }
    }

    private func handle(_ frame: RelayFrame) throws {
        if let file = fetching.removeValue(forKey: frame.request) {
            if frame.type == "thumbnail", let encoded = frame.data, encoded.utf8.count <= 64 * 1024,
               let data = Data(base64Encoded: encoded) { previews[file] = data }
            else { failedFiles.insert(file) }
            pumpThumbnails()
            return
        }
        if let id = answering.removeValue(forKey: frame.request) {
            if frame.type == "answered" { questions.removeAll { $0.id == id } }
            else { failedAnswers.insert(id) }
            return
        }
        guard frame.request == activeRequest else { return }
        switch frame.type {
        case "threads": threads = frame.threads ?? []; ready = true
        case "snapshot":
            messages = frame.messages ?? []
            questions = frame.pendingQuestions ?? []
            streaming = frame.runInProgress == true
            ready = true
        case "questions": questions = frame.pendingQuestions ?? []
        case "reply", "delta":
            if let i = messages.firstIndex(where: { $0.id == frame.request }) {
                messages[i].text = (frame.type == "delta" ? messages[i].text : "") + (frame.text ?? "")
            } else { messages.append(RelayMessage(id: frame.request, role: "assistant", text: frame.text ?? "")) }
        case "done":
            streaming = false; ready = false
            // Reopen once to restore the authoritative snapshot and subscribe to future questions.
            activeRequest = UUID().uuidString
            if let socket, let selected {
                let frame = RelayFrame(type: "open", request: activeRequest, thread: selected.id, details: true)
                Task { await transmit(frame, socket: socket) }
            }
        case "error":
            if !streaming { stopped = true }
            throw RelayError.offline
        default: break
        }
    }

    private func transmit(_ frame: RelayFrame, socket task: URLSessionWebSocketTask) async {
        do { try await write(frame, to: task) }
        catch { task.cancel(with: .goingAway, reason: nil) }
    }

    private func enqueue(_ file: String) {
        guard ready, previews[file] == nil, !failedFiles.contains(file),
              !fetching.values.contains(file), !waiting.contains(file) else { return }
        waiting.append(file)
        pumpThumbnails()
    }

    private func pumpThumbnails() {
        guard let socket, let selected else { return }
        while fetching.count < 3 && !waiting.isEmpty {
            let file = waiting.removeFirst()
            let frame = RelayFrame(type: "thumbnail", request: UUID().uuidString, thread: selected.id, file: file)
            fetching[frame.request] = file
            Task { await transmit(frame, socket: socket) }
        }
    }

    private func answer(_ id: String, values: [String: RelayAnswer]) async {
        guard ready, let socket, let selected, !answering.values.contains(id) else { return }
        let frame = RelayFrame(type: "answer", request: UUID().uuidString, thread: selected.id, question: id, answers: values)
        answering[frame.request] = id
        failedAnswers.remove(id)
        await transmit(frame, socket: socket)
    }

    private func send() async {
        guard ready, let socket, let selected, !streaming, !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        let text = draft
        let frame = RelayFrame(type: "send", request: UUID().uuidString, thread: selected.id, text: text, details: true)
        activeRequest = frame.request; streaming = true; draft = ""
        messages.append(RelayMessage(id: "user-" + frame.request, role: "user", text: text))
        await transmit(frame, socket: socket)
    }
}
#endif
