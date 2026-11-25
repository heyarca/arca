#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct DashboardView: View {
    let agent: NotchAgent
    @Environment(\.modelContext) private var context
    @State private var relay = RelaySync.shared
    @State private var vitals = VitalsEngine.shared
    @State private var ops = AmbientOps.shared
    @State private var usageSnapshot = GatewayUsage.Snapshot.loading
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "korean"

    var body: some View {
        NotchDashboardLayout {
            topBar
        } chat: {
            VStack(spacing: 10) {
                NotchBriefingCard(briefing: ops.briefing, isBriefing: ops.isBriefing,
                                  error: ops.lastError) {
                    Task { await ops.generateBriefing(context: context) }
                }
                ChatLogColumn(agent: agent)
            }
        } needsYou: {
            TodoColumn()
        } footer: {
            HStack(spacing: 8) {
                GatewayUsageMeter(snapshot: usageSnapshot)
                Spacer(minLength: 8)
                if usageSnapshot != .offline { syncHealth }
            }
        }
        .task {
            while !Task.isCancelled {
                usageSnapshot = await GatewayUsage.load()
                try? await Task.sleep(for: .seconds(60))
            }
        }
        .onDisappear { agent.dashboardSourceDisappeared() }
    }

    private var topBar: some View {
        NotchDashboardHeader(score: vitals.ringScore, isLive: vitals.ringIsLive,
                             vitalsTooltip: vitalsTooltip,
                             onRecord: { AppServices.shared.startRecording() },
                             onOpen: { agent.openApp() })
    }

    private var vitalsTooltip: String {
        guard vitals.ringScore != nil else {
            return L("아이폰 Arca에서 건강 데이터를 허용하면 여기에 컨디션이 보여요.",
                     "Allow Health access in Arca on your iPhone to see your condition here.")
        }
        var line = vitals.ringLabel
        if let next = vitals.nextFocusWindow() {
            line += L(" · 다음 골든타임 \(next.label)", " · Next focus window \(next.label)")
        }
        return line
    }

    @ViewBuilder private var syncHealth: some View {
        if let error = relay.lastError {
            Label(L("동기화하지 못했어요. \(error)", "Couldn't sync. \(error)"),
                  systemImage: "exclamationmark.arrow.triangle.2.circlepath")
                .arcaTypography(size: 12, lineHeight: 16)
                .foregroundStyle(ArcaTheme.o1)
                .lineLimit(1).frame(maxWidth: 260, alignment: .trailing)
                .help(error)
        } else if let at = relay.lastSyncAt {
            Label {
                Text("\(L("동기화", "Synced")) \(at, style: .relative)\(L(" 전", " ago"))")
            } icon: {
                Image(systemName: "arrow.triangle.2.circlepath")
            }
            .arcaTypography(size: 12, lineHeight: 16)
            .foregroundStyle(ArcaTheme.mute)
        }
    }
}

struct NotchDashboardHeader: View {
    let score: Int?
    let isLive: Bool
    let vitalsTooltip: String
    var onRecord: () -> Void
    var onOpen: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            ArcaPetAvatar(size: 26).frame(width: 26, height: 26)
            Text("Arca").arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
            focusPill
            Spacer()
            Button(action: onRecord) {
                HStack(spacing: 6) {
                    Image(systemName: "mic").accessibilityHidden(true)
                    Text(L("녹음", "Record"))
                }
                    .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                    .padding(.leading, 11).padding(.trailing, 13).frame(height: 30)
                    .background(ArcaTheme.ember, in: Capsule())
                    .foregroundStyle(.white)
            }
            .buttonStyle(.arcaPress)
            .help(L("녹음하기. 말하는 사람별로 바로 받아써요", "Record. Transcribes live, by speaker"))
            Button(action: onOpen) {
                Image(systemName: "macwindow")
                    .font(.system(size: 13, weight: .semibold))
                    .frame(width: 30, height: 30)
                    .background(ArcaTheme.surface, in: Circle())
            }
            .buttonStyle(.arcaPress)
            .help(L("Arca 앱 열기", "Open the Arca app"))
        }
    }

    private var focusPill: some View {
        HStack(spacing: 6) {
            FocusRing(score: score, isLive: isLive,
                      lineWidth: 3, trackOpacity: 0.16, palette: .notch)
                .frame(width: 15, height: 15)
                .frame(width: 18, height: 18)
            Text(score.map(String.init) ?? "—")
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .foregroundStyle(score == nil ? ArcaTheme.mute : ArcaTheme.ink)
        }
        .padding(.leading, 8).padding(.trailing, 10).frame(height: 30)
        .background(ArcaTheme.surface, in: Capsule())
        .help(vitalsTooltip)
    }

}

struct NotchDashboardLayout<TopBar: View, Chat: View, NeedsYou: View, Footer: View>: View {
    @ViewBuilder var topBar: () -> TopBar
    @ViewBuilder var chat: () -> Chat
    @ViewBuilder var needsYou: () -> NeedsYou
    @ViewBuilder var footer: () -> Footer

    var body: some View {
        VStack(spacing: 10) {
            topBar().frame(height: 44)
            HStack(alignment: .top, spacing: 16) {
                chat().frame(maxWidth: .infinity, maxHeight: .infinity)
                needsYou().frame(width: 342).frame(maxHeight: .infinity)
            }
            .frame(maxHeight: .infinity)
            footer().frame(height: 26)
        }
        .padding(.horizontal, 18).padding(.bottom, 14)
        .foregroundStyle(ArcaTheme.ink)
        .environment(\.colorScheme, .dark)
    }
}

struct NotchBriefingCard: View {
    let briefing: AmbientOps.Briefing?
    let isBriefing: Bool
    let error: String?
    var generate: () -> Void
    @State private var showDetails = false
    @State private var showMenu = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                ArcaPet(size: 22, mood: isBriefing ? .thinking : .idle, animated: isBriefing)
                    .frame(width: 22, height: 22)
                Button { showMenu = true } label: {
                    Text(L("오늘", "Today"))
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .help(L("브리핑 생성 및 전체 보기", "Generate or read the full briefing"))
                .notchDashboardPresentation(isPresented: showMenu)
                .popover(isPresented: $showMenu) {
                    NotchBriefingMenu(hasBriefing: briefing != nil, isBriefing: isBriefing, generate: {
                        showMenu = false
                        generate()
                    }, showFull: {
                        showMenu = false
                        showDetails = true
                    })
                }
                Spacer()
                if let generated = briefing?.generatedAt {
                    Text(generated, style: .time)
                        .arcaTypography(size: 12, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute)
                }
            }
            .notchDashboardPresentation(isPresented: showDetails)
            .popover(isPresented: $showDetails) {
                NotchBriefingDetails(briefing: briefing, emptyMessage: emptyMessage, error: error)
            }
            if isBriefing {
                Text(L("하루를 정리하는 중이에요", "Reading your day"))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            } else if let briefing {
                HStack(alignment: .top, spacing: 14) {
                    section(L("할 일", "Do"), items: briefing.today, tint: ArcaTheme.o1)
                    section(L("부탁할 일", "Ask"), items: briefing.asks, tint: ArcaTheme.link)
                    section(L("끝난 일", "Done"), items: briefing.done, tint: ArcaTheme.live)
                }
            } else {
                Button(action: generate) {
                    Text(emptyMessage).arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.dim).multilineTextAlignment(.leading)
                }.buttonStyle(.plain).arcaInteractiveCursor()
            }
            if let error {
                Text(error).arcaTypography(size: 12, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.o1).lineLimit(2).help(error)
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
    }

    private var emptyMessage: String {
        L("누르면 캘린더, 남은 할 일, 오늘 녹음으로 하루를 정리해요.",
          "Tap to lay out your day from your calendar, open to-dos and today's recordings.")
    }

    private func section(_ title: String, items: [String], tint: Color, full: Bool = false) -> some View {
        NotchBriefingSection(title: title, items: items, tint: tint, full: full)
    }
}

struct NotchBriefingMenu: View {
    let hasBriefing: Bool
    let isBriefing: Bool
    var generate: () -> Void
    var showFull: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            row(hasBriefing ? L("다시 정리하기", "Refresh") : L("하루 정리하기", "Brief me"),
                symbol: "arrow.clockwise", action: generate)
                .disabled(isBriefing)
            row(L("전체 브리핑 보기", "Show full briefing"), symbol: "text.alignleft", action: showFull)
        }
        .padding(8)
        .frame(minWidth: 240, alignment: .leading)
        .foregroundStyle(ArcaTheme.ink).environment(\.colorScheme, .dark)
    }

    private func row(_ title: String, symbol: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            NotchBriefingMenuLabel(title: title, symbol: symbol)
        }
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
    }
}

private struct NotchBriefingMenuLabel: View {
    let title: String
    let symbol: String
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: symbol)
                .font(.system(size: 14, weight: .medium))
                .frame(width: 18)
                .accessibilityHidden(true)
            Text(title).arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .lineLimit(1)
            Spacer(minLength: 0)
        }
        .foregroundStyle(isEnabled ? ArcaTheme.ink : ArcaTheme.mute)
        .padding(.horizontal, 10)
        .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
        .contentShape(Rectangle())
    }
}

struct NotchBriefingDetails: View {
    let briefing: AmbientOps.Briefing?
    let emptyMessage: String
    let error: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                if let briefing {
                    NotchBriefingSection(title: L("할 일", "Do"), items: briefing.today, tint: ArcaTheme.o1, full: true)
                    NotchBriefingSection(title: L("부탁할 일", "Ask"), items: briefing.asks, tint: ArcaTheme.link, full: true)
                    NotchBriefingSection(title: L("끝난 일", "Done"), items: briefing.done, tint: ArcaTheme.live, full: true)
                } else {
                    Text(emptyMessage)
                        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                        .foregroundStyle(ArcaTheme.dim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let error {
                    Text(error)
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.o1)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(18)
        }
        .frame(width: 480, height: 340)
        .foregroundStyle(ArcaTheme.ink).environment(\.colorScheme, .dark)
    }
}

struct NotchBriefingSection: View {
    let title: String
    let items: [String]
    let tint: Color
    var full = false

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).arcaTypography(size: 12, lineHeight: 16, weight: .semibold).foregroundStyle(tint)
                .frame(height: full ? nil : 16, alignment: .leading)
            ForEach(Array((full ? items : Array(items.prefix(2))).enumerated()), id: \.offset) { _, item in
                Group {
                    if full {
                        HStack(alignment: .firstTextBaseline, spacing: 6) {
                            if needsBullet(item) { Text("•") }
                            MarkdownText(item, font: ArcaFont.font(13), tint: ArcaTheme.link)
                        }
                    } else {
                        (Text(needsBullet(item) ? "•  " : "")
                         + Text(MarkdownInlineText.attributed(item, tint: ArcaTheme.link))).lineLimit(1)
                    }
                }
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.dim)
                .frame(height: full ? nil : 18, alignment: .leading).help(item)
            }
        }.frame(maxWidth: .infinity, alignment: .topLeading)
    }

    private func needsBullet(_ item: String) -> Bool {
        switch MarkdownBlockParser.parse(item).first {
        case .bullets, .numbered, .structuredList: false
        default: true
        }
    }
}

// MARK: - Gateway usage meter

/// What the local gateway is pooling, one chip per provider. The full list —
/// every pooled account, its windows and whether it needs a fresh login —
/// is in the hover tooltip and the click-through popover.
struct GatewayUsageMeter: View {
    let snapshot: GatewayUsage.Snapshot
    var now: Date = .now
    @State private var detail: GatewayUsage.Provider?

    var body: some View {
        HStack(spacing: 8) {
            if let statusText = snapshot.statusText {
                let isOnline = if case .accounts = snapshot { true } else { false }
                let pill = GatewayUsageStatusPill(text: statusText, tint: isOnline ? ArcaTheme.live : ArcaTheme.mute)
                if snapshot == .offline {
                    pill.help(L("127.0.0.1:8787 게이트웨이가 응답하지 않아요. 60초마다 다시 확인해요.",
                                "The gateway at 127.0.0.1:8787 isn't answering. Checking again every 60 s."))
                } else {
                    pill
                }
            } else if case .accounts(let accounts, let updatedAt) = snapshot {
                ForEach(GatewayUsage.Provider.allCases, id: \.self) { provider in
                    let pooled = accounts.filter { $0.provider == provider }
                    if !pooled.isEmpty {
                        Button { detail = provider } label: {
                            GatewayUsagePill(provider: provider, accounts: pooled, now: now)
                        }
                        .buttonStyle(.plain)
                        .arcaInteractiveCursor()
                        .help(tooltip(pooled))
                        .onDisappear { if detail == provider { detail = nil } }
                        .notchDashboardPresentation(isPresented: detail == provider)
                        .popover(isPresented: Binding(get: { detail == provider },
                                                      set: { if !$0, detail == provider { detail = nil } })) {
                            GatewayUsageDetails(provider: provider, accounts: pooled,
                                                updatedAt: updatedAt, now: now)
                        }
                    }
                }
            }
        }
    }

    private func tooltip(_ accounts: [GatewayUsage.Account]) -> String {
        accounts.map { account in
            var line = "\(account.label) · \(GatewayUsage.usageLine(account))"
            if account.needsReauth { line += L(" · 재로그인 필요", " · Sign in again") }
            if account.refreshFailed { line += L(" · 사용량 업데이트 실패", " · Usage refresh failed") }
            return line
        }.joined(separator: "\n")
    }
}

private struct GatewayUsageStatusPill: View {
    let text: String
    let tint: Color

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(tint).frame(width: 6, height: 6)
            Text(text).arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .foregroundStyle(ArcaTheme.mute)
        }
        .lineLimit(1).padding(.horizontal, 10).frame(height: 26)
        .background(ArcaTheme.surface, in: Capsule())
    }
}

/// The account with the most headroom stands in for its provider. A red dot
/// means at least one pooled account needs to sign in again.
private struct GatewayUsagePill: View {
    let provider: GatewayUsage.Provider
    let accounts: [GatewayUsage.Account]
    let now: Date

    private var best: GatewayUsage.Account? { GatewayUsage.roomiest(accounts) }

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(provider == .openai ? ArcaTheme.live : ArcaTheme.ember).frame(width: 6, height: 6)
            Text(provider.name).arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
            if let best {
                Group {
                    Text(GatewayUsage.shortLabel(best.label))
                    Text(GatewayUsage.usageLine(best))
                    if let left = GatewayUsage.remaining(until: best.sevenDay?.reset ?? best.fiveHour?.reset, now: now) {
                        Text(left)
                    }
                }
                .arcaTypography(size: 12, lineHeight: 16)
                .foregroundStyle(best.isDimmed ? ArcaTheme.mute : ArcaTheme.dim)
            }
            if accounts.count > 1 {
                Text(L("\(accounts.count)개", "\(accounts.count)"))
                    .arcaTypography(size: 11, lineHeight: 14, weight: .semibold)
                    .foregroundStyle(ArcaTheme.dim)
                    .padding(.horizontal, 6).frame(height: 18)
                    .background(ArcaTheme.surface3, in: Capsule())
            }
            if accounts.contains(where: \.needsReauth) {
                Circle().fill(Color.red).frame(width: 6, height: 6)
                    .accessibilityLabel(L("재로그인 필요", "Sign in again"))
            }
        }
        .lineLimit(1).padding(.leading, 10).padding(.trailing, 8).frame(height: 26)
        .background(ArcaTheme.surface, in: Capsule())
    }
}

struct GatewayUsageDetails: View {
    let provider: GatewayUsage.Provider
    let accounts: [GatewayUsage.Account]
    let updatedAt: Date
    let now: Date

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text(L("\(provider.name) 풀", "\(provider.name) pool"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                Spacer()
                Text(L("\(time) 업데이트", "Updated \(time)"))
                    .arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
            }
            ForEach(Array(accounts.enumerated()), id: \.element.id) { index, account in
                row(account, order: index + 1)
            }
        }
        .padding(16)
        .frame(width: 340, alignment: .leading)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 16))
    }

    private var time: String {
        updatedAt.formatted(Date.FormatStyle(date: .omitted, time: .shortened)
            .locale(ArcaLanguageResolver.formatterLocale))
    }

    private func row(_ account: GatewayUsage.Account, order: Int) -> some View {
        let isSecondary = account.isDimmed && !account.needsReauth
        return VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Text("\(order)").arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                    .foregroundStyle(ArcaTheme.mute).frame(width: 14, alignment: .leading)
                Text(account.label).arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                    .foregroundStyle(isSecondary ? ArcaTheme.dim : ArcaTheme.ink)
                if account.needsReauth {
                    Circle().fill(Color.red).frame(width: 6, height: 6)
                    Text(L("재로그인 필요", "Sign in again"))
                        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold).foregroundStyle(ArcaTheme.o1)
                }
                Spacer(minLength: 0)
                Text(freshness(account.freshness))
                    .arcaTypography(size: 11, lineHeight: 14)
                    .foregroundStyle(account.freshness == .stale ? ArcaTheme.o1 : ArcaTheme.mute)
            }
            Group {
                Text([GatewayUsage.usageLine(account), GatewayUsage.resetLine(account, now: now)]
                    .compactMap { $0 }.joined(separator: " · "))
                if account.refreshFailed {
                    Text(L("사용량 업데이트 실패", "Usage refresh failed")).foregroundStyle(ArcaTheme.o1)
                }
            }
            .arcaTypography(size: 12, lineHeight: 16)
            .foregroundStyle(isSecondary ? ArcaTheme.mute : ArcaTheme.dim)
            .padding(.leading, 20)
        }
    }

    private func freshness(_ value: GatewayUsage.Freshness) -> String {
        switch value {
        case .fresh: L("최신", "Fresh")
        case .stale: L("오래됨", "Stale")
        case .unknown: L("모름", "Unknown")
        case .missing: L("기록 없음", "No data")
        }
    }
}

// MARK: - Chat column

private struct ChatLogColumn: View {
    let agent: NotchAgent
    @Query(sort: \ChatLogEntry.createdAt, order: .forward) private var log: [ChatLogEntry]

    var body: some View {
        VStack(spacing: 10) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        ForEach(log.suffix(40)) { entry in
                            NotchLogRow(text: entry.text, isUser: entry.roleRaw == "user",
                                        rendersMarkdown: entry.isSentChatTurn)
                                .id(entry.persistentModelID)
                        }
                    }.frame(maxWidth: .infinity)
                }
                .onAppear {
                    if let last = log.last { proxy.scrollTo(last.persistentModelID, anchor: .bottom) }
                }
                .overlay {
                    if log.isEmpty {
                        Text(L("스크린샷을 노치에 끌어다 놓으면\n여기서 대화가 시작돼요.",
                               "Drop a screenshot on the notch\nto start a chat here."))
                            .arcaTypography(size: 13, lineHeight: 18)
                            .multilineTextAlignment(.center).foregroundStyle(ArcaTheme.mute)
                    }
                }
            }
            NotchChatComposer(startChat: { agent.startBlankChat() },
                              startRecording: { AppServices.shared.startRecording() })
        }
    }
}

extension ChatLogEntry {
    /// Share sheets log the shared evidence and analysis diagnostics, watch talk logs spoken
    /// turns, and legacy rows have no known origin; those stay literal.
    var isSentChatTurn: Bool {
        !conversationId.hasPrefix("share-") && !conversationId.hasPrefix("watch-") && conversationId != "legacy"
    }
}

struct NotchLogRow: View {
    let text: String
    let isUser: Bool
    var rendersMarkdown = true

    @ViewBuilder private var messageBody: some View {
        if rendersMarkdown { markdownBody } else { Text(text) }
    }

    @ViewBuilder private var markdownBody: some View {
        let blocks = MarkdownBlockParser.parse(text)
        let tint = isUser ? ArcaTheme.userInk : ArcaTheme.link
        if blocks.count == 1, case .paragraph(let paragraph) = blocks[0] {
            Text(MarkdownInlineText.styled(MarkdownInlineParser.parse(paragraph), tint: tint))
        } else {
            MarkdownText(text, font: ArcaFont.font(16), tint: tint,
                         secondaryColor: isUser ? ArcaTheme.userInk : ArcaTheme.dim)
        }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            if isUser { Spacer(minLength: 30) }
            ArcaTextBubble(isUser: isUser) {
                messageBody.fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: isUser ? 272 : 312, alignment: isUser ? .trailing : .leading)
            if !isUser { Spacer(minLength: 30) }
        }
    }
}

struct NotchChatComposer: View {
    var startChat: () -> Void
    var startRecording: () -> Void

    var body: some View {
        HStack(spacing: 11) {
            Button(action: startChat) {
                Image(systemName: "plus").font(.system(size: 20, weight: .medium))
            }
            .arcaInteractiveCursor()
            .help(L("새 대화", "New chat"))
            Button(action: startChat) {
                Text(L("Arca에게 물어보기", "Ask Arca"))
                    .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
                    .foregroundStyle(ArcaTheme.mute)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .arcaInteractiveCursor()
            Button(action: startRecording) {
                Image(systemName: "mic").font(.system(size: 20, weight: .medium))
            }
            .arcaInteractiveCursor()
            .help(L("녹음", "Record"))
            ArcaPrimaryRoundButton(symbol: "waveform", label: L("녹음", "Record"), action: startRecording)
        }
        .buttonStyle(.plain)
        .padding(.leading, 14).padding(.trailing, 7).padding(.vertical, 8)
        .frame(height: 52)
        .arcaGlass(radius: 26, floating: true, desktop: true)
    }
}

#endif
