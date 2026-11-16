#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct DashboardView: View {
    let agent: NotchAgent
    @Environment(\.modelContext) private var context
    @State private var zone = AppServices.shared.zone
    @State private var relay = RelaySync.shared
    @State private var vitals = VitalsEngine.shared
    @State private var ops = AmbientOps.shared
    @State private var usageSnapshot = AIUsageSnapshot.loading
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
                AIUsageMeter(snapshot: usageSnapshot)
                Spacer(minLength: 8)
                syncHealth
            }
        }
        .task { usageSnapshot = await AIUsageSnapshot.load() }
        .onDisappear { agent.dashboardSourceDisappeared() }
    }

    private var topBar: some View {
        NotchDashboardHeader(score: vitals.ringScore, isLive: vitals.ringIsLive,
                             vitalsTooltip: vitalsTooltip, zone: zone,
                             onRecord: { AppServices.shared.startRecording() },
                             onOpen: { agent.openApp() })
    }

    private var vitalsTooltip: String {
        guard vitals.ringScore != nil else {
            return L("아이폰 ARCA에서 건강 데이터를 허용하면 여기에 컨디션이 보여요.",
                     "Allow Health access in ARCA on your iPhone to see your condition here.")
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
    let zone: ZoneEngine
    var onRecord: () -> Void
    var onOpen: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            ArcaPetAvatar(size: 26).frame(width: 26, height: 26)
            Text("ARCA").arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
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
            ZoneToggle(zone: zone)
            Button(action: onOpen) {
                Image(systemName: "macwindow")
                    .font(.system(size: 13, weight: .semibold))
                    .frame(width: 30, height: 30)
                    .background(ArcaTheme.surface, in: Circle())
            }
            .buttonStyle(.arcaPress)
            .help(L("ARCA 앱 열기", "Open the ARCA app"))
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
        case .bullets, .numbered: false
        default: true
        }
    }
}

// MARK: - AI usage meter

struct AIUsageMeter: View {
    let snapshot: AIUsageSnapshot
    @State private var showDetails = false

    var body: some View {
        HStack(spacing: 8) {
            ForEach(snapshot.items.prefix(2)) { item in
                Button { showDetails = true } label: {
                    UsagePill(item: item)
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .help("\(item.connectionLabel) · \(item.remainingLabel) · \(snapshot.updatedLabel)")
            }
        }
        .notchDashboardPresentation(isPresented: showDetails)
        .popover(isPresented: $showDetails) {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text(snapshot.updatedLabel).foregroundStyle(ArcaTheme.mute)
                    ForEach(snapshot.items) { detail in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(detail.name).fontWeight(.semibold)
                            Text(detail.connectionLabel)
                            Text(detail.weeklyLabel)
                            Text(detail.remainingLabel).foregroundStyle(ArcaTheme.mute)
                        }
                    }
                }
                .arcaTypography(size: 13, lineHeight: 18).padding(16)
            }
            .frame(width: 320, height: 360)
            .foregroundStyle(ArcaTheme.ink).environment(\.colorScheme, .dark)
        }
    }
}

private struct UsagePill: View {
    let item: AIUsageItem

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(item.tint).frame(width: 6, height: 6)
            Text(item.name).arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
            Text(item.weeklyLabel).arcaTypography(size: 12, lineHeight: 16)
                .foregroundStyle(ArcaTheme.mute)
        }
        .lineLimit(1).padding(.horizontal, 10).frame(height: 26)
        .background(ArcaTheme.surface, in: Capsule())
    }
}

struct AIUsageItem: Identifiable {
    let id: String
    let name: String
    let connectionLabel: String
    let weeklyLabel: String
    let remainingLabel: String
    let tint: Color
}

struct AIUsageSnapshot {
    var items: [AIUsageItem]
    var updatedAt: Date?

    static let loading = AIUsageSnapshot(
        items: [
            AIUsageItem(id: "loading-codex", name: "Codex", connectionLabel: L("확인 중", "Checking"), weeklyLabel: L("7일 사용량", "7d usage"), remainingLabel: L("한도 확인 중", "Checking quota"), tint: .white.opacity(0.45)),
            AIUsageItem(id: "loading-claude", name: "Claude", connectionLabel: L("확인 중", "Checking"), weeklyLabel: L("7일 사용량", "7d usage"), remainingLabel: L("잔액 확인 중", "Checking balance"), tint: .white.opacity(0.45)),
        ],
        updatedAt: nil
    )

    var updatedLabel: String {
        guard let updatedAt else { return L("불러오는 중", "Loading") }
        let formatter = DateFormatter()
        formatter.dateFormat = "HH:mm"
        return L("\(formatter.string(from: updatedAt)) 업데이트",
                 "Updated \(formatter.string(from: updatedAt))")
    }

    static func load() async -> AIUsageSnapshot {
        let codex = LocalAIUsageReader.codexUsage()
        let apiUsage = LocalAIUsageReader.apiUsage()
        return AIUsageSnapshot(
            items: [
                AIUsageItem(
                    id: "codex",
                    name: "Codex",
                    connectionLabel: codex.isAuthenticated ? L("로그인됨", "Signed in") : L("로그인 안 됨", "Signed out"),
                    weeklyLabel: codex.weeklyTokens > 0
                        ? L("\(Self.compact(codex.weeklyTokens)) 토큰 / 7일", "\(Self.compact(codex.weeklyTokens)) tok / 7d")
                        : L("7일 기록 없음", "No use in 7d"),
                    remainingLabel: L("남은 한도는 볼 수 없어요", "Quota not shown"),
                    tint: codex.isAuthenticated ? ArcaTheme.idle : .white.opacity(0.35)
                ),
                AIUsageItem(
                    id: "claude",
                    name: "Claude",
                    connectionLabel: apiUsage.hasAnthropicKey ? L("API 키", "API key") : L("키 없음", "No key"),
                    weeklyLabel: apiUsage.anthropicTokens > 0
                        ? L("\(Self.compact(apiUsage.anthropicTokens)) 토큰 / 7일", "\(Self.compact(apiUsage.anthropicTokens)) tok / 7d")
                        : L("7일 기록 없음", "No use in 7d"),
                    remainingLabel: L("잔액은 볼 수 없어요", "Balance not shown"),
                    tint: apiUsage.hasAnthropicKey ? .orange : .white.opacity(0.35)
                ),
                AIUsageItem(
                    id: "openai",
                    name: "OpenAI",
                    connectionLabel: apiUsage.hasOpenAIKey ? L("API 키", "API key") : L("키 없음", "No key"),
                    weeklyLabel: apiUsage.openAITokens > 0
                        ? L("\(Self.compact(apiUsage.openAITokens)) 토큰 / 7일", "\(Self.compact(apiUsage.openAITokens)) tok / 7d")
                        : L("7일 기록 없음", "No use in 7d"),
                    remainingLabel: L("잔액은 볼 수 없어요", "Balance not shown"),
                    tint: apiUsage.hasOpenAIKey ? .green : .white.opacity(0.35)
                ),
            ],
            updatedAt: Date()
        )
    }

    private static func compact(_ value: Int) -> String {
        if value >= 1_000_000 {
            return String(format: "%.1fM", Double(value) / 1_000_000)
        }
        if value >= 1_000 {
            return String(format: "%.1fk", Double(value) / 1_000)
        }
        return "\(value)"
    }
}

private enum LocalAIUsageReader {
    struct CodexUsage {
        var isAuthenticated: Bool
        var weeklyTokens: Int
    }

    struct APIUsage {
        var hasAnthropicKey: Bool
        var hasOpenAIKey: Bool
        var anthropicTokens: Int
        var openAITokens: Int
    }

    static func codexUsage(now: Date = Date()) -> CodexUsage {
        let home = FileManager.default.homeDirectoryForCurrentUser
        let authURL = home.appendingPathComponent(".codex/auth.json")
        let sessionsURL = home.appendingPathComponent(".codex/sessions")
        let cutoff = now.addingTimeInterval(-7 * 24 * 60 * 60)
        return CodexUsage(
            isAuthenticated: FileManager.default.fileExists(atPath: authURL.path),
            weeklyTokens: sumCodexTokens(in: sessionsURL, since: cutoff)
        )
    }

    static func apiUsage(now: Date = Date()) -> APIUsage {
        let cutoff = now.addingTimeInterval(-7 * 24 * 60 * 60)
        let home = FileManager.default.homeDirectoryForCurrentUser
        let logURL = home
            .appendingPathComponent("Library/Application Support/ARCA", isDirectory: true)
            .appendingPathComponent("ai-usage.jsonl")
        let totals = sumAPITokens(in: logURL, since: cutoff)
        return APIUsage(
            hasAnthropicKey: hasKey(.anthropic, environmentName: "ANTHROPIC_API_KEY"),
            hasOpenAIKey: hasKey(.openAI, environmentName: "OPENAI_API_KEY"),
            anthropicTokens: totals["anthropic"] ?? 0,
            openAITokens: totals["openai"] ?? 0
        )
    }

    private static func hasKey(_ kind: ApiKeyKind, environmentName: String) -> Bool {
        if KeychainStore.get(kind)?.isEmpty == false { return true }
        return ProcessInfo.processInfo.environment[environmentName]?.isEmpty == false
    }

    private static func sumCodexTokens(in directory: URL, since cutoff: Date) -> Int {
        guard let enumerator = FileManager.default.enumerator(
            at: directory,
            includingPropertiesForKeys: [.contentModificationDateKey],
            options: [.skipsHiddenFiles]
        ) else { return 0 }

        var total = 0
        for case let url as URL in enumerator where url.pathExtension == "jsonl" {
            let modified = (try? url.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            guard modified >= cutoff else { continue }
            total += sumTokens(inJSONLLinesAt: url)
        }
        return total
    }

    private static func sumAPITokens(in file: URL, since cutoff: Date) -> [String: Int] {
        guard let text = try? String(contentsOf: file, encoding: .utf8) else { return [:] }
        var totals: [String: Int] = [:]
        for line in text.split(separator: "\n") {
            guard let data = String(line).data(using: .utf8),
                  let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let provider = json["provider"] as? String,
                  let timestamp = json["timestamp"] as? String,
                  let date = ISO8601DateFormatter().date(from: timestamp),
                  date >= cutoff
            else { continue }
            let tokens = (json["inputTokens"] as? Int ?? 0) + (json["outputTokens"] as? Int ?? 0)
            totals[provider, default: 0] += tokens
        }
        return totals
    }

    private static func sumTokens(inJSONLLinesAt file: URL) -> Int {
        guard let text = try? String(contentsOf: file, encoding: .utf8) else { return 0 }
        var total = 0
        for line in text.split(separator: "\n") {
            guard let data = String(line).data(using: .utf8),
                  let json = try? JSONSerialization.jsonObject(with: data)
            else { continue }
            total += sumUsageTokens(in: json)
        }
        return total
    }

    private static func sumUsageTokens(in value: Any) -> Int {
        if let dict = value as? [String: Any] {
            var total = 0
            if let usage = dict["usage"] as? [String: Any] {
                if let explicit = usage["total_tokens"] as? Int { total += explicit }
                else {
                    total += usage["input_tokens"] as? Int ?? 0
                    total += usage["output_tokens"] as? Int ?? 0
                    total += usage["cached_input_tokens"] as? Int ?? 0
                }
            }
            for child in dict.values {
                total += sumUsageTokens(in: child)
            }
            return total
        }
        if let array = value as? [Any] {
            return array.reduce(0) { $0 + sumUsageTokens(in: $1) }
        }
        return 0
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
                Text(L("ARCA에게 물어보기", "Ask ARCA"))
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

// MARK: - Zone toggle

private struct ZoneToggle: View {
    @Bindable var zone: ZoneEngine

    var body: some View {
        Button {
            if zone.isActive { zone.stop() } else { zone.start() }
        } label: {
            HStack(spacing: 6) {
                Image(systemName: zone.isActive ? "moon.stars.fill" : "moon.stars")
                Text(zone.isActive ? L("ZONE 종료", "End ZONE") : "ZONE")
            }
            .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
            .padding(.leading, 11).padding(.trailing, 13).frame(height: 30)
            .background(zone.isActive ? ArcaTheme.idle : ArcaTheme.surface, in: Capsule())
        }
        .buttonStyle(.arcaPress)
        .help(zone.isActive
              ? L("ZONE을 끝내고 리포트 받기", "End ZONE and get the report")
              : L("ZONE 시작하기. 방해 알림은 ARCA가 막아요", "Start ZONE. ARCA holds back interruptions"))
    }
}
#endif
