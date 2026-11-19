import SwiftUI
import ArcaMaxKit

@MainActor @Observable final class ChatModel {
  struct PendingMessage: Identifiable {
    enum Delivery { case sending, sent, failed }
    let id = UUID()
    let text: String
    let source: String?
    var delivery: Delivery = .sending
  }

  var timeline = Timeline(); var draft = ""; var runnerOnline = false
  private(set) var pending: [PendingMessage] = []
  var runnerLastSeen: Date?
  /// A short happy beat after an answer or a finished job lands (live events only, not history).
  var celebrating = false
  let listener = LiveListener()
  let client: RelayClient
  let relayURL: URL
  let hasToken: Bool
  init() {
    // Same device token the runner uses; stored once at pairing: security add-generic-password -s arca-max -a app -w <token>
    let token = (try? Keychain.read(service: "arca-max", account: "app")) ?? ""
    let env = ProcessInfo.processInfo.environment
    relayURL = URL(string: env["ARCA_MAX_RELAY"] ?? "https://arca-the-zone-bio.vercel.app")!
    hasToken = !token.isEmpty
    let client = RelayClient(base: relayURL, token: token)
    self.client = client
    // Dev aid: ARCA_MAX_FRESH=1 shows only what arrives after launch (empty-state screenshots, demos).
    let since = env["ARCA_MAX_FRESH"] == "1" ? Date.now : nil
    let launched = Date.now
    // deviation: Task bodies hop to MainActor explicitly via self (weak) so strict concurrency is satisfied
    Task { [weak self] in
      for await e in client.stream(after: 0) {
        guard let self else { return }
        let at = parseRelayDate(e.createdAt)
        if let since, (at ?? .distantPast) < since { continue }
        timeline.apply(e)
        if e.kind == "user_msg", let id = e.clientId.flatMap(UUID.init(uuidString:)) {
          pending.removeAll { $0.id == id }
        }
        if (e.kind == "agent_msg" || e.kind == "worker_done"), (at ?? .distantPast) > launched { celebrate() }
      }
    }
    Task { [weak self] in
      while !Task.isCancelled {
        if let r = try? await client.runners() {
          let seen = r.compactMap { parseRelayDate($0.lastSeen) }.max()
          self?.runnerLastSeen = seen
          self?.runnerOnline = seen.map { Date.now.timeIntervalSince($0) < 60 } ?? false
        }
        try? await Task.sleep(for: .seconds(15))
      }
    }
  }

  func send() {
    let text = draft.trimmingCharacters(in: .whitespacesAndNewlines); guard !text.isEmpty else { return }
    draft = ""; post(text, source: nil)
  }
  private func post(_ text: String, source: String?) {
    let message = PendingMessage(text: text, source: source)
    pending.append(message)
    deliver(message)
  }

  func retry(_ id: UUID) {
    guard let i = pending.firstIndex(where: { $0.id == id }), pending[i].delivery == .failed else { return }
    pending[i].delivery = .sending
    deliver(pending[i])
  }

  private func deliver(_ message: PendingMessage) {
    let client = self.client
    Task { [weak self] in
      let delivery: PendingMessage.Delivery
      do {
        _ = try await client.send(text: message.text, source: message.source, clientId: message.id)
        delivery = .sent
      } catch {
        delivery = .failed
      }
      guard let self, let i = pending.firstIndex(where: { $0.id == message.id }) else { return }
      pending[i].delivery = delivery
    }
  }

  /// Mic button: start, or stop and send the transcript.
  func toggleListening() {
    Task {
      switch listener.phase {
      case .off: await listener.start(held: false)
      case .listening where !listener.held: await finishVoice()
      default: break
      }
    }
  }
  @ObservationIgnored private var holdTask: Task<Void, Never>?
  func holdStart() {
    guard holdTask == nil, listener.phase == .off else { return }
    holdTask = Task { await listener.start(held: true) }
  }
  /// Waits for start to finish first, so a quick press can't leave the mic open.
  func holdEnd() {
    guard let task = holdTask else { return }
    Task {
      await task.value
      if listener.held { await finishVoice() }
      holdTask = nil
    }
  }
  private func finishVoice() async {
    let text = await listener.stop()
    if !text.isEmpty { post(text, source: "voice") }
  }

  private func celebrate() {
    celebrating = true
    Task { [weak self] in try? await Task.sleep(for: .seconds(3.5)); self?.celebrating = false }
  }

  var thinking: Bool {
    if let last = timeline.items.last, case .user(_, _, true, _) = last, pending.isEmpty { return true }
    return false
  }
  func mood(at now: Date) -> PetMood {
    if listener.active { return .listening }
    if celebrating { return .done }
    if thinking { return .thinking }
    if timeline.runningCount(at: now) > 0 { return .working }
    return .idle
  }
}

enum Tab: String, CaseIterable { case chat, projects, inbox, me
  var title: String { switch self { case .chat: "대화"; case .projects: "프로젝트"; case .inbox: "받은함"; case .me: "나" } }
  var icon: String { switch self { case .chat: "bubble.left.fill"; case .projects: "square.stack.3d.up.fill"; case .inbox: "tray.fill"; case .me: "person.fill" } }
}

struct RootView: View {
  @State private var m = ChatModel()
  @State private var tab: Tab = .chat
  @Environment(\.accessibilityReduceMotion) private var reduce
  private var empty: Bool { m.timeline.items.isEmpty && m.pending.isEmpty && !m.listener.active }

  var body: some View {
    ZStack(alignment: .bottom) {
      Group {
        switch tab {
        case .chat: ChatView(m: m)
        case .projects: ProjectsView(timeline: m.timeline)
        case .inbox: InboxView(timeline: m.timeline)
        case .me: MeView(m: m)
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .safeAreaInset(edge: .top, spacing: 0) {
        TimelineView(.periodic(from: .now, by: 15)) { tick in
          Header(mood: m.mood(at: tick.date), level: m.listener.level, online: m.runnerOnline, title: tab == .chat ? nil : tab.title, hidden: tab == .chat && empty)
        }
      }
      .safeAreaInset(edge: .bottom, spacing: 0) {
        VStack(spacing: 12) {
          if tab == .chat { InputBar(m: m) }
          TabBar(tab: $tab)
        }
        .frame(maxWidth: 640).padding(.horizontal, 20).padding(.bottom, 16).padding(.top, 8)
        .frame(maxWidth: .infinity)
        .background(alignment: .bottom) {
          LinearGradient(colors: [MaxTheme.bg.opacity(0), MaxTheme.bg, MaxTheme.bg], startPoint: .top, endPoint: .bottom).ignoresSafeArea()
        }
      }
    }
    .background(MaxTheme.bg.ignoresSafeArea())
    .ignoresSafeArea(edges: .top)
    .tint(MaxTheme.ember).foregroundStyle(MaxTheme.text)
    .animation(reduce ? nil : .spring(duration: 0.45, bounce: 0.15), value: tab)
    .animation(reduce ? nil : .spring(duration: 0.5, bounce: 0.2), value: empty)
  }
}

/// Header: the character top-center in a soft white disc, name pill overlapping its base.
struct Header: View {
  let mood: PetMood; let level: Double; let online: Bool; let title: String?; let hidden: Bool
  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      ZStack {
        if !hidden {
          VStack(spacing: -10) {
            ZStack {
              Circle().fill(MaxTheme.panel).overlay(Circle().strokeBorder(MaxTheme.hairline)).floatShadow()
              ArcaPet(size: 56, mood: mood, level: level).offset(y: 1)
            }.frame(width: 66, height: 66)
            Text("Arca").font(MaxFont.body(13, .semibold)).foregroundStyle(MaxTheme.text)
              .padding(.horizontal, 12).padding(.vertical, 4)
              .background(MaxTheme.panel, in: .capsule).overlay(Capsule().strokeBorder(MaxTheme.hairline)).floatShadow()
          }.transition(.scale(scale: 0.6).combined(with: .opacity))
        }
        HStack { Spacer(); DevicePill(online: online) }.padding(.trailing, 18).frame(maxHeight: .infinity, alignment: .top).padding(.top, 14)
      }.frame(height: 96).frame(maxWidth: .infinity)
      if let title {
        Text(title).font(MaxFont.body(26, .semibold)).padding(.horizontal, 24).frame(maxWidth: 640, alignment: .leading).frame(maxWidth: .infinity)
      }
    }
    .padding(.top, 30).padding(.bottom, 6)
    .background(alignment: .top) {
      LinearGradient(stops: [.init(color: MaxTheme.bg, location: 0), .init(color: MaxTheme.bg, location: 0.86), .init(color: MaxTheme.bg.opacity(0), location: 1)], startPoint: .top, endPoint: .bottom)
        .padding(.bottom, -18).ignoresSafeArea()
    }
  }
}

struct DevicePill: View {
  let online: Bool
  var body: some View {
    HStack(spacing: 6) {
      StatusDot(color: online ? MaxTheme.ok : MaxTheme.faint, pulsing: false)
      Text(online ? "Mac 연결됨" : "Mac 꺼짐").font(MaxFont.body(11, .medium)).foregroundStyle(MaxTheme.muted)
    }.padding(.leading, 4).padding(.trailing, 10).padding(.vertical, 4)
      .background(MaxTheme.panel, in: .capsule).overlay(Capsule().strokeBorder(MaxTheme.hairline))
      .help(online ? "실행 기기가 연결돼 있어요" : "실행 기기가 꺼져 있어요. 켜지면 이어서 해요.")
  }
}

struct ChatView: View {
  let m: ChatModel
  @Environment(\.accessibilityReduceMotion) private var reduce
  private var spring: Animation { reduce ? .linear(duration: 0.01) : .spring(duration: 0.45, bounce: 0.14) }
  /// Changes whenever anything visible grows (new item, new worker step, new words), to drive auto-scroll.
  private var tick: Int {
    m.timeline.items.reduce(m.pending.count + m.listener.segments.count + (m.listener.active ? 1 : 0)) { n, it in
      if case let .worker(_, _, _, steps, done, _, _) = it { n + steps.count + (done ? 1 : 0) + 1 } else { n + 1 }
    }
  }
  private var empty: Bool { m.timeline.items.isEmpty && m.pending.isEmpty && !m.listener.active }

  var body: some View {
    ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 12) {
          ForEach(Array(m.timeline.items.enumerated()), id: \.offset) { _, item in
            CardView(item: item, start: start(item), end: end(item)).transition(.slideIn)
          }
          ForEach(m.pending) { message in
            UserMessageCard(text: message.text, project: nil) {
              switch message.delivery {
              case .sending:
                Text("보내는 중").font(MaxFont.body(11)).foregroundStyle(MaxTheme.muted)
              case .sent:
                Text("보냄").font(MaxFont.body(11)).foregroundStyle(MaxTheme.muted)
              case .failed:
                Text("전송을 확인하지 못했어요").font(MaxFont.body(11)).foregroundStyle(MaxTheme.bad)
                Button("다시 시도") { m.retry(message.id) }.buttonStyle(.plain)
                  .font(MaxFont.body(11, .semibold)).foregroundStyle(MaxTheme.emberText)
              }
            }.transition(.slideIn)
          }
          if m.thinking { ThinkingBubble().transition(.slideIn) }
          if m.listener.active { ListeningCard(l: m.listener).transition(.slideIn) }
          Color.clear.frame(height: 1).id("end")
        }
        .animation(spring, value: tick).animation(spring, value: m.thinking)
        .frame(maxWidth: 640).frame(maxWidth: .infinity)
        .padding(.horizontal, 20).padding(.top, 8).padding(.bottom, 12)
      }
      .scrollIndicators(.hidden).defaultScrollAnchor(.bottom)
      .overlay { if empty { EmptyState(mood: m.mood(at: .now)) { m.draft = $0; m.send() }.transition(.opacity.combined(with: .scale(scale: 0.96))) } }
      .onChange(of: tick) {
        withAnimation(reduce ? nil : .smooth(duration: 0.4)) { proxy.scrollTo("end", anchor: .bottom) }
        // settle after the entrance spring has laid out the new row
        Task { try? await Task.sleep(for: .milliseconds(500)); proxy.scrollTo("end", anchor: .bottom) }
      }
      .task { try? await Task.sleep(for: .milliseconds(500)); proxy.scrollTo("end", anchor: .bottom) }
    }
  }
  private func start(_ it: Item) -> Date? { if case let .worker(id, _, _, _, _, _, _) = it { m.timeline.workerStart[id] } else { nil } }
  private func end(_ it: Item) -> Date? { if case let .worker(id, _, _, _, _, _, _) = it { m.timeline.workerEnd[id] } else { nil } }
}

struct EmptyState: View {
  let mood: PetMood
  let pick: (String) -> Void
  private let suggestions: [(String, String, String, Color)] = [
    ("circle.dashed", "반지 어디까지 했지?", "결정, 진행, 열린 결재를 근거와 함께 알려드려요.", Color(red: 1, green: 0.48, blue: 0.18)),
    ("folder.fill", "research 폴더 정리해줘", "워커가 맡아서 하고, 단계가 여기 실시간으로 떠요.", Color(red: 0.36, green: 0.55, blue: 0.98)),
    ("checkmark.seal.fill", "오늘 결재할 것", "기다리는 결정만 골라 번호로 드려요.", Color(red: 0.2, green: 0.7, blue: 0.45)),
  ]
  var body: some View {
    VStack(spacing: 0) {
      ArcaPet(size: 150, mood: mood)
        .background { Circle().fill(RadialGradient(colors: [MaxTheme.ember.opacity(0.16), MaxTheme.ember.opacity(0)], center: .center, startRadius: 10, endRadius: 130)).frame(width: 300, height: 300) }
      Text("Arca").font(MaxFont.body(13, .semibold)).padding(.horizontal, 12).padding(.vertical, 4)
        .background(MaxTheme.panel, in: .capsule).overlay(Capsule().strokeBorder(MaxTheme.hairline)).floatShadow().padding(.top, -6)
      Text("무엇을 맡길까요?").font(MaxFont.body(26, .semibold)).foregroundStyle(MaxTheme.text).padding(.top, 18)
      Text("적거나, 마이크를 누르고 말하세요.").font(MaxFont.body(14)).foregroundStyle(MaxTheme.muted).padding(.top, 6)
      VStack(spacing: 0) {
        ForEach(Array(suggestions.enumerated()), id: \.offset) { i, s in
          SuggestionRow(icon: s.0, title: s.1, detail: s.2, color: s.3) { pick(s.1) }
          if i < suggestions.count - 1 { Divider().overlay(MaxTheme.hairline).padding(.leading, 60) }
        }
      }.frame(maxWidth: 440).padding(.top, 28)
    }.padding(.horizontal, 24).padding(.bottom, 150)
  }
}

struct SuggestionRow: View {
  let icon: String; let title: String; let detail: String; let color: Color; let action: () -> Void
  @State private var hover = false
  var body: some View {
    Button(action: action) {
      HStack(alignment: .top, spacing: 14) {
        Image(systemName: icon).font(.system(size: 16, weight: .semibold)).foregroundStyle(color)
          .frame(width: 40, height: 40).background(color.opacity(0.13), in: .rect(cornerRadius: 12))
        VStack(alignment: .leading, spacing: 3) {
          Text(title).font(MaxFont.body(15, .semibold)).foregroundStyle(MaxTheme.text)
          Text(detail).font(MaxFont.body(13)).foregroundStyle(MaxTheme.muted).multilineTextAlignment(.leading)
        }
        Spacer(minLength: 0)
        Image(systemName: "arrow.up.right").font(.system(size: 11, weight: .bold)).foregroundStyle(MaxTheme.faint).opacity(hover ? 1 : 0).padding(.top, 4)
      }.padding(.vertical, 12).padding(.horizontal, 8).contentShape(.rect)
        .background(hover ? MaxTheme.card : .clear, in: .rect(cornerRadius: 14))
    }.buttonStyle(.plain).onHover { h in withAnimation(.spring(duration: 0.25)) { hover = h } }
  }
}

/// Chat input bar: + · field · mic · round black button (hold to talk; becomes send when there's text).
struct InputBar: View {
  @Bindable var m: ChatModel
  @FocusState private var focus: Bool
  @State private var holding = false
  @State private var hint = false
  private var canSend: Bool { !m.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
  private var listening: Bool { m.listener.active }
  var body: some View {
    HStack(alignment: .bottom, spacing: 6) {
      Button {} label: {
        Image(systemName: "plus").font(.system(size: 17, weight: .medium)).foregroundStyle(MaxTheme.text).frame(width: 36, height: 36)
      }.buttonStyle(.plain).help("파일 첨부 (곧 지원)")
      TextField("Arca에게", text: $m.draft, axis: .vertical).textFieldStyle(.plain).font(MaxFont.body(15))
        .lineLimit(1...8).focused($focus).padding(.vertical, 9)
        // Return and ⌘Return send; ⇧Return falls through and inserts a newline.
        .onKeyPress(.return, phases: .down) { p in
          if p.modifiers.contains(.shift) { return .ignored }
          m.send(); return .handled
        }
      Button { m.toggleListening() } label: {
        Image(systemName: listening && !m.listener.held ? "stop.fill" : "mic").font(.system(size: listening ? 13 : 16, weight: .medium))
          .foregroundStyle(listening && !m.listener.held ? .white : MaxTheme.text)
          .frame(width: 36, height: 36)
          .background(listening && !m.listener.held ? MaxTheme.ember : .clear, in: .circle)
      }.buttonStyle(.plain).help(listening ? "그만 듣고 보내기 (⌘⇧D)" : "듣기 시작 (⌘⇧D)")
        .keyboardShortcut("d", modifiers: [.command, .shift])
      if canSend {
        Button { m.send() } label: {
          Image(systemName: "arrow.up").font(.system(size: 15, weight: .bold)).foregroundStyle(MaxTheme.onInk)
            .frame(width: 36, height: 36).background(MaxTheme.ink, in: .circle)
        }.buttonStyle(.plain).keyboardShortcut(.return, modifiers: .command).transition(.scale.combined(with: .opacity))
      } else {
        TalkButton(holding: holding)
          .gesture(DragGesture(minimumDistance: 0)
            .onChanged { _ in if !holding { holding = true; m.holdStart() } }
            .onEnded { _ in holding = false; m.holdEnd() })
          .simultaneousGesture(TapGesture().onEnded { flashHint() })
          .help("누르고 있는 동안 말하기")
          .transition(.scale.combined(with: .opacity))
      }
    }
    .padding(.leading, 8).padding(.trailing, 8).padding(.vertical, 7)
    .background(MaxTheme.panel, in: .rect(cornerRadius: 27))
    .overlay(RoundedRectangle(cornerRadius: 27).strokeBorder(MaxTheme.hairline))
    .floatShadow(true)
    .overlay(alignment: .topTrailing) {
      if hint { Text("누르고 있는 동안 말해요").font(MaxFont.body(12, .medium)).foregroundStyle(MaxTheme.onInk)
        .padding(.horizontal, 10).padding(.vertical, 6).background(MaxTheme.ink, in: .capsule).offset(y: -38).transition(.opacity.combined(with: .offset(y: 6))) }
    }
    .overlay(alignment: .top) {
      if let e = m.listener.error { Text(e).font(MaxFont.body(12)).foregroundStyle(MaxTheme.bad).offset(y: -24) }
    }
    .animation(.spring(duration: 0.3, bounce: 0.3), value: canSend)
    .animation(.spring(duration: 0.3), value: hint)
    .onAppear { focus = true }
  }
  private func flashHint() {
    hint = true
    Task { try? await Task.sleep(for: .seconds(1.6)); hint = false }
  }
}

struct TalkButton: View {
  let holding: Bool
  @Environment(\.accessibilityReduceMotion) private var reduce
  var body: some View {
    ZStack {
      if holding && !reduce { Circle().fill(MaxTheme.ember.opacity(0.25)).frame(width: 52, height: 52).transition(.scale) }
      Image(systemName: "waveform").font(.system(size: 15, weight: .bold)).foregroundStyle(holding ? .white : MaxTheme.onInk)
        .symbolEffect(.variableColor.iterative, isActive: holding && !reduce)
        .frame(width: 36, height: 36).background(holding ? MaxTheme.ember : MaxTheme.ink, in: .circle)
        .scaleEffect(holding ? 1.12 : 1)
    }.frame(width: 36, height: 36).contentShape(.circle)
      .animation(.spring(duration: 0.3, bounce: 0.4), value: holding)
  }
}

/// Floating pill tab bar; the selected tab grows a label.
struct TabBar: View {
  @Binding var tab: Tab
  @Namespace private var ns
  var body: some View {
    HStack(spacing: 4) {
      ForEach(Tab.allCases, id: \.self) { t in
        Button { tab = t } label: {
          HStack(spacing: 6) {
            Image(systemName: t.icon).font(.system(size: 15, weight: .semibold))
            if tab == t { Text(t.title).font(MaxFont.body(13, .semibold)).fixedSize() }
          }
          .foregroundStyle(tab == t ? MaxTheme.text : MaxTheme.muted)
          .padding(.horizontal, 16).frame(height: 40)
          .background { if tab == t { Capsule().fill(MaxTheme.card).matchedGeometryEffect(id: "sel", in: ns) } }
          .contentShape(.capsule)
        }.buttonStyle(.plain).help(t.title)
      }
    }
    .padding(5)
    .background(MaxTheme.panel, in: .capsule)
    .overlay(Capsule().strokeBorder(MaxTheme.hairline))
    .floatShadow()
  }
}
