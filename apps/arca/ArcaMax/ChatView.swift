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
          self?.runnerOnline = r.contains { now.timeIntervalSince(parseRelayDate($0.lastSeen) ?? .distantPast) < 60 }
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
  @FocusState private var focus: Bool
  @Environment(\.accessibilityReduceMotion) private var reduce
  private var spring: Animation { reduce ? .linear(duration: 0.01) : .spring(duration: 0.45, bounce: 0.12) }
  /// Changes whenever anything visible grows (new item, new worker step), to drive auto-scroll.
  private var tick: Int {
    m.timeline.items.reduce(m.pending.count) { n, it in if case let .worker(_, _, _, steps, done, _, _) = it { n + steps.count + (done ? 1 : 0) + 1 } else { n + 1 } }
  }
  private var thinking: Bool {
    if let last = m.timeline.items.last, case .user(_, _, true, _) = last, m.pending.isEmpty { return true }
    return false
  }
  private var empty: Bool { m.timeline.items.isEmpty && m.pending.isEmpty }

  var body: some View {
    ScrollViewReader { proxy in
      ScrollView {
        VStack(alignment: .leading, spacing: 22) {
          ForEach(Array(m.timeline.items.enumerated()), id: \.offset) { _, item in CardView(item: item).transition(.slideIn) }
          ForEach(m.pending, id: \.self) { CardView(item: .user(id: -1, text: $0, acked: false, project: nil)).transition(.slideIn) }
          if thinking { Shimmer(text: "생각 중").transition(.slideIn) }
          Color.clear.frame(height: 1).id("end")
        }
        .animation(spring, value: tick).animation(spring, value: thinking)
        .frame(maxWidth: 720).frame(maxWidth: .infinity)
        .padding(.horizontal, 24).padding(.top, 56).padding(.bottom, 12)
      }
      .scrollIndicators(.hidden).defaultScrollAnchor(.bottom)
      .overlay { if empty { EmptyState { m.draft = $0; m.send() }.transition(.opacity) } }
      .onChange(of: tick) {
        withAnimation(reduce ? nil : .smooth(duration: 0.4)) { proxy.scrollTo("end", anchor: .bottom) }
        // settle after the entrance spring has laid out the new row
        Task { try? await Task.sleep(for: .milliseconds(500)); proxy.scrollTo("end", anchor: .bottom) }
      }
      .task { try? await Task.sleep(for: .milliseconds(400)); proxy.scrollTo("end", anchor: .bottom) }
    }
    .background(MaxTheme.bg.ignoresSafeArea())
    .safeAreaInset(edge: .bottom, spacing: 0) { InputBar(m: m, focus: $focus).frame(maxWidth: 720).padding(.horizontal, 24).padding(.bottom, 18).frame(maxWidth: .infinity) }
    .overlay(alignment: .top) { TopBar(timeline: m.timeline, online: m.runnerOnline) }
    .ignoresSafeArea(edges: .top)
    .tint(MaxTheme.ember).foregroundStyle(MaxTheme.text)
    .onAppear { focus = true }
  }
}

struct EmptyState: View {
  let pick: (String) -> Void
  private let suggestions = ["반지 어디까지 했지?", "research 폴더 정리해줘", "오늘 결재할 것"]
  var body: some View {
    VStack(spacing: 28) {
      Text("무엇을 할까요?").font(MaxFont.body(30, .semibold)).foregroundStyle(MaxTheme.text)
      VStack(spacing: 10) {
        ForEach(suggestions, id: \.self) { s in SuggestionChip(text: s) { pick(s) } }
      }
    }.padding(.bottom, 60)
  }
}

struct SuggestionChip: View {
  let text: String; let action: () -> Void
  @State private var hover = false
  var body: some View {
    Button(action: action) {
      Text(text).font(MaxFont.body(14, .medium)).foregroundStyle(hover ? MaxTheme.text : MaxTheme.muted)
        .padding(.horizontal, 18).padding(.vertical, 10)
        .background(MaxTheme.surface, in: .capsule).overlay(Capsule().strokeBorder(hover ? MaxTheme.ember.opacity(0.45) : MaxTheme.hairline))
        .scaleEffect(hover ? 1.02 : 1)
    }.buttonStyle(.plain).onHover { h in withAnimation(.spring(duration: 0.25)) { hover = h } }
  }
}

struct InputBar: View {
  @Bindable var m: ChatModel
  var focus: FocusState<Bool>.Binding
  private var canSend: Bool { !m.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
  var body: some View {
    HStack(alignment: .bottom, spacing: 10) {
      TextField("Arca에게", text: $m.draft, axis: .vertical).textFieldStyle(.plain).font(MaxFont.body(15))
        .lineLimit(1...8).focused(focus).padding(.vertical, 6).padding(.leading, 6)
        // Return and ⌘Return send; ⇧Return falls through and inserts a newline.
        .onKeyPress(.return, phases: .down) { p in
          if p.modifiers.contains(.shift) { return .ignored }
          m.send(); return .handled
        }
      Button { m.send() } label: {
        Image(systemName: "arrow.up").font(.system(size: 14, weight: .bold)).foregroundStyle(canSend ? Color.black : MaxTheme.muted)
          .frame(width: 32, height: 32).background(canSend ? MaxTheme.ember : MaxTheme.hairline, in: .circle)
          .scaleEffect(canSend ? 1 : 0.88)
      }.buttonStyle(.plain).disabled(!canSend).keyboardShortcut(.return, modifiers: .command)
        .animation(.spring(duration: 0.3, bounce: 0.3), value: canSend)
    }
    .padding(.horizontal, 12).padding(.vertical, 8)
    .background(.regularMaterial, in: .rect(cornerRadius: 26))
    .background(MaxTheme.surface.opacity(0.88), in: .rect(cornerRadius: 26))
    .overlay(RoundedRectangle(cornerRadius: 26).strokeBorder(MaxTheme.hairline))
    .shadow(color: .black.opacity(0.18), radius: 18, y: 8)
    .animation(.smooth(duration: 0.2), value: m.draft.count > 60)
  }
}

struct TopBar: View {
  let timeline: Timeline; let online: Bool
  var body: some View {
    let workers = timeline.items.compactMap { if case let .worker(_, _, _, _, done, _, _) = $0 { done } else { nil } }
    ZStack {
      HStack(spacing: 6) {
        Text("실행 \(workers.filter { !$0 }.count) · 완료 \(workers.filter { $0 }.count)").font(.system(size: 12, weight: .medium).monospacedDigit())
      }.foregroundStyle(MaxTheme.muted).padding(.horizontal, 12).padding(.vertical, 5).background(.ultraThinMaterial, in: .capsule)
      HStack { Spacer()
        HStack(spacing: 6) { StatusDot(color: online ? MaxTheme.ok : MaxTheme.ember, pulsing: false)
          Text(online ? "연결됨" : "꺼짐").font(MaxFont.body(11)).foregroundStyle(MaxTheme.muted) }.help(online ? "기기 연결됨" : "기기 꺼짐")
      }.padding(.trailing, 18)
    }.frame(height: 52)
      .background(alignment: .top) { LinearGradient(stops: [.init(color: MaxTheme.bg, location: 0), .init(color: MaxTheme.bg, location: 0.6), .init(color: MaxTheme.bg.opacity(0), location: 1)], startPoint: .top, endPoint: .bottom).frame(height: 76).ignoresSafeArea() }
  }
}
