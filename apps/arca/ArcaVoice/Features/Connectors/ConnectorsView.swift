import SwiftUI
import SwiftData
import UniformTypeIdentifiers
import ArcaVoiceKit

import UIKit

/// "Connectors" screen — lets the user connect Composio-backed sources,
/// export local memory to Obsidian, and import read-only memory from membase.
struct ConnectorsView: View {
    @Environment(\.modelContext) private var modelContext
    @State private var obsidianVaultPath = ""
    @State private var hub = ConnectorHub()
    @State private var isSyncing = false
    @State private var selectedSlugs: Set<String> = []
    @State private var pendingConnectionSlugs: Set<String> = []
    @State private var isBatchConnecting = false
    @State private var connectingSlug: String?
    @State private var pullingSlug: String?
    @State private var connectError: String?
    @State private var showingVaultPicker = false
    @State private var obsidianExportResult: String?
    @State private var isExportingObsidian = false
    @State private var isImportingObsidian = false

    private var disconnectedConnectors: [ConnectorInfo] {
        ConnectorHub.catalog.filter { hub.accounts[$0.slug] == nil }
    }

    private var selectedDisconnectedSlugs: [String] {
        disconnectedConnectors.map(\.slug).filter { selectedSlugs.contains($0) }
    }

    var body: some View {
        // 주의: Settings의 NavigationLink로 푸시되는 화면이므로 여기서
        // NavigationStack을 또 만들면 macOS에서 높이가 0으로 붕괴한다.
        content
    }

    private var content: some View {
            List {
                Section {
                    headerCard
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                        .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
                }

                // The calendar ARCA writes plan steps into ("캘린더에 등록해뒀어요").
                Section {
                    CalendarConnectorRow()
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                        .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
                } header: {
                    Text(L("캘린더", "Calendar"))
                }

                // First, not buried: this is the connector people go looking for
                // by name, and it's the only one that describes their own body.
                Section {
                    AppleHealthConnectorRow()
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                        .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
                } header: {
                    Text(L("몸", "Body"))
                }

                Section {
                    batchConnectHeader
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                        .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 4, trailing: 16))

                    ForEach(ConnectorHub.catalog) { connector in
                        ConnectorRow(
                            connector: connector,
                            accountId: hub.accounts[connector.slug],
                            identity: hub.identities[connector.slug],
                            isSelected: selectedSlugs.contains(connector.slug),
                            isPending: pendingConnectionSlugs.contains(connector.slug) && hub.accounts[connector.slug] == nil,
                            isConnecting: connectingSlug == connector.slug,
                            isPulling: pullingSlug == connector.slug,
                            onSelect: { toggleSelection(connector) },
                            onConnect: { connect(connector) },
                            onPull: { pullOne(connector) }
                        )
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                        .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
                        .swipeActions(edge: .trailing) {
                            if hub.accounts[connector.slug] != nil {
                                Button(action: { pullOne(connector) }) {
                                    Label(connector.slug == "SLACK"
                                            ? L("Slack 대화 가져오기", "Import Slack threads")
                                            : L("가져오기", "Import"),
                                          systemImage: "arrow.down.circle")
                                }
                                .tint(ConnectorStyle.accent)
                            }
                        }
                    }
                } header: {
                    Text(L("Composio 커넥터", "Composio connectors"))
                }

                Section {
                    ObsidianConnectorRow(
                        vaultPath: obsidianVaultPath,
                        isExporting: isExportingObsidian,
                        isImporting: isImportingObsidian,
                        resultText: obsidianExportResult,
                        onChooseFolder: { showingVaultPicker = true },
                        onExport: exportToObsidian,
                        onImport: importFromObsidian
                    )
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                    .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))

                } header: {
                    Text(L("기타 커넥터", "Other connectors"))
                }

                Section {
                    Text(L("Composio 계정으로 서비스를 연결해요. 연결한 서비스의 내용은 Arca 기억으로 가져올 수 있어요.",
                           "Connect services through your Composio account. Arca can bring what's in them into its memory."))
                        .font(ConnectorStyle.captionFont)
                        .foregroundStyle(ConnectorStyle.secondaryText)
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .background(ArcaTheme.bg.ignoresSafeArea())
            .arcaLegacyDark()
            .navigationTitle(L("커넥터", "Connectors"))
            .navigationBarTitleDisplayMode(.inline)
            .refreshable { await refreshAndPrune() }
            .task {
                loadScopedSettings()
                setDefaultObsidianVaultIfNeeded()
                await refreshAndPrune()
            }
            .fileImporter(isPresented: $showingVaultPicker, allowedContentTypes: [.folder]) { result in
                switch result {
                case .success(let url):
                    obsidianVaultPath = url.path
                    AccountDefaults.set(url.path, for: "obsidianVaultPath")
                    obsidianExportResult = nil
                case .failure(let error):
                    obsidianExportResult = error.localizedDescription
                }
            }
    }


    private var headerCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(L("Arca가 미리 알아야 할 서비스를 연결해요.",
                   "Connect the services Arca should know about."))
                .font(ConnectorStyle.titleFont)
                .foregroundStyle(ConnectorStyle.ink)
                .fixedSize(horizontal: false, vertical: true)

            Button(action: syncAll) {
                HStack(spacing: 8) {
                    if isSyncing {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: "arrow.triangle.2.circlepath")
                    }
                    Text(isSyncing ? L("동기화하는 중이에요", "Syncing") : L("지금 동기화하기", "Sync now"))
                }
                .font(ConnectorStyle.titleFont)
                .foregroundStyle(ConnectorStyle.buttonInk)
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .background(ConnectorStyle.buttonFill, in: Capsule())
            }
            .buttonStyle(.arcaPress)
            .disabled(isSyncing)

            if !hub.lastPullSummary.isEmpty {
                Text(hub.lastPullSummary)
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(ConnectorStyle.secondaryText)
            }
            Text(L("\(hub.accounts.count)개 연결했어요. 가져온 내용은 기억에 저장돼요.",
                   "\(hub.accounts.count) connected. What comes in is saved to memory."))
                .font(ConnectorStyle.captionFont)
                .foregroundStyle(ConnectorStyle.secondaryText)
            if let error = connectError ?? hub.lastError {
                Text(error)
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(ConnectorStyle.warning)
            }
        }
        .padding(16)
        .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 18))
    }

    private var batchConnectHeader: some View {
        HStack(spacing: 12) {
            Button(action: toggleAllDisconnected) {
                HStack(spacing: 8) {
                    Image(systemName: allDisconnectedSelected ? "checkmark.square.fill" : "square")
                        .foregroundStyle(allDisconnectedSelected ? ConnectorStyle.connected : ConnectorStyle.secondary)
                    Text(L("모두 선택", "Select all"))
                        .foregroundStyle(ConnectorStyle.ink)
                }
                .font(ConnectorStyle.titleFont)
            }
            .buttonStyle(.arcaPress)
            .disabled(disconnectedConnectors.isEmpty)

            Spacer()

            Button(action: connectSelected) {
                HStack(spacing: 8) {
                    if isBatchConnecting {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: "link.badge.plus")
                    }
                    Text(L("선택한 \(selectedDisconnectedSlugs.count)개 연결하기",
                           "Connect selected (\(selectedDisconnectedSlugs.count))"))
                }
                .font(ConnectorStyle.actionFont)
                .foregroundStyle(ConnectorStyle.buttonInk)
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .background(ConnectorStyle.buttonFill, in: Capsule())
            }
            .buttonStyle(.arcaPress)
            .disabled(selectedDisconnectedSlugs.isEmpty || isBatchConnecting)
        }
        .padding(.horizontal, 2)
    }


    private var allDisconnectedSelected: Bool {
        let slugs = Set(disconnectedConnectors.map(\.slug))
        return !slugs.isEmpty && slugs.isSubset(of: selectedSlugs)
    }

    private func toggleAllDisconnected() {
        let slugs = Set(disconnectedConnectors.map(\.slug))
        if allDisconnectedSelected {
            selectedSlugs.subtract(slugs)
        } else {
            selectedSlugs.formUnion(slugs)
        }
    }

    private func toggleSelection(_ connector: ConnectorInfo) {
        guard hub.accounts[connector.slug] == nil else { return }
        if selectedSlugs.contains(connector.slug) {
            selectedSlugs.remove(connector.slug)
        } else {
            selectedSlugs.insert(connector.slug)
        }
    }

    private func syncAll() {
        guard !isSyncing else { return }
        isSyncing = true
        Task {
            await hub.pullAllIntoMemory(context: modelContext)
            isSyncing = false
        }
    }

    private func connectSelected() {
        let slugs = selectedDisconnectedSlugs
        guard !slugs.isEmpty, !isBatchConnecting else { return }
        isBatchConnecting = true
        connectError = nil
        pendingConnectionSlugs.formUnion(slugs)

        Task {
            for (index, slug) in slugs.enumerated() {
                guard hub.accounts[slug] == nil else { continue }
                do {
                    let url = try await hub.connectURL(for: slug)
                    openExternal(url)
                    if index < slugs.count - 1 {
                        try? await Task.sleep(for: .seconds(1))
                    }
                } catch {
                    connectError = "\(displayName(for: slug)): \(error.localizedDescription)"
                    pendingConnectionSlugs.remove(slug)
                }
            }
            isBatchConnecting = false
            await pollConnections(for: slugs)
        }
    }

    private func connect(_ connector: ConnectorInfo) {
        guard connectingSlug == nil else { return }
        connectingSlug = connector.slug
        connectError = nil
        Task {
            defer { connectingSlug = nil }
            do {
                let url = try await hub.connectURL(for: connector.slug)
                pendingConnectionSlugs.insert(connector.slug)
                openExternal(url)
                await pollConnections(for: [connector.slug])
            } catch {
                connectError = error.localizedDescription
            }
        }
    }

    private func pullOne(_ connector: ConnectorInfo) {
        guard pullingSlug == nil else { return }
        pullingSlug = connector.slug
        Task {
            defer { pullingSlug = nil }
            await hub.pullOneIntoMemory(toolkit: connector.slug, context: modelContext)
        }
    }

    private func pollConnections(for slugs: [String]) async {
        let targets = Set(slugs)
        let deadline = Date().addingTimeInterval(180)
        while Date() < deadline {
            await hub.refresh()
            selectedSlugs.subtract(Set(hub.accounts.keys))
            pendingConnectionSlugs.subtract(Set(hub.accounts.keys))
            if targets.allSatisfy({ hub.accounts[$0] != nil }) { return }
            try? await Task.sleep(for: .seconds(3))
        }
        let remaining = targets.filter { hub.accounts[$0] == nil }
        pendingConnectionSlugs.subtract(remaining)
        if !remaining.isEmpty {
            let names = remaining.map(displayName(for:)).joined(separator: ", ")
            connectError = L("\(names) 연결을 끝내지 못했어요. 다시 눌러주세요.",
                             "Couldn't finish connecting \(names). Tap to try again.")
        }
    }

    private func refreshAndPrune() async {
        await hub.refresh()
        let connected = Set(hub.accounts.keys)
        selectedSlugs.subtract(connected)
        pendingConnectionSlugs.subtract(connected)
    }

    private func exportToObsidian() {
        guard !isExportingObsidian else { return }
        isExportingObsidian = true
        obsidianExportResult = nil
        Task {
            defer { isExportingObsidian = false }
            do {
                let count = try ObsidianExporter.exportAll(
                    to: URL(fileURLWithPath: obsidianVaultPath, isDirectory: true),
                    context: modelContext
                )
                obsidianExportResult = L("파일 \(count)개를 내보냈어요", "Exported \(count) files")
            } catch {
                obsidianExportResult = error.localizedDescription
            }
        }
    }

    private func importFromObsidian() {
        guard !isImportingObsidian else { return }
        isImportingObsidian = true
        obsidianExportResult = nil
        Task {
            defer { isImportingObsidian = false }
            do {
                let result = try ObsidianImporter.importVault(
                    from: URL(fileURLWithPath: obsidianVaultPath, isDirectory: true),
                    context: modelContext
                )
                obsidianExportResult = L("\(result.imported)개를 가져오고 \(result.skipped)개는 건너뛰었어요",
                                         "Imported \(result.imported), skipped \(result.skipped)")
            } catch {
                obsidianExportResult = error.localizedDescription
            }
        }
    }


    /// Nothing to set anymore: with no linked vault, ARCA writes to its own
    /// folder in ~/Documents (see `ArcaVault`). The row just shows where.
    private func setDefaultObsidianVaultIfNeeded() {
        if obsidianVaultPath.isEmpty {
            obsidianVaultPath = ""
            _ = ArcaVault.arcaFolder()
        }
    }

    private func loadScopedSettings() {
        obsidianVaultPath = AccountDefaults.string("obsidianVaultPath") ?? ""
    }


    private func displayName(for slug: String) -> String {
        ConnectorHub.catalog.first(where: { $0.slug == slug })?.displayName ?? slug
    }

    private func openExternal(_ url: URL) {
        UIApplication.shared.open(url)
    }
}

enum ConnectorPalette {
    static let ember = Color(red: 1.0, green: 0.478, blue: 0.102)
    static let green = Color(red: 0.32, green: 0.86, blue: 0.45)
}

private enum ConnectorStyle {
    static let ink = Color.white
    static let secondary = Color.secondary
    static let secondaryText = HierarchicalShapeStyle.secondary
    static let accent = ConnectorPalette.ember
    static let connected = ConnectorPalette.green
    static let connectedInk = Color.black
    static let buttonFill = ConnectorPalette.ember
    static let buttonInk = Color.black
    static let warning = Color.orange
    static let titleFont = Font.subheadline.weight(.semibold)
    static let headlineFont = Font.headline
    static let captionFont = Font.caption
    static let actionFont = Font.caption.weight(.bold)
}

private struct ConnectorRow: View {
    let connector: ConnectorInfo
    let accountId: String?
    /// Which account this is — an email, a workspace name — resolved from the
    /// toolkit itself. Nil while it's still being fetched.
    let identity: String?
    let isSelected: Bool
    let isPending: Bool
    let isConnecting: Bool
    let isPulling: Bool
    let onSelect: () -> Void
    let onConnect: () -> Void
    let onPull: () -> Void
    private var isConnected: Bool { accountId != nil }

    var body: some View {
        HStack(spacing: 12) {
            if isConnected {
                Image(systemName: "checkmark.circle.fill")
                    .font(.system(size: 18))
                    .foregroundStyle(ConnectorStyle.connected)
                    .frame(width: 24)
            } else {
                Button(action: onSelect) {
                    Image(systemName: isSelected ? "checkmark.square.fill" : "square")
                        .font(.system(size: 18))
                        .foregroundStyle(isSelected ? ConnectorStyle.connected : ConnectorStyle.secondary)
                        .frame(width: 24)
                }
                .buttonStyle(.arcaPress)
                .disabled(isPending)
            }

            BrandMark(slug: connector.toolkitSlug, tile: connector.brandColor)
                .opacity(isConnected ? 1 : 0.55)

            VStack(alignment: .leading, spacing: 2) {
                Text(connector.displayName)
                    .font(ConnectorStyle.titleFont)
                    .foregroundStyle(ConnectorStyle.ink)
                Text(statusText)
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(isConnected ? ConnectorStyle.connected : ConnectorStyle.secondary)
                    .lineLimit(1)
            }

            Spacer(minLength: 8)

            if isConnected {
                Button(action: onPull) {
                    HStack(spacing: 6) {
                        if isPulling {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: "arrow.down.circle")
                        }
                        Text(connector.slug == "SLACK"
                             ? L("Slack 대화 가져오기", "Import Slack threads")
                             : L("가져오기", "Import"))
                    }
                    .font(ConnectorStyle.actionFont)
                    .foregroundStyle(ConnectorStyle.secondaryText)
                }
                .buttonStyle(.arcaPress)
                .disabled(isPulling)

                pill(text: L("연결됨", "Connected"), filled: true)
            } else if isPending {
                ProgressView()
                    .controlSize(.small)
            } else {
                Button(action: onConnect) {
                    if isConnecting {
                        ProgressView().controlSize(.mini)
                            .padding(.horizontal, 12)
                    } else {
                        pill(text: L("연결", "Connect"), filled: false)
                    }
                }
                .buttonStyle(.arcaPress)
                .disabled(isConnecting)
            }
        }
        .padding(14)
        .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 14))
    }


    private func pill(text: String, filled: Bool) -> some View {
        Text(text)
            .font(ConnectorStyle.actionFont)
            .foregroundStyle(filled ? ConnectorStyle.connectedInk : ConnectorStyle.accent)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background {
                if filled {
                    Capsule().fill(ConnectorStyle.connected)
                } else {
                    Capsule().strokeBorder(ConnectorStyle.accent, lineWidth: 1.5)
                }
            }
    }

    private var statusText: String {
        if isConnected {
            if let accountId {
                let tail = String(accountId.suffix(8))
                return L("연결됨 · \(tail)", "Connected · \(tail)")
            }
            return L("연결됨", "Connected")
        }
        if isPending { return L("연결하는 중이에요", "Connecting") }
        return L("미연결", "Not connected")
    }
}

/// Apple Health, as a connector.
///
/// It lives here because this is where people look for "what is ARCA plugged
/// into" — having the Health permission reachable only from Settings and from
/// inside the 컨디션 screen meant the answer to "did I connect my Apple Health?"
/// was invisible in the one place it was asked.
///
/// The Mac row is deliberately *not* a connect button. HealthKit does not exist
/// on macOS, so a button there could only ever fail; instead the Mac states that
/// plainly and reports what the phone has sent.
private struct CalendarConnectorRow: View {
    @State private var connection = CalendarConnection.shared

    private var status: String {
        switch connection.provider {
        case .apple where connection.appleConnected:
            return connection.appleCanRead ? L("아이폰 캘린더 연결됨", "iPhone Calendar connected")
                                           : L("아이폰 캘린더 · 쓰기만 가능", "iPhone Calendar · write only")
        case .google where connection.googleConnected: return L("Google 캘린더 연결됨", "Google Calendar connected")
        default: return L("미연결", "Not connected")
        }
    }

    var body: some View {
        NavigationLink {
            CalendarConnectView()
        } label: {
            HStack(spacing: 12) {
                Image(systemName: "calendar.badge.checkmark")
                    .font(.title3)
                    .foregroundStyle(ConnectorStyle.accent)
                    .frame(width: 30)
                VStack(alignment: .leading, spacing: 2) {
                    Text(L("캘린더 연결", "Calendar")).font(ConnectorStyle.headlineFont)
                    Text(status).font(ConnectorStyle.captionFont)
                        .foregroundStyle(connection.isConnected ? ConnectorStyle.connected : ConnectorStyle.secondary)
                }
                Spacer()
            }
            .padding(14)
            .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: 14))
        }
        .task { await connection.refresh() }
    }
}

private struct AppleHealthConnectorRow: View {
    @State private var vitals = VitalsEngine.shared
    @State private var isWorking = false

    var body: some View {
        LocalConnectorCard(
            symbol: "heart.text.square.fill",
            title: L("Apple 건강", "Apple Health"),
            status: statusText,
            statusColor: statusColor,
            resultText: vitals.statusMessage
        ) {
            actions
        } detail: {
            detail
        }
        .task { await vitals.refresh() }
    }

    private var statusText: String {
        switch vitals.healthLink {
        case .unavailableHere: return L("이 기기에서는 읽을 수 없어요", "Not available on this device")
        case .notAsked: return L("미연결", "Not connected")
        case .askedNoData: return L("연결됨 · 데이터를 기다리는 중", "Connected · waiting for data")
        case .measuring: return L("연결됨", "Connected")
        case .relayed(let device, _):
            return device == "iphone"
                ? L("아이폰이 측정하는 중", "Your iPhone is measuring")
                : L("\(device)에서 측정하는 중", "\(device) is measuring")
        case .awaitingPhone: return L("아이폰을 기다리는 중", "Waiting for your iPhone")
        }
    }

    private var statusColor: Color {
        switch vitals.healthLink {
        case .measuring, .relayed: return ConnectorStyle.connected
        case .askedNoData: return ConnectorStyle.accent
        case .notAsked, .awaitingPhone, .unavailableHere: return ConnectorStyle.secondary
        }
    }

    @ViewBuilder private var detail: some View {
        VStack(alignment: .leading, spacing: 2) {
            if let summary = vitals.healthDataSummary {
                Text(summary)
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(ConnectorStyle.secondaryText)
            } else {
                Text(L("수면 · HRV · 안정심박 · 활동",
                       "Sleep · HRV · resting heart rate · activity"))
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(.secondary.opacity(0.7))
            }

            switch vitals.healthLink {
            case .measuring(let at):
                // Branched rather than run through `L(...)`: `\(date, style:)` is a
                // LocalizedStringKey interpolation, and routing it through a plain
                // String would lose the self-updating relative time.
                (ArcaLanguage.isKorean
                    ? Text("\(at, style: .relative) 전에 이 기기에서 읽었어요")
                    : Text("Read on this device \(at, style: .relative) ago"))
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(.secondary.opacity(0.8))
            case .relayed(_, let at):
                (ArcaLanguage.isKorean
                    ? Text("\(at, style: .relative) 전에 아이폰에서 받았어요. 맥은 아이폰이 측정한 값을 받아요.")
                    : Text("Received from your iPhone \(at, style: .relative) ago. Your Mac gets what your iPhone measures."))
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(.secondary.opacity(0.8))
                    .fixedSize(horizontal: false, vertical: true)
            case .awaitingPhone:
                Text(L("아이폰에서 Apple 건강을 연결하고, 두 기기 설정에서 GitHub 바이탈 동기화를 켜면 이 맥에서도 볼 수 있어요.",
                       "Connect Apple Health on your iPhone and turn on GitHub vitals sync in Settings on both devices to see it on this Mac."))
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(.secondary.opacity(0.8))
                    .fixedSize(horizontal: false, vertical: true)
            case .notAsked:
                Text(L("연결하면 몰입 준비도, 수면, 스트레스를 볼 수 있어요. 애플워치가 기록한 값만 읽어서 배터리를 쓰지 않아요.",
                       "Connect it to see your readiness, sleep and stress. It only reads what your Apple Watch already recorded, so it uses no battery."))
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(.secondary.opacity(0.8))
                    .fixedSize(horizontal: false, vertical: true)
            case .askedNoData:
                Text(L("아직 읽은 값이 없어요. 건강 앱 > 공유 > 앱에서 Arca를 켜주세요.",
                       "Nothing has come in yet. Turn on Arca in Health > Sharing > Apps."))
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(ConnectorStyle.warning.opacity(0.9))
                    .fixedSize(horizontal: false, vertical: true)
            case .unavailableHere:
                EmptyView()
            }
        }
    }

    @ViewBuilder private var actions: some View {
        VStack(alignment: .trailing, spacing: 8) {
            if case .notAsked = vitals.healthLink {
                Button {
                    Task {
                        isWorking = true
                        await vitals.requestPermission()
                        isWorking = false
                    }
                } label: {
                    if isWorking {
                        ProgressView().controlSize(.mini).padding(.horizontal, 12)
                    } else {
                        Text(L("계속", "Continue"))
                            .font(.caption.weight(.bold))
                            .foregroundStyle(ConnectorPalette.ember)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(Capsule().strokeBorder(ConnectorPalette.ember, lineWidth: 1.5))
                    }
                }
                .buttonStyle(.arcaPress)
                .disabled(isWorking)
            } else {
                Button {
                    Task {
                        isWorking = true
                        await vitals.refresh(force: true)
                        isWorking = false
                    }
                } label: {
                    HStack(spacing: 6) {
                        if isWorking || vitals.isRefreshing {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: "arrow.down.circle")
                        }
                        Text(L("지금 읽기", "Read now"))
                    }
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.secondary)
                }
                .buttonStyle(.arcaPress)
                .disabled(isWorking || vitals.isRefreshing)
            }
        }
    }
}

private struct ObsidianConnectorRow: View {
    let vaultPath: String
    let isExporting: Bool
    let isImporting: Bool
    let resultText: String?
    let onChooseFolder: () -> Void
    let onExport: () -> Void
    let onImport: () -> Void

    private var isConnected: Bool {
        guard !vaultPath.isEmpty else { return false }
        var isDirectory: ObjCBool = false
        return FileManager.default.fileExists(atPath: vaultPath, isDirectory: &isDirectory) && isDirectory.boolValue
    }

    var body: some View {
        LocalConnectorCard(
            symbol: "shippingbox.fill",
            title: "Obsidian",
            status: isConnected ? L("연결됨", "Connected") : L("미연결", "Not connected"),
            statusColor: isConnected ? ConnectorStyle.connected : ConnectorStyle.secondary,
            resultText: resultText
        ) {
            VStack(alignment: .trailing, spacing: 8) {
                Button(action: onChooseFolder) {
                    Label(isConnected ? L("볼트 바꾸기", "Change vault") : L("볼트 고르기", "Choose vault"),
                          systemImage: "folder")
                }
                .buttonStyle(.arcaPress)
                .font(ConnectorStyle.actionFont)
                .foregroundStyle(ConnectorStyle.accent)

                Button(action: onExport) {
                    HStack(spacing: 6) {
                        if isExporting {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: "square.and.arrow.up")
                        }
                        Text(L("기억 내보내기", "Export memory"))
                    }
                }
                .buttonStyle(.arcaPress)
                .font(ConnectorStyle.actionFont)
                .foregroundStyle(ConnectorStyle.secondaryText)
                .opacity(isConnected ? 1 : 0.5)
                .disabled(!isConnected || isExporting)

                Button(action: onImport) {
                    HStack(spacing: 6) {
                        if isImporting {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: "arrow.down.doc")
                        }
                        Text(L("가져오기", "Import"))
                    }
                }
                .buttonStyle(.arcaPress)
                .font(ConnectorStyle.actionFont)
                .foregroundStyle(ConnectorStyle.secondaryText)
                .opacity(isConnected ? 1 : 0.5)
                .disabled(!isConnected || isImporting)
            }
        } detail: {
            if isConnected {
                Text(vaultPath)
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(ConnectorStyle.secondaryText)
                    .lineLimit(1)
            }
        }
    }
}



private struct LocalConnectorCard<Actions: View, Detail: View>: View {
    let symbol: String
    let title: String
    let status: String
    let statusColor: Color
    let resultText: String?
    @ViewBuilder let actions: () -> Actions
    @ViewBuilder let detail: () -> Detail

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.system(size: 17))
                .foregroundStyle(statusColor)
                .frame(width: 26)

            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                    .font(ConnectorStyle.titleFont)
                    .foregroundStyle(ConnectorStyle.ink)
                Text(status)
                    .font(ConnectorStyle.captionFont)
                    .foregroundStyle(statusColor)
                detail()
                if let resultText {
                    Text(resultText)
                        .font(ConnectorStyle.captionFont)
                        .foregroundStyle(resultText.contains("필요") || resultText.contains("실패") ? ConnectorStyle.warning : ConnectorStyle.secondary)
                        .lineLimit(2)
                }
            }

            Spacer(minLength: 8)
            actions()
        }
        .padding(14)
        .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 14))
    }

}



#Preview {
    ConnectorsView()
        .modelContainer(for: [
            MemoryFact.self,
            RecordingSession.self,
            AudioAsset.self,
            StoredSegment.self,
            SessionNote.self,
            SpeakerRecord.self,
        ], inMemory: true)
}
