#if os(iOS)
import ArcaVoiceKit
import Foundation
import SwiftUI
import UserNotifications

private enum RelayError: Error { case offline, signedOut }

struct RelayThread: Codable, Identifiable, Hashable {
    let id: String
    let title: String
}

struct RelayMessage: Codable, Identifiable {
    let id: String
    let role: String
    var text: String
}

private struct RelayFrame: Codable {
    let type: String
    let request: String
    var thread: String?
    var text: String?
    var threads: [RelayThread]?
    var messages: [RelayMessage]?
}

struct RelayDestination: Identifiable, Equatable {
    let host: String
    let thread: String?
    let account: String?
    let id = UUID()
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

    func hosts() async throws -> [String] {
        guard let credential = ArcaCloudAccount.storedToken else { throw RelayError.signedOut }
        let bytes = try await data(request("hosts", credential: credential))
        guard credential == ArcaCloudAccount.storedToken else { throw RelayError.signedOut }
        return try JSONDecoder().decode([String].self, from: bytes)
    }

    func connection(host: String) throws -> URLSessionWebSocketTask {
        guard let credential = ArcaCloudAccount.storedToken else { throw RelayError.signedOut }
        var req = try request("phone", credential: credential)
        guard var url = URLComponents(url: req.url!, resolvingAgainstBaseURL: false) else { throw RelayError.offline }
        url.scheme = "wss"
        url.queryItems = [URLQueryItem(name: "host", value: host)]
        req.url = url.url
        let task = URLSession.shared.webSocketTask(with: req)
        task.resume()
        return task
    }
}

struct PhoneRelayHosts: View {
    @State private var hosts: [String] = []
    var body: some View {
        ForEach(hosts, id: \.self) { host in
            Button {
                PhoneRelay.shared.destination = RelayDestination(host: host, thread: nil, account: nil)
            } label: {
                Label(hosts.count == 1 ? L("내 Mac 대화", "Chats on my Mac") : "Mac · " + host.suffix(6), systemImage: "desktopcomputer")
                    .font(.headline).padding(.horizontal, 20).padding(.vertical, 8)
            }.buttonStyle(.plain)
        }
        .task {
            while !Task.isCancelled {
                hosts = (try? await PhoneRelay.shared.hosts()) ?? []
                try? await Task.sleep(for: .seconds(30))
            }
        }
    }
}

struct PhoneRelayChat: View {
    let route: RelayDestination
    @Environment(\.dismiss) private var dismiss
    @State private var threads: [RelayThread] = []
    @State private var selected: RelayThread?
    @State private var messages: [RelayMessage] = []
    @State private var draft = ""
    @State private var streaming = false
    @State private var unavailable = false
    @State private var generation = 0
    @State private var socket: URLSessionWebSocketTask?
    @State private var activeRequest = ""

    var body: some View {
        NavigationStack {
            Group {
                if unavailable {
                    ContentUnavailableView {
                        Label(L("Mac에 연결할 수 없어요", "Mac unavailable"), systemImage: "desktopcomputer")
                    } actions: { Button(L("다시 시도", "Retry")) { generation += 1 } }
                } else if selected == nil {
                    List(threads) { thread in
                        Button(thread.title) { selected = thread }.foregroundStyle(ArcaTheme.ink)
                    }.overlay { if threads.isEmpty { Text(L("Mac 대화가 없어요", "No Mac chats")).foregroundStyle(ArcaTheme.mute) } }
                } else {
                    VStack {
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 12) {
                                ForEach(messages) { message in
                                    Text(message.text).textSelection(.enabled).padding(12)
                                        .background(message.role == "user" ? ArcaTheme.surface : Color.clear, in: RoundedRectangle(cornerRadius: 14))
                                }
                            }.frame(maxWidth: .infinity, alignment: .leading).padding()
                        }
                        HStack {
                            TextField(L("메시지", "Message"), text: $draft, axis: .vertical)
                            Button { Task { await send() } } label: { Image(systemName: "arrow.up.circle.fill") }
                                .accessibilityLabel(L("보내기", "Send"))
                                .disabled(socket == nil || streaming || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }.padding().background(ArcaTheme.surface)
                    }
                }
            }
            .navigationTitle(selected?.title ?? L("내 Mac 대화", "Chats on my Mac"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(L("닫기", "Close")) { dismiss() } }
                if selected != nil { ToolbarItem(placement: .primaryAction) { Button(L("목록", "Threads")) { selected = nil } } }
            }
        }
        .onAppear { if let id = route.thread { selected = RelayThread(id: id, title: L("Mac 대화", "Mac chat")) } }
        .task(id: "\(generation)/\(selected?.id ?? "")") { await connect() }
        .onDisappear { socket?.cancel(with: .goingAway, reason: nil) }
    }

    private func write(_ frame: RelayFrame, to task: URLSessionWebSocketTask) async throws {
        let bytes = try JSONEncoder().encode(frame)
        try await task.send(.string(String(decoding: bytes, as: UTF8.self)))
    }

    private func connect() async {
        socket?.cancel(with: .goingAway, reason: nil)
        unavailable = false; streaming = false; messages = []; threads = []
        let credential = ArcaCloudAccount.storedToken
        do {
            let task = try PhoneRelay.shared.connection(host: route.host)
            socket = task
            defer { task.cancel(with: .goingAway, reason: nil); if socket === task { socket = nil } }
            let request = UUID().uuidString
            activeRequest = request
            try await withTaskCancellationHandler {
                try await write(RelayFrame(type: selected == nil ? "list" : "open", request: request, thread: selected?.id), to: task)
                while !Task.isCancelled {
                    let received = try await task.receive()
                    guard case let .string(raw) = received, !Task.isCancelled, socket === task,
                          credential == ArcaCloudAccount.storedToken else { return }
                    let frame = try JSONDecoder().decode(RelayFrame.self, from: Data(raw.utf8))
                    guard frame.request == activeRequest else { continue }
                    switch frame.type {
                    case "threads": threads = frame.threads ?? []
                    case "snapshot": messages = frame.messages ?? []
                    case "reply":
                        if let i = messages.firstIndex(where: { $0.id == frame.request }) { messages[i].text = frame.text ?? "" }
                        else { messages.append(RelayMessage(id: frame.request, role: "assistant", text: frame.text ?? "")) }
                    case "delta":
                        if messages.last?.id == frame.request { messages[messages.count - 1].text += frame.text ?? "" }
                        else { messages.append(RelayMessage(id: frame.request, role: "assistant", text: frame.text ?? "")) }
                    case "done": streaming = false
                    case "error": throw RelayError.offline
                    default: continue
                    }
                }
            } onCancel: { task.cancel(with: .goingAway, reason: nil) }
        } catch { if !Task.isCancelled { unavailable = true; streaming = false } }
    }

    private func send() async {
        guard let socket, let selected, !streaming else { return }
        let request = UUID().uuidString
        activeRequest = request; streaming = true
        let text = draft
        do {
            try await write(RelayFrame(type: "send", request: request, thread: selected.id, text: text), to: socket)
            draft = ""
            messages.append(RelayMessage(id: "user-" + request, role: "user", text: text))
        } catch { streaming = false; unavailable = true }
    }
}
#endif
