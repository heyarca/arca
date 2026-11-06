import SwiftUI
import ArcaMaxKit

@MainActor @Observable final class ChatModel {
  var timeline = Timeline(); var draft = ""; var pending: [String] = []; var runnerOnline = false
  let client: RelayClient
  init() {
    // Same device token the runner uses; stored once at pairing: security add-generic-password -s arca-max -a app -w <token>
    let token = (try? Keychain.read(service: "arca-max", account: "app")) ?? ""
    let client = RelayClient(base: URL(string: ProcessInfo.processInfo.environment["ARCA_MAX_RELAY"] ?? "https://arca-the-zone-bio.vercel.app")!, token: token)
    self.client = client
    // deviation: Task bodies hop to MainActor explicitly via self (weak) so strict concurrency is satisfied
    Task { [weak self] in
      for await e in client.stream(after: 0) {
        guard let self else { return }
        timeline.apply(e)
        if e.kind == "user_msg", let i = pending.firstIndex(of: e.payload["text"]?.string ?? "") { pending.remove(at: i) }
      }
    }
    Task { [weak self] in
      while !Task.isCancelled {
        if let r = try? await client.runners() {
          let now = Date()
          self?.runnerOnline = r.contains { now.timeIntervalSince(ISO8601DateFormatter().date(from: $0.lastSeen) ?? .distantPast) < 60 }
        }
        try? await Task.sleep(for: .seconds(15))
      }
    }
  }
  func send() {
    let text = draft.trimmingCharacters(in: .whitespacesAndNewlines); guard !text.isEmpty else { return }
    draft = ""; pending.append(text)   // shows instantly (spec N1), confirmed when the relay echoes it
    let client = self.client
    Task { _ = try? await client.send(text: text) }
  }
}

struct ChatView: View {
  @State private var m = ChatModel()
  var body: some View {
    VStack(spacing: 0) {
      StatusBar(timeline: m.timeline, online: m.runnerOnline)
      Divider()
      ScrollViewReader { proxy in
        ScrollView { LazyVStack(alignment: .leading, spacing: 10) {
          if m.timeline.items.isEmpty && m.pending.isEmpty {
            Text("Arca에게 무엇이든 말해 보세요").font(.system(size: 14)).foregroundStyle(.secondary)
              .frame(maxWidth: .infinity).padding(.top, 120)
          }
          ForEach(Array(m.timeline.items.enumerated()), id: \.offset) { _, item in CardView(item: item) }
          ForEach(m.pending, id: \.self) { CardView(item: .user(id: -1, text: $0, acked: false, project: nil)) }
          Color.clear.frame(height: 1).id("end")
        }.padding(16) }
        .onChange(of: m.timeline.items.count) { proxy.scrollTo("end") }
      }
      Divider()
      HStack {
        TextField("Arca에게", text: $m.draft, axis: .vertical).textFieldStyle(.plain).onSubmit { m.send() }
        Button("보내기") { m.send() }.keyboardShortcut(.return).tint(MaxTheme.ember)
      }.padding(12)
    }
    .tint(MaxTheme.ember)
  }
}

struct StatusBar: View {
  let timeline: Timeline; let online: Bool
  var body: some View {
    let workers = timeline.items.compactMap { if case let .worker(_, _, _, _, done, _, _) = $0 { done } else { nil } }
    HStack {
      Text("실행 \(workers.filter { !$0 }.count) · 완료 \(workers.filter { $0 }.count)").font(.system(size: 12).monospacedDigit())
      Spacer()
      Text(online ? "기기 연결됨" : "기기 꺼짐").font(.system(size: 12)).foregroundStyle(online ? Color.secondary : MaxTheme.ember)
    }.padding(.horizontal, 16).padding(.vertical, 8)
  }
}
