import SwiftUI
import SwiftData
import UniformTypeIdentifiers
import ArcaVoiceKit

#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#endif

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
    #if os(macOS)
    @State private var isImportingMembase = false
    @State private var membaseResult: String?
    @State private var notionDatabaseRef = ""
    @State private var notionAutoSync = false
    @State private var notionResult: String?
    @State private var isCheckingNotion = false
    #endif
    #if os(iOS)
    #endif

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
        #if os(macOS)
        macContent
            .navigationTitle(L("커넥터", "Connectors"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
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
        #else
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

                    #if os(macOS)
                    MembaseConnectorRow(
                        isImporting: isImportingMembase,
                        resultText: membaseResult,
                        onImport: importFromMembase
                    )
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                    .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))

                    NotionDBConnectorRow(
                        databaseRef: $notionDatabaseRef,
                        autoSync: $notionAutoSync,
                        isChecking: isCheckingNotion,
                        resultText: notionResult,
                        onCommitReference: saveNotionDatabaseRef,
                        onToggleAutoSync: saveNotionAutoSync,
                        onCheck: checkNotionDatabase
                    )
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                    .listRowInsets(EdgeInsets(top: 6, leading: 16, bottom: 6, trailing: 16))
                    #endif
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
            #if !os(macOS)
            .arcaLegacyDark()
            #endif
            #if os(macOS)
            // NavigationLink destinations don't inherit SettingsView's own
            // .frame — without this, the List reports no intrinsic size and
            // the whole sheet collapses to just the nav bar on push.
            .frame(minWidth: 440, minHeight: 500)
            .font(ArcaFont.font(13))
            .foregroundStyle(ArcaTheme.ink)
            .tint(ArcaTheme.o1)
            #endif
            .navigationTitle(L("커넥터", "Connectors"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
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
        #endif
    }

    #if os(macOS)
    private var macContent: some View {
        MacConnectorsPage {
            Section {
                MacConnectorsSummary(isSyncing: isSyncing, connectedCount: hub.accounts.count,
                    summary: hub.lastPullSummary, error: connectError ?? hub.lastError, onSync: syncAll)
            }
            Section(L("캘린더", "Calendar")) { CalendarConnectorRow() }
            Section(L("몸", "Body")) { AppleHealthConnectorRow() }
            Section(L("Composio 커넥터", "Composio connectors")) {
                MacConnectorBatchHeader(allSelected: allDisconnectedSelected,
                    selectedCount: selectedDisconnectedSlugs.count, isBusy: isBatchConnecting,
                    isEmpty: disconnectedConnectors.isEmpty,
                    onSelectAll: toggleAllDisconnected, onConnect: connectSelected)
                ForEach(ConnectorHub.catalog) { connector in
                    ConnectorRow(connector: connector, accountId: hub.accounts[connector.slug],
                        identity: hub.identities[connector.slug],
                        isSelected: selectedSlugs.contains(connector.slug),
                        isPending: pendingConnectionSlugs.contains(connector.slug) && hub.accounts[connector.slug] == nil,
                        isConnecting: connectingSlug == connector.slug, isPulling: pullingSlug == connector.slug,
                        onSelect: { toggleSelection(connector) }, onConnect: { connect(connector) },
                        onPull: { pullOne(connector) })
                        .swipeActions(edge: .trailing) {
                            if hub.accounts[connector.slug] != nil {
                                Button(action: { pullOne(connector) }) {
                                    Label(connector.slug == "SLACK"
                                            ? L("Slack 대화 가져오기", "Import Slack threads")
                                            : L("가져오기", "Import"), systemImage: "arrow.down.circle")
                                }
                                .buttonStyle(.automatic)
                                .tint(ConnectorStyle.accent)
                            }
                        }
                }
            }
            Section {
                ObsidianConnectorRow(vaultPath: obsidianVaultPath, isExporting: isExportingObsidian,
                    isImporting: isImportingObsidian, resultText: obsidianExportResult,
                    onChooseFolder: { showingVaultPicker = true }, onExport: exportToObsidian, onImport: importFromObsidian)
                MembaseConnectorRow(isImporting: isImportingMembase, resultText: membaseResult, onImport: importFromMembase)
                NotionDBConnectorRow(databaseRef: $notionDatabaseRef, autoSync: $notionAutoSync,
                    isChecking: isCheckingNotion, resultText: notionResult,
                    onCommitReference: saveNotionDatabaseRef, onToggleAutoSync: saveNotionAutoSync, onCheck: checkNotionDatabase)
            } header: {
                Text(L("기타 커넥터", "Other connectors"))
            } footer: {
                Text(L("Composio 계정으로 서비스를 연결해요. 연결한 서비스의 내용은 Arca 기억으로 가져올 수 있어요.",
                       "Connect services through your Composio account. Arca can bring what's in them into its memory."))
            }
        }
        .frame(minWidth: 440, minHeight: 500)
    }
    #endif

    #if !os(macOS)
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
        #if os(macOS)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 18))
        #else
        .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 18))
        #endif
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

    #endif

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

    #if os(macOS)
    private func importFromMembase() {
        guard !isImportingMembase else { return }
        isImportingMembase = true
        membaseResult = nil
        Task {
            defer { isImportingMembase = false }
            do {
                let existingFacts = (try? modelContext.fetch(FetchDescriptor<MemoryFact>())) ?? []
                let imported = try await MembaseBridge().importRecentMemories(limit: 50)
                let dedupe = MembaseBridge.deduplicate(
                    incoming: imported,
                    existing: Set(existingFacts.map(\.text))
                )
                for text in dedupe.newTexts {
                    modelContext.insert(MemoryFact(text: text, kind: "fact", source: "membase"))
                }
                try? modelContext.save()
                membaseResult = L("\(dedupe.newTexts.count)개를 가져왔어요. 중복 \(dedupe.skippedCount)개는 건너뛰었어요.",
                                  "Imported \(dedupe.newTexts.count). Skipped \(dedupe.skippedCount) duplicates.")
            } catch {
                membaseResult = error.localizedDescription
            }
        }
    }
    #endif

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
        #if os(macOS)
        notionDatabaseRef = NotionDBAutoSync.databaseReference ?? ""
        notionAutoSync = NotionDBAutoSync.isEnabled
        #endif
    }

    #if os(macOS)
    private func saveNotionDatabaseRef() {
        let trimmed = notionDatabaseRef.trimmingCharacters(in: .whitespacesAndNewlines)
        AccountDefaults.set(trimmed, for: NotionDBAutoSync.databaseKey)
        notionResult = nil
        // Turning sync on without a database would fail silently after every
        // meeting, so clearing the field turns it back off.
        if trimmed.isEmpty, notionAutoSync {
            notionAutoSync = false
            saveNotionAutoSync()
        }
    }

    private func saveNotionAutoSync() {
        UserDefaults.standard.set(notionAutoSync, forKey: NotionDBAutoSync.enabledKey)
    }

    /// Validates the whole chain before a meeting depends on it: token present,
    /// id parseable, database actually shared with the integration. Reports the
    /// columns ARCA can fill, since a column missing from that list is the usual
    /// reason a cell never gets written.
    private func checkNotionDatabase() {
        guard !isCheckingNotion else { return }
        isCheckingNotion = true
        notionResult = nil
        Task {
            defer { isCheckingNotion = false }
            guard let client = NotionDBClient.fromArcaConfig() else {
                notionResult = "~/.arca/connections.json에 notionToken을 넣으면 연결할 수 있어요"
                return
            }
            do {
                let id = try NotionDBClient.databaseId(from: notionDatabaseRef)
                let schema = try await client.fetchSchema(databaseId: id)
                let names = schema.properties.map(\.name).joined(separator: ", ")
                var lines = ["\(schema.title.isEmpty ? "DB" : schema.title) · 채울 수 있는 칸은 \(names)이에요"]
                if !schema.skippedProperties.isEmpty {
                    lines.append("수식·롤업 같은 칸은 쓸 수 없어요: \(schema.skippedProperties.joined(separator: ", "))")
                }
                notionResult = lines.joined(separator: "\n")
            } catch {
                notionResult = error.localizedDescription
            }
        }
    }
    #endif

    private func displayName(for slug: String) -> String {
        ConnectorHub.catalog.first(where: { $0.slug == slug })?.displayName ?? slug
    }

    private func openExternal(_ url: URL) {
        #if os(macOS)
        NSWorkspace.shared.open(url)
        #elseif os(iOS)
        UIApplication.shared.open(url)
        #else
        _ = url
        #endif
    }
}

enum ConnectorPalette {
    static let ember = Color(red: 1.0, green: 0.478, blue: 0.102)
    static let green = Color(red: 0.32, green: 0.86, blue: 0.45)
}

private enum ConnectorStyle {
    #if os(macOS)
    static let ink = ArcaTheme.ink
    static let secondary = ArcaTheme.dim
    static let secondaryText = ArcaTheme.dim
    static let accent = ArcaTheme.o1
    static let connected = SettingsStatusColor.success
    static let connectedInk = ArcaTheme.bg
    static let buttonFill = ArcaTheme.primaryButton
    static let buttonInk = ArcaTheme.primaryGlyph
    static let warning = ArcaTheme.o1
    static let titleFont = ArcaFont.font(15, weight: .semibold)
    static let headlineFont = ArcaFont.font(16, weight: .semibold)
    static let captionFont = ArcaFont.font(13)
    static let actionFont = ArcaFont.font(13, weight: .bold)
    #else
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
    #endif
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
        #if os(macOS)
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { macIdentity; Spacer(minLength: 12); macActions }
            VStack(alignment: .leading, spacing: 12) { macIdentity; macActions }
        }
        .padding(.vertical, 4)
        .buttonStyle(MacSettingsButtonStyle())
        #else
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
        #if os(macOS)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 14))
        #else
        .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 14))
        #endif
        #endif
    }

    #if os(macOS)
    private var macIdentity: some View {
        HStack(spacing: 12) {
            if isConnected {
                Image(systemName: "checkmark.circle.fill")
                    .font(.system(size: 18)).foregroundStyle(SettingsStatusColor.success)
                    .frame(width: 44, height: 44)
            } else {
                Button(action: onSelect) {
                    Image(systemName: isSelected ? "checkmark.square.fill" : "square")
                        .font(.system(size: 18))
                }
                .accessibilityLabel(L("선택", "Select") + " " + connector.displayName)
                .accessibilityValue(isSelected ? L("선택됨", "Selected") : L("선택 안 됨", "Not selected"))
                .disabled(isPending)
            }
            BrandMark(slug: connector.toolkitSlug, tile: connector.brandColor)
                .opacity(isConnected ? 1 : 0.55)
            VStack(alignment: .leading, spacing: 2) {
                Text(connector.displayName).arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                Text(statusText).arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(isConnected ? SettingsStatusColor.success : ArcaTheme.dim)
            }
        }
    }

    @ViewBuilder private var macActions: some View {
        if isConnected {
            HStack(spacing: 12) { macConnectedActions }
        } else if isPending {
            ProgressView().controlSize(.small)
        } else {
            Button(action: onConnect) {
                HStack(spacing: 8) {
                    if isConnecting { ProgressView().controlSize(.small) }
                    Text(L("연결", "Connect"))
                }
            }
            .disabled(isConnecting)
        }
    }

    @ViewBuilder private var macConnectedActions: some View {
        Button(action: onPull) {
            HStack(spacing: 8) {
                if isPulling { ProgressView().controlSize(.small) }
                else { Image(systemName: "arrow.down.circle") }
                Text(connector.slug == "SLACK" ? L("Slack 대화 가져오기", "Import Slack threads") : L("가져오기", "Import"))
            }
        }
        .disabled(isPulling)
        Text(L("연결됨", "Connected"))
            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
            .foregroundStyle(SettingsStatusColor.success)
    }
    #endif

    private func pill(text: String, filled: Bool) -> some View {
        Text(text)
            #if os(macOS)
            .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
            #else
            .font(ConnectorStyle.actionFont)
            #endif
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
                    #if os(macOS)
                    .macProfileDestination()
                    #endif
        } label: {
            HStack(spacing: 12) {
                Image(systemName: "calendar.badge.checkmark")
                    .font(.title3)
                    .foregroundStyle(ConnectorStyle.accent)
                    .frame(width: 30)
                #if os(macOS)
                VStack(alignment: .leading, spacing: 6) {
                    Text(L("캘린더 연결", "Calendar"))
                        .arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                    Text(status).arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(connection.isConnected ? ConnectorStyle.connected : ConnectorStyle.secondary)
                }
                #else
                VStack(alignment: .leading, spacing: 2) {
                    Text(L("캘린더 연결", "Calendar")).font(ConnectorStyle.headlineFont)
                    Text(status).font(ConnectorStyle.captionFont)
                        .foregroundStyle(connection.isConnected ? ConnectorStyle.connected : ConnectorStyle.secondary)
                }
                #endif
                Spacer()
                #if os(macOS)
                Image(systemName: "chevron.right")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(ArcaTheme.dim).accessibilityHidden(true)
                #endif
            }
            #if os(macOS)
            .foregroundStyle(ArcaTheme.ink)
            .contentShape(Rectangle())
            #else
            .padding(14)
            .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: 14))
            #endif
        }
        #if os(macOS)
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
        #endif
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
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .regular)
                    #else
                    .font(ConnectorStyle.captionFont)
                    #endif
                    .foregroundStyle(ConnectorStyle.secondaryText)
            } else {
                Text(L("수면 · HRV · 안정심박 · 활동",
                       "Sleep · HRV · resting heart rate · activity"))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .regular)
                    #else
                    .font(ConnectorStyle.captionFont)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.mute)
                    #else
                    .foregroundStyle(.secondary.opacity(0.7))
                    #endif
            }

            switch vitals.healthLink {
            case .measuring(let at):
                // Branched rather than run through `L(...)`: `\(date, style:)` is a
                // LocalizedStringKey interpolation, and routing it through a plain
                // String would lose the self-updating relative time.
                (ArcaLanguage.isKorean
                    ? Text("\(at, style: .relative) 전에 이 기기에서 읽었어요")
                    : Text("Read on this device \(at, style: .relative) ago"))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .regular)
                    #else
                    .font(ConnectorStyle.captionFont)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.mute)
                    #else
                    .foregroundStyle(.secondary.opacity(0.8))
                    #endif
            case .relayed(_, let at):
                (ArcaLanguage.isKorean
                    ? Text("\(at, style: .relative) 전에 아이폰에서 받았어요. 맥은 아이폰이 측정한 값을 받아요.")
                    : Text("Received from your iPhone \(at, style: .relative) ago. Your Mac gets what your iPhone measures."))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .regular)
                    #else
                    .font(ConnectorStyle.captionFont)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.mute)
                    #else
                    .foregroundStyle(.secondary.opacity(0.8))
                    #endif
                    .fixedSize(horizontal: false, vertical: true)
            case .awaitingPhone:
                Text(L("아이폰에서 Apple 건강을 연결하고, 두 기기 설정에서 GitHub 바이탈 동기화를 켜면 이 맥에서도 볼 수 있어요.",
                       "Connect Apple Health on your iPhone and turn on GitHub vitals sync in Settings on both devices to see it on this Mac."))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .regular)
                    #else
                    .font(ConnectorStyle.captionFont)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.mute)
                    #else
                    .foregroundStyle(.secondary.opacity(0.8))
                    #endif
                    .fixedSize(horizontal: false, vertical: true)
            case .notAsked:
                Text(L("연결하면 몰입 준비도, 수면, 스트레스를 볼 수 있어요. 애플워치가 기록한 값만 읽어서 배터리를 쓰지 않아요.",
                       "Connect it to see your readiness, sleep and stress. It only reads what your Apple Watch already recorded, so it uses no battery."))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .regular)
                    #else
                    .font(ConnectorStyle.captionFont)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.mute)
                    #else
                    .foregroundStyle(.secondary.opacity(0.8))
                    #endif
                    .fixedSize(horizontal: false, vertical: true)
            case .askedNoData:
                Text(L("아직 읽은 값이 없어요. 건강 앱 > 공유 > 앱에서 Arca를 켜주세요.",
                       "Nothing has come in yet. Turn on Arca in Health > Sharing > Apps."))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .regular)
                    #else
                    .font(ConnectorStyle.captionFont)
                    #endif
                    .foregroundStyle(ConnectorStyle.warning.opacity(0.9))
                    .fixedSize(horizontal: false, vertical: true)
            case .unavailableHere:
                EmptyView()
            }
        }
    }

    @ViewBuilder private var actions: some View {
        VStack(alignment: .trailing, spacing: 8) {
            #if os(iOS)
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
                #if os(macOS)
                .buttonStyle(MacSettingsButtonStyle())
                #else
                .buttonStyle(.arcaPress)
                #endif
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
                #if os(macOS)
                .buttonStyle(MacSettingsButtonStyle())
                #else
                .buttonStyle(.arcaPress)
                #endif
                .disabled(isWorking || vitals.isRefreshing)
            }
            #else
            Button {
                Task {
                    isWorking = true
                    await RelaySync.shared.syncNow()
                    await vitals.refresh(force: true)
                    isWorking = false
                }
            } label: {
                HStack(spacing: 6) {
                    if isWorking {
                        ProgressView().controlSize(.mini)
                    } else {
                        Image(systemName: "arrow.triangle.2.circlepath")
                    }
                    Text(L("지금 동기화", "Sync now"))
                }
                #if os(macOS)
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                #else
                .font(ConnectorStyle.actionFont)
                #endif
                .foregroundStyle(ConnectorStyle.secondaryText)
            }
            #if os(macOS)
            .buttonStyle(MacSettingsButtonStyle())
            #else
            .buttonStyle(.arcaPress)
            #endif
            .disabled(isWorking)
            #endif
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
                #if os(macOS)
                .buttonStyle(MacSettingsButtonStyle())
                #else
                .buttonStyle(.arcaPress)
                #endif
                #if os(macOS)
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                #else
                .font(ConnectorStyle.actionFont)
                #endif
                .foregroundStyle(ConnectorStyle.accent)
                #if os(macOS)
                .alignmentGuide(.trailing) { $0[.leading] }
                #endif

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
                #if os(macOS)
                .buttonStyle(MacSettingsButtonStyle())
                #else
                .buttonStyle(.arcaPress)
                #endif
                #if os(macOS)
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                #else
                .font(ConnectorStyle.actionFont)
                #endif
                .foregroundStyle(ConnectorStyle.secondaryText)
                .opacity(isConnected ? 1 : 0.5)
                .disabled(!isConnected || isExporting)
                #if os(macOS)
                .alignmentGuide(.trailing) { $0[.leading] }
                #endif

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
                #if os(macOS)
                .buttonStyle(MacSettingsButtonStyle())
                #else
                .buttonStyle(.arcaPress)
                #endif
                #if os(macOS)
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                #else
                .font(ConnectorStyle.actionFont)
                #endif
                .foregroundStyle(ConnectorStyle.secondaryText)
                .opacity(isConnected ? 1 : 0.5)
                .disabled(!isConnected || isImporting)
                #if os(macOS)
                .alignmentGuide(.trailing) { $0[.leading] }
                #endif
            }
        } detail: {
            if isConnected {
                Text(vaultPath)
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .regular)
                    #else
                    .font(ConnectorStyle.captionFont)
                    #endif
                    .foregroundStyle(ConnectorStyle.secondaryText)
                    .lineLimit(1)
            }
        }
    }
}

#if os(macOS)

private struct MembaseConnectorRow: View {
    let isImporting: Bool
    let resultText: String?
    let onImport: () -> Void

    var body: some View {
        LocalConnectorCard(
            symbol: "brain.head.profile",
            title: "membase",
            status: L("읽기 전용", "Read-only"),
            statusColor: ConnectorStyle.secondary,
            resultText: resultText
        ) {
            Button(action: onImport) {
                HStack(spacing: 6) {
                    if isImporting {
                        ProgressView().controlSize(.mini)
                    } else {
                        Image(systemName: "arrow.down.doc")
                    }
                    Text(L("기억 가져오기", "Import memory"))
                }
                #if os(macOS)
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                #else
                .font(ConnectorStyle.actionFont)
                #endif
                .foregroundStyle(ConnectorStyle.secondaryText)
            }
            #if os(macOS)
            .buttonStyle(MacSettingsButtonStyle())
            #else
            .buttonStyle(.arcaPress)
            #endif
            .disabled(isImporting)
        } detail: {
            EmptyView()
        }
    }
}
#endif

#if os(macOS)
/// Points ARCA at one Notion database and shows whether the whole chain works.
///
/// "연결 확인" exists because three separate things have to be true before a
/// meeting can update a row — token in ~/.arca/connections.json, a parseable
/// database id, and the database actually shared with the integration in Notion —
/// and all three fail the same silent way after the fact.
private struct NotionDBConnectorRow: View {
    @Binding var databaseRef: String
    @Binding var autoSync: Bool
    let isChecking: Bool
    let resultText: String?
    let onCommitReference: () -> Void
    let onToggleAutoSync: () -> Void
    let onCheck: () -> Void

    private var isConfigured: Bool {
        !databaseRef.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        LocalConnectorCard(
            symbol: "tablecells.fill",
            title: "Notion DB",
            status: isConfigured ? (autoSync ? "자동 업데이트 켜짐" : "연결됨 · 자동 업데이트 꺼짐") : "연결 전",
            statusColor: isConfigured ? (autoSync ? ConnectorStyle.connected : ConnectorStyle.secondary) : ConnectorStyle.secondary,
            resultText: resultText
        ) {
            VStack(alignment: .trailing, spacing: 8) {
                Toggle("회의 후 자동 업데이트", isOn: $autoSync)
                    .toggleStyle(.switch)
                    #if os(macOS)
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                    #else
                    .font(ConnectorStyle.actionFont)
                    #endif
                    .foregroundStyle(ConnectorStyle.secondaryText)
                    .disabled(!isConfigured)
                    .onChange(of: autoSync) { _, _ in onToggleAutoSync() }
                    #if os(macOS)
                    .alignmentGuide(.trailing) { $0[.leading] }
                    #endif

                Button(action: onCheck) {
                    HStack(spacing: 6) {
                        if isChecking {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: "checkmark.seal")
                        }
                        Text("연결 확인하기")
                    }
                }
                #if os(macOS)
                .buttonStyle(MacSettingsButtonStyle())
                #else
                .buttonStyle(.arcaPress)
                #endif
                #if os(macOS)
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                #else
                .font(ConnectorStyle.actionFont)
                #endif
                .foregroundStyle(ConnectorStyle.accent)
                .opacity(isConfigured ? 1 : 0.5)
                .disabled(!isConfigured || isChecking)
                #if os(macOS)
                .alignmentGuide(.trailing) { $0[.leading] }
                #endif
            }
        } detail: {
            // Saved on every edit, not just on Enter — a pasted URL the user
            // clicks away from must not be lost.
            TextField(L("Notion 데이터베이스 주소를 붙여넣어 주세요", "Paste a Notion database URL"), text: $databaseRef)
                .macSettingsField(L("Notion 데이터베이스 주소를 붙여넣어 주세요", "Paste a Notion database URL"))
                #if os(macOS)
                .arcaTypography(size: 13, lineHeight: 18, weight: .regular)
                #else
                .font(ConnectorStyle.captionFont)
                #endif
                .foregroundStyle(ConnectorStyle.secondaryText)
                .onSubmit(onCommitReference)
                .onChange(of: databaseRef) { _, _ in onCommitReference() }
                .frame(maxWidth: .infinity)
        }
    }
}
#endif

private struct LocalConnectorCard<Actions: View, Detail: View>: View {
    let symbol: String
    let title: String
    let status: String
    let statusColor: Color
    let resultText: String?
    @ViewBuilder let actions: () -> Actions
    @ViewBuilder let detail: () -> Detail

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 8) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .top, spacing: 12) { identity; Spacer(minLength: 12); actions() }
                VStack(alignment: .leading, spacing: 12) { identity; actions() }
            }
            detail().padding(.leading, 38)
            if let resultText {
                Text(resultText).arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(resultText.contains("필요") || resultText.contains("실패") ? ConnectorStyle.warning : ConnectorStyle.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 38)
            }
        }
        .padding(.vertical, 6)
        .buttonStyle(MacSettingsButtonStyle())
        #else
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
        #if os(macOS)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 14))
        #else
        .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 14))
        #endif
        #endif
    }

    #if os(macOS)
    private var identity: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: symbol).font(.system(size: 20))
                .foregroundStyle(statusColor).frame(width: 26)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                Text(status).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(statusColor)
            }
        }
    }
    #endif
}

#if os(macOS)
private struct MacConnectorsPage<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        List {
            ForEach(sections: content()) { section in
                Section {
                    ForEach(section.content) { row in
                        let isFirst = row.id == section.content.first?.id
                        let isLast = row.id == section.content.last?.id
                        card(section, row: row, isFirst: isFirst, isLast: isLast)
                            .frame(maxWidth: 760)
                            .frame(maxWidth: .infinity)
                            .listRowBackground(Color.clear)
                            .listRowSeparator(.hidden)
                            .listRowInsets(EdgeInsets(top: isFirst ? 9 : 0, leading: 18,
                                bottom: isLast ? 9 : 0, trailing: 18))
                    }
                }
                .listSectionSeparator(.hidden)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        .foregroundStyle(ArcaTheme.ink)
        .tint(ArcaTheme.ember)
        .font(ArcaFont.font(15))
        .buttonStyle(MacSettingsButtonStyle())
        .toggleStyle(.switch)
    }

    private func card(_ section: SectionConfiguration, row: Subview, isFirst: Bool, isLast: Bool) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            if isFirst, !section.header.isEmpty {
                section.header
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .accessibilityAddTraits(.isHeader)
            }
            if !isFirst {
                Rectangle().fill(ArcaTheme.line).frame(height: 1).accessibilityHidden(true)
            }
            MacSettingsRow { row }
            if isLast, !section.footer.isEmpty {
                section.footer
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 18)
        .padding(.top, isFirst ? 18 : 0)
        .padding(.bottom, isLast ? 18 : 0)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(ArcaTheme.surface, in: UnevenRoundedRectangle(
            topLeadingRadius: isFirst ? 26 : 0, bottomLeadingRadius: isLast ? 26 : 0,
            bottomTrailingRadius: isLast ? 26 : 0, topTrailingRadius: isFirst ? 26 : 0, style: .continuous))
    }
}

private struct MacConnectorsSummary: View {
    let isSyncing: Bool
    let connectedCount: Int
    let summary: String
    let error: String?
    let onSync: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) { title; Spacer(minLength: 12); syncButton }
                VStack(alignment: .leading, spacing: 12) { title; syncButton }
            }
            if !summary.isEmpty {
                Text(summary).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            }
            Text(L("\(connectedCount)개 연결했어요. 가져온 내용은 기억에 저장돼요.",
                   "\(connectedCount) connected. What comes in is saved to memory."))
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            if let error {
                Text(error).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .buttonStyle(MacSettingsButtonStyle())
    }

    private var title: some View {
        Text(L("Arca가 미리 알아야 할 서비스를 연결해요.", "Connect the services Arca should know about."))
            .arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var syncButton: some View {
        Button(action: onSync) {
            HStack(spacing: 8) {
                if isSyncing { ProgressView().controlSize(.small) }
                else { Image(systemName: "arrow.triangle.2.circlepath") }
                Text(isSyncing ? L("동기화하는 중이에요", "Syncing") : L("지금 동기화하기", "Sync now"))
            }
        }
        .disabled(isSyncing)
    }
}

private struct MacConnectorBatchHeader: View {
    let allSelected: Bool
    let selectedCount: Int
    let isBusy: Bool
    let isEmpty: Bool
    let onSelectAll: () -> Void
    let onConnect: () -> Void

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { actions }
            VStack(alignment: .leading, spacing: 12) { actions }
        }
        .buttonStyle(MacSettingsButtonStyle())
    }

    @ViewBuilder private var actions: some View {
        Button(action: onSelectAll) {
            Label(L("모두 선택", "Select all"), systemImage: allSelected ? "checkmark.square.fill" : "square")
        }
        .disabled(isEmpty)
        Button(action: onConnect) {
            HStack(spacing: 8) {
                if isBusy { ProgressView().controlSize(.small) }
                else { Image(systemName: "link.badge.plus") }
                Text(L("선택한 \(selectedCount)개 연결하기", "Connect selected (\(selectedCount))"))
            }
        }
        .disabled(selectedCount == 0 || isBusy)
    }
}
#endif

#if DEBUG && os(macOS)
extension ConnectorsView {
    @MainActor static func presentationFixture(_ state: String) -> some View {
        MacConnectorsPage {
            Section {
                MacConnectorsSummary(isSyncing: state == "busy", connectedCount: state == "empty" ? 0 : 2,
                    summary: state == "long" ? "A synthetic workspace with a long connection summary that wraps across multiple lines." : "",
                    error: state == "error" ? "Synthetic connection failed. Please try again after checking the service." : nil,
                    onSync: {})
            }
            if state == "local" || state == "korean" {
                Section(L("기타 커넥터", "Other connectors")) {
                    ObsidianConnectorRow(vaultPath: "", isExporting: false, isImporting: false,
                        resultText: nil, onChooseFolder: {}, onExport: {}, onImport: {})
                    MembaseConnectorRow(isImporting: true, resultText: nil, onImport: {})
                    NotionDBConnectorRow(databaseRef: .constant("https://example.invalid/synthetic-database"),
                        autoSync: .constant(true), isChecking: false,
                        resultText: "연결 실패: 예시 데이터베이스에 접근할 수 없어요. 공유 설정을 확인해 주세요.",
                        onCommitReference: {}, onToggleAutoSync: {}, onCheck: {})
                }
            } else {
                Section(L("Composio 커넥터", "Composio connectors")) {
                    MacConnectorBatchHeader(allSelected: state == "busy", selectedCount: state == "empty" ? 0 : 2,
                        isBusy: state == "busy", isEmpty: false, onSelectAll: {}, onConnect: {})
                    ForEach(Array(ConnectorHub.catalog.prefix(3).enumerated()), id: \.offset) { index, connector in
                        ConnectorRow(connector: state == "long" && index == 1
                            ? ConnectorInfo(slug: "SYNTHETIC", displayName: "A synthetic connector with a very long workspace and service name",
                                shortName: "Synthetic", symbol: "link", toolkitSlug: "slack", brandColor: ArcaTheme.surface2)
                            : connector, accountId: state == "empty" ? nil : (index == 0 ? "synthetic-00000000" : nil),
                            identity: nil, isSelected: index == 1, isPending: state == "busy" && index == 2,
                            isConnecting: state == "busy" && index == 1, isPulling: state == "busy" && index == 0,
                            onSelect: {}, onConnect: {}, onPull: {})
                    }
                }
            }
        }
    }
}
#endif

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
