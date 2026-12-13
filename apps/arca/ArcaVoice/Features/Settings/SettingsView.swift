import SwiftUI
import ArcaVoiceKit
#if os(macOS)
import AppKit
#endif

enum SettingsStatusColor {
    static let success = Color.adaptive(light: 0x237A3B, dark: 0x52DB73)
}

struct SettingsView: View {
    #if os(macOS)
    @AppStorage(MacAppearance.defaultsKey) private var appearance: MacAppearance = .system
    #endif
    @State private var language = ArcaLanguage.shared
    @AppStorage("ownerName") private var ownerName = "Me"
    @AppStorage("transcribeLocale") private var localeID = "auto"
    @AppStorage("autoObsidianExport") private var autoObsidianExport = true
    @AppStorage("autoRosterCapture") private var autoRosterCapture = true
    @AppStorage("chatHotkey") private var chatHotkey = "rightCommand"
    @AppStorage("chatModel") private var chatModel = "claude-sonnet-5"
    @AppStorage("autonomyLevel") private var autonomyRaw = AutonomyLevel.readOnly.rawValue
    @AppStorage("notchStyle") private var notchStyle = "cozy"
    @AppStorage("ambientHarvest") private var ambientHarvest = true
    @AppStorage("slackMentionHandles") private var slackMentionHandles = ""
    @AppStorage("slackSelfNames") private var slackSelfNames = ""
    @AppStorage("vitalsEnabled") private var vitalsEnabled = true
    @AppStorage("vitalsPollMinutes") private var vitalsPollMinutes = 10
    @AppStorage("vitalsWriteToHealth") private var vitalsWriteToHealth = true
    @AppStorage(VitalsEngine.relayConsentKey) private var vitalsRelayDestination = ""
    @AppStorage(MorningNotifier.enabledKey) private var morningBriefEnabled = false
    @AppStorage(MorningNotifier.hourKey) private var morningBriefHour = 8
    @AppStorage("nightlyObsidianDigest") private var nightlyDigest = true
    @AppStorage("nightlyDigestHour") private var nightlyDigestHour = 21
    @State private var connectorHub = ConnectorHub()
    #if os(macOS)
    @State private var permissionCoach = MacPermissionCoach.shared
    #endif
    @State private var connectingSlug: String?
    @State private var composioKey = ""
    @State private var composioUserId = ""
    @AppStorage("dayTrackerEnabled") private var dayTrackerEnabled = false
    @AppStorage("dayTrackerSnapshots") private var dayTrackerSnapshots = false
    @AppStorage("dayTrackerIntervalMin") private var dayTrackerIntervalMin = 5
    @AppStorage("dayTrackerDigestHour") private var dayTrackerDigestHour = 21
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "system"
    @AppStorage(DocumentVault.defaultsKey) private var documentVaultPath = ""
    @State private var emailRecipient = ""
    @State private var obsidianVaultPath = ""
    @State private var accounts: [ArcaAccount] = []
    @State private var currentAccount = AccountStore.current()
    @State private var showingAddAccount = false
    @State private var newAccountName = ""
    @State private var newAccountEmail = ""
    @State private var accountNotice: String?
    @State private var openAIKey = ""
    @State private var elevenLabsKey = ""
    @State private var anthropicKey = ""
    @State private var transcriptionEngine = EngineFactory.transcriptionEngine
    @State private var saved = false

    var body: some View {
        Group {
        #if os(macOS)
        MacSettingsPage { fullSections }
        #else
        Form {
            #if os(iOS)
            simpleSections.listRowBackground(ArcaTheme.surface)
            #else
            fullSections
            #endif
        }
        .formStyle(.grouped)
        #if os(iOS)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        #elseif os(macOS)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        #endif
        #endif
        }
        .navigationTitle(L("설정", "Settings"))
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        #if os(macOS)
        .frame(minWidth: 440, minHeight: 400)
        #endif
        .onAppear {
            reloadAccounts()
            loadScopedSettings()
            openAIKey = KeychainStore.get(.openAI) ?? ""
            elevenLabsKey = KeychainStore.get(.elevenLabs) ?? ""
            // Only a key the user typed — never the ARCA Cloud grant, which "키 저장"
            // would otherwise save as an Anthropic key and break every call.
            anthropicKey = KeychainStore.get(.anthropic) ?? ""
        }
        .alert(L("계정 추가", "Add account"), isPresented: $showingAddAccount) {
            TextField(L("이름", "Name"), text: $newAccountName)
            TextField(L("이메일(선택)", "Email (optional)"), text: $newAccountEmail)
            Button(L("추가", "Add")) { addAccount() }
            Button(L("취소", "Cancel"), role: .cancel) { }
        } message: {
            Text(L("새 계정은 따로 저장돼요. 지금 데이터와 키는 그대로 남아요.",
                   "A new account is stored separately. Your current data and keys stay as they are."))
        }
    }

    #if os(macOS)
    private var permissionsSection: some View {
        Section {
            ForEach(MacPermission.allCases) { permission in
                let granted = permission.isGranted
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 10) {
                        Image(systemName: granted ? "checkmark.circle.fill" : "exclamationmark.circle")
                            .foregroundStyle(granted ? SettingsStatusColor.success : ArcaTheme.o1)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(permission.title)
                            Text(granted ? L("허용됨", "Allowed") : L("허용이 필요해요", "Needs access"))
                                #if os(macOS)
                                .arcaTypography(size: 13, lineHeight: 18)
                                #else
                                .font(.caption)
                                #endif
                                .foregroundStyle(granted ? SettingsStatusColor.success : ArcaTheme.o1)
                        }
                        Spacer()
                        if !granted {
                            Button(permission.acceptsAppDrop
                                   ? L("끌어서 허용하기", "Allow by dragging")
                                   : L("설정 열기", "Open Settings")) {
                                permissionCoach.begin(permission)
                            }
                            #if os(macOS)
                            .buttonStyle(MacSettingsButtonStyle())
                            #else
                            .buttonStyle(.borderedProminent)
                            #endif
                            #if os(macOS)
                            .controlSize(.regular)
                            #else
                            .controlSize(.small)
                            #endif
                        }
                    }
                    Text(permission.why)
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 18)
                        #else
                        .font(.caption)
                        #endif
                        #if os(macOS)
                        .foregroundStyle(ArcaTheme.dim)
                        #else
                        .foregroundStyle(.secondary)
                        #endif
                        .fixedSize(horizontal: false, vertical: true)

                    if permissionCoach.grantedJustNow == permission,
                       permission.needsRelaunchAfterGrant {
                        HStack(spacing: 8) {
                            Text(L("허용했어요. 다시 시작하면 적용돼요.",
                                   "Allowed. Restart Arca to apply it."))
                                #if os(macOS)
                                .arcaTypography(size: 13, lineHeight: 18)
                                #else
                                .font(.caption)
                                #endif
                                .foregroundStyle(SettingsStatusColor.success)
                                .fixedSize(horizontal: false, vertical: true)
                            Button(L("다시 시작하기", "Restart")) { permissionCoach.relaunch() }
                                #if os(macOS)
                                .controlSize(.regular)
                                #else
                                .controlSize(.small)
                                #endif
                        }
                    }
                }
                .padding(.vertical, 2)
            }
        } header: {
            Text(L("권한", "Permissions"))
        } footer: {
            Text(L("Arca가 설정 창을 열고 아이콘을 띄워요. 아이콘을 목록으로 끌어다 놓으면 끝이에요.",
                   "Arca opens the right Settings pane and shows its icon. Drag the icon into the list and you're done."))
        }
    }
    #endif
    /// macOS permissions, with a way to actually grant them.
    ///
    /// The failure this fixes: the Screen Recording and Accessibility panes make
    /// you click `+`, then find the app in a file picker that opens somewhere
    /// unhelpful. Everyone gets stuck there. So ARCA opens the exact pane and
    /// floats its own icon over it to drag straight into the list.
    /// Which engine finishes a recording — the single biggest lever on cost.
    ///
    /// Transcription dwarfs everything else on the bill: summaries run to a few
    /// cents a meeting, while an hour of two-channel audio is two billable hours
    /// every single time. The device can do that part for nothing, so the free
    /// engine is the default and paying is a deliberate choice for diarization.
    private var transcriptionEngineSection: some View {
        Section {
            Picker(L("받아쓰기 엔진", "Transcription engine"), selection: $transcriptionEngine) {
                ForEach(TranscriptionEngine.allCases) { engine in
                    Text(engine.title).tag(engine)
                }
            }
            #if os(macOS)
            .macSettingsPicker(L("받아쓰기 엔진", "Transcription engine"), value: transcriptionEngine.title)
            #endif
            .pickerStyle(.inline)
            .labelsHidden()
            .onChange(of: transcriptionEngine) { _, engine in
                EngineFactory.transcriptionEngine = engine
            }

            Text(transcriptionEngine.detail)
                #if os(macOS)
                .arcaTypography(size: 13, lineHeight: 18)
                #else
                .font(.caption)
                #endif
                #if os(macOS)
                .foregroundStyle(ArcaTheme.dim)
                #else
                .foregroundStyle(.secondary)
                #endif
                .fixedSize(horizontal: false, vertical: true)

            if transcriptionEngine == .cloudDiarized, !EngineFactory.hasFinalPassKey {
                Label(L("인터넷에 연결되면 이 엔진이 자동으로 켜져요.",
                        "This engine turns on by itself once you're online."),
                      systemImage: "exclamationmark.triangle.fill")
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18)
                    #else
                    .font(.caption)
                    #endif
                    .foregroundStyle(ArcaTheme.o1)
            }
        } header: {
            Text(L("받아쓰기", "Transcription"))
        } footer: {
            Text(L("녹음하는 동안에는 기기에서 무료로 받아써요. 인터넷이 없어도 돼요. 여기서는 녹음이 끝난 뒤 다듬는 방식을 골라요.",
                   "While recording, Arca transcribes on this device for free, even offline. Here you pick how it finishes after the recording ends."))
        }
    }


    /// Connectors, inline.
    ///
    /// They used to live only behind a `NavigationLink` push, and the pushed
    /// screen has a history of collapsing to zero height on macOS — so the honest
    /// answer to "did I connect anything?" was invisible from the one screen where
    /// people look for it. Now the state and the connect buttons are right here,
    /// and the full screen stays available for bulk actions.
    private var connectorsSection: some View {
        Section {
            if !connectorHub.isConfigured {
                VStack(alignment: .leading, spacing: 8) {
                    Label(L("Composio 키를 넣으면 커넥터를 연결할 수 있어요",
                            "Add a Composio key to link connectors"),
                          systemImage: "exclamationmark.triangle.fill")
                        #if os(macOS)
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                        #else
                        .font(.callout.weight(.semibold))
                        #endif
                        .foregroundStyle(ArcaTheme.o1)
                    Text(L("아래에 키와 사용자 ID를 넣어주세요. 맥에서는 ~/.arca/connections.json 파일이 있으면 자동으로 읽어요.",
                           "Enter a key and user ID below. On the Mac, Arca reads ~/.arca/connections.json automatically."))
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 18)
                        #else
                        .font(.caption)
                        #endif
                        #if os(macOS)
                        .foregroundStyle(ArcaTheme.dim)
                        #else
                        .foregroundStyle(.secondary)
                        #endif
                        .fixedSize(horizontal: false, vertical: true)
                }
                SecureField(L("Composio API 키", "Composio API key"), text: $composioKey)
                #if os(macOS)
                .macSettingsField(L("Composio API 키", "Composio API key"))
                #endif
                TextField(L("Composio 사용자 ID", "Composio user ID"), text: $composioUserId)
                #if os(macOS)
                .macSettingsField(L("Composio 사용자 ID", "Composio user ID"))
                #endif
                Button(L("키 저장하기", "Save key")) {
                    saveComposioCredentials()
                }
                .disabled(composioKey.trimmingCharacters(in: .whitespaces).isEmpty
                          || composioUserId.trimmingCharacters(in: .whitespaces).isEmpty)
            }

            ForEach(ConnectorHub.catalog) { connector in
                HStack(spacing: 10) {
                    Image(systemName: connector.symbol)
                        .frame(width: 20)
                        #if os(macOS)
                        .foregroundStyle(connectorHub.accounts[connector.slug] != nil
                                         ? SettingsStatusColor.success : ArcaTheme.dim)
                        #else
                        .foregroundStyle(connectorHub.accounts[connector.slug] != nil
                                         ? SettingsStatusColor.success : .secondary)
                        #endif
                    VStack(alignment: .leading, spacing: 1) {
                        Text(connector.displayName)
                        Text(connectorHub.accounts[connector.slug] != nil
                             ? L("연결됨", "Connected")
                             : L("미연결", "Not connected"))
                            #if os(macOS)
                            .arcaTypography(size: 13, lineHeight: 18)
                            #else
                            .font(.caption)
                            #endif
                            #if os(macOS)
                            .foregroundStyle(connectorHub.accounts[connector.slug] != nil
                                             ? SettingsStatusColor.success : ArcaTheme.dim)
                            #else
                            .foregroundStyle(connectorHub.accounts[connector.slug] != nil
                                             ? SettingsStatusColor.success : .secondary)
                            #endif
                    }
                    Spacer()
                    if connectorHub.accounts[connector.slug] == nil {
                        Button(L("연결하기", "Connect")) {
                            connectFromSettings(connector)
                        }
                        #if os(macOS)
                        .buttonStyle(MacSettingsButtonStyle())
                        #else
                        .buttonStyle(.bordered)
                        #endif
                        #if os(macOS)
                        .controlSize(.regular)
                        #else
                        .controlSize(.small)
                        #endif
                        .disabled(!connectorHub.isConfigured || connectingSlug == connector.slug)
                    } else {
                        Image(systemName: "checkmark.circle.fill")
                            #if os(macOS)
                            .foregroundStyle(SettingsStatusColor.success)
                            #else
                            .foregroundStyle(SettingsStatusColor.success)
                            #endif
                    }
                }
            }

            NavigationLink {
                #if os(macOS)
                ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).macProfileDestination()
                #else
                ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark()
                #endif
            } label: {
                #if os(macOS)
                MacSettingsNavigationLabel(title: L("커넥터 모두 보기 (가져오기·Obsidian·membase)",
                    "See all connectors (import, Obsidian, membase)"), symbol: "app.connected.to.app.below.fill")
                #else
                Label(L("커넥터 모두 보기 (가져오기·Obsidian·membase)",
                        "See all connectors (import, Obsidian, membase)"),
                      systemImage: "app.connected.to.app.below.fill")
                #endif
            }
        } header: {
            Text(L("커넥터", "Connectors"))
        } footer: {
            Text(connectorFooter)
        }
        .task { await connectorHub.refresh() }
    }

    private var connectorFooter: String {
        if let error = connectorHub.lastError {
            return error
        }
        let count = connectorHub.accounts.count
        return L("\(count)개 연결했어요. 연결하면 Arca가 Gmail, 캘린더, Slack 내용을 미리 알고 있어요. 애플 건강과 Obsidian은 전체 화면에서 연결해요.",
                 "\(count) connected. Once linked, Arca already knows your mail, calendar and Slack. Connect Apple Health and Obsidian from the full screen.")
    }

    private func saveComposioCredentials() {
        let key = composioKey.trimmingCharacters(in: .whitespacesAndNewlines)
        let userId = composioUserId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty, !userId.isEmpty else { return }
        try? KeychainStore.set(key, for: .composio)
        AccountDefaults.set(userId, for: "composioUserId")
        composioKey = ""
        Task { await connectorHub.refresh() }
    }

    private func connectFromSettings(_ connector: ConnectorInfo) {
        guard connectingSlug == nil else { return }
        connectingSlug = connector.slug
        Task {
            defer { connectingSlug = nil }
            do {
                let url = try await connectorHub.connectURL(for: connector.slug)
                #if os(macOS)
                NSWorkspace.shared.open(url)
                #else
                await UIApplication.shared.open(url)
                #endif
                // OAuth completes in a browser, so poll until the account appears.
                for _ in 0..<40 {
                    try? await Task.sleep(for: .seconds(3))
                    await connectorHub.refresh()
                    if connectorHub.accounts[connector.slug] != nil { return }
                }
            } catch {
                // `lastError` on the hub already carries it into the footer.
            }
        }
    }

    #if os(macOS)
    /// The evening pass. On by default — the whole point is that context keeps
    /// accumulating without the user remembering to ask for it.
    private var nightlyDigestSection: some View {
        Section {
            Toggle(L("매일 저녁 옵시디언에 하루 정리", "Nightly Obsidian digest"),
                   isOn: $nightlyDigest)
            Picker(L("정리 시각", "Digest time"), selection: $nightlyDigestHour) {
                ForEach(18...23, id: \.self) { hour in
                    Text(L("\(hour)시", "\(hour):00")).tag(hour)
                }
            }
            #if os(macOS)
            .macSettingsPicker(L("정리 시각", "Digest time"), value: L("\(nightlyDigestHour)시", "\(nightlyDigestHour):00"))
            #endif
            .disabled(!nightlyDigest)
            Button(L("지금 정리하기", "Run now")) {
                guard let context = AppServices.shared.container?.mainContext else { return }
                Task { await NightlyDigest.shared.runNow(context: context) }
            }
            .disabled(NightlyDigest.shared.isRunning)
            if let result = NightlyDigest.shared.lastResult {
                Text(result)
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18)
                    #else
                    .font(.caption)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .foregroundStyle(.secondary)
                    #endif
                    .fixedSize(horizontal: false, vertical: true)
            }
        } header: {
            Text(L("하루 정리", "Daily digest"))
        } footer: {
            Text(L("워치, 아이폰, 맥에서 녹음한 회의록을 모두 옵시디언에 모아요. 하루가 끝나면 여러 회의에서 찾은 인사이트도 함께 정리해요. 회의록 하나하나는 녹음이 끝나면 바로 보내요.",
                   "Collects every note from your Watch, iPhone and Mac in Obsidian. At the end of the day, it adds insights across your meetings. Each note goes out as soon as its recording ends."))
        }
        .onChange(of: nightlyDigest) { _, value in NightlyDigest.shared.setEnabled(value) }
        .onChange(of: nightlyDigestHour) { _, _ in NightlyDigest.shared.refreshSettings() }
    }
    #endif

    /// Body + focus tracking. The footer states plainly where the data goes,
    /// because "health app that quietly uploads your heart data" is the thing a
    /// user is right to be suspicious of.
    private var vitalsSection: some View {
        Section {
            Toggle(L("바이탈 추적 (몰입 준비도·수면·스트레스)",
                     "Vitals tracking (readiness, sleep, stress)"),
                   isOn: $vitalsEnabled)
            Picker(L("측정 간격", "Reading interval"), selection: $vitalsPollMinutes) {
                Text(L("5분", "5 min")).tag(5)
                Text(L("10분", "10 min")).tag(10)
                Text(L("30분", "30 min")).tag(30)
            }
            #if os(macOS)
            .macSettingsPicker(L("측정 간격", "Reading interval"), value: L("\(vitalsPollMinutes)분", "\(vitalsPollMinutes) min"))
            #endif
            .disabled(!vitalsEnabled)
            #if os(iOS)
            Toggle(L("말로 기록한 식사를 애플 건강에 쓰기", "Write meals I log by voice to Apple Health"),
                   isOn: $vitalsWriteToHealth)
                .disabled(!vitalsEnabled)
            Button(L("건강 권한 다시 요청하기", "Ask for Health access again")) {
                Task { await VitalsEngine.shared.requestPermission() }
            }
            .disabled(!vitalsEnabled)
            #endif
            if let destination = VitalsEngine.configuredRelayScope {
                Toggle(L("GitHub로 기기 간 바이탈 동기화", "Sync vitals across devices through GitHub"),
                       isOn: Binding(get: { vitalsRelayDestination == destination }, set: { enabled in
                           guard VitalsEngine.configuredRelayScope == destination else { return }
                           vitalsRelayDestination = enabled ? destination : ""
                           if enabled { RelaySync.shared.scheduleSync() }
                       }))
                    .disabled(!vitalsEnabled)
            }
            Toggle(L("아침 브리핑 알림", "Morning brief notification"), isOn: $morningBriefEnabled)
            Picker(L("알림 시각", "Brief time"), selection: $morningBriefHour) {
                ForEach(5...11, id: \.self) { hour in
                    Text(L("\(hour)시", "\(hour):00")).tag(hour)
                }
            }
            #if os(macOS)
            .macSettingsPicker(L("알림 시각", "Brief time"), value: L("\(morningBriefHour)시", "\(morningBriefHour):00"))
            #endif
            .disabled(!morningBriefEnabled)
        } header: {
            Text(L("바이탈", "Vitals"))
        } footer: {
            Text(currentAccount.id == ArcaVoiceApp.activeAccountId
                 ? vitalsFooterText
                 : L("계정을 바꾸려면 Arca를 다시 시작하세요. 그때까지 바이탈 설정과 동기화가 멈춰요.",
                     "Restart Arca to switch accounts. Vitals settings and sync are paused until then."))
        }
        .disabled(currentAccount.id != ArcaVoiceApp.activeAccountId)
        .onChange(of: vitalsEnabled) { _, value in VitalsEngine.shared.setEnabled(value) }
        .onChange(of: vitalsPollMinutes) { _, _ in VitalsEngine.shared.applySettings() }
        .onChange(of: vitalsWriteToHealth) { _, _ in VitalsEngine.shared.applySettings() }
        .onChange(of: morningBriefEnabled) { _, _ in Task { await MorningNotifier.reschedule() } }
        .onChange(of: morningBriefHour) { _, _ in Task { await MorningNotifier.reschedule() } }
    }

    private var vitalsFooterText: String {
        L("이 옵션은 기기마다 기본으로 꺼져 있고 이 계정에 설정된 저장소에만 적용돼요. 켜면 심박 변이도 측정값, 수면 요약, 집중 기록, 식사 기록 등 최근 건강 기록을 이 앱에 설정한 GitHub 저장소로 보내고 받아요. 저장소가 비공개이고 본인이 관리하는 경우에만 켜 주세요. 옵션을 꺼도 이미 보낸 기록은 저장소의 변경 이력에 남을 수 있어요.",
          "This is off by default on each device and applies only to this account and its configured repository. If you turn it on, Arca sends and receives recent health records, including individual HRV readings, sleep summaries, focus records and meal entries through the GitHub repository configured for this app. Enable it only for a private repository you control. Turning it off does not remove previously synced data from the repository's history.")
    }

    private var chatProjectSyncSection: some View {
        let store = ChatProjectsStore.shared
        let repo = store.relayRepository
        return Section {
            Toggle(L("채팅 프로젝트 동기화", "Sync chat projects"), isOn: Binding(
                get: { repo.map { store.allowsRelay(to: $0) } ?? false },
                set: { store.setProjectSync($0) }
            ))
            .disabled(repo == nil)
        } footer: {
            if let repo {
                Text(L("프로젝트 이름과 이미 동기화한 채팅의 제목 및 배치를 \(repo) 저장소에 저장해요. 끄면 이전에 올린 데이터는 남아요.",
                       "Stores project names and titles and placements for already-synced chats in \(repo). Turning this off stops future sync; it does not remove data already uploaded."))
            } else {
                Text(L("이 계정에 동기화 저장소가 설정되어 있지 않아요. 위의 동기화에서 연결하세요.", "No sync repository is configured for this account. Connect one under Sync above."))
            }
        }
    }

    /// Everything, as it always was — the Mac, and 고급 설정 on the phone.
    @ViewBuilder private var fullSections: some View {
            accountSection
            Section {
                NavigationLink {
                    SyncSettingsView()
                        #if os(macOS)
                        .macProfileDestination()
                        #endif
                } label: {
                    SyncSettingsRowLabel()
                }
                .accessibilityIdentifier("settings.sync")
            } header: {
                Text(L("동기화", "Sync"))
            }
            chatProjectSyncSection
            #if os(macOS)
            Section {
                NavigationLink { AIAccountView().macProfileDestination() } label: {
                    MacSettingsNavigationLabel(title: L("AI 계정", "AI account"), symbol: "sparkles")
                }
            }

            Section(L("외관", "Appearance")) {
                Picker(L("외관", "Appearance"), selection: $appearance) {
                    ForEach(MacAppearance.allCases) { choice in
                        Text(choice.title).tag(choice)
                    }
                }
                #if os(macOS)
                .macSettingsPicker(L("외관", "Appearance"), value: appearance.title)
                #endif
                .onChange(of: appearance) { _, value in value.apply() }
            }
            #endif

            Section {
                NavigationLink {
                    #if os(macOS)
                    ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).macProfileDestination()
                    #else
                    ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark()
                    #endif
                } label: {
                    #if os(macOS)
                    MacSettingsNavigationLabel(title: L("커넥터", "Connectors"), symbol: "app.connected.to.app.below.fill")
                    #else
                    Label(L("커넥터", "Connectors"), systemImage: "app.connected.to.app.below.fill")
                    #endif
                }
                NavigationLink {
                    #if os(macOS)
                    SkinsView().background(ArcaTheme.bg.ignoresSafeArea()).macProfileDestination()
                    #else
                    SkinsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark()
                    #endif
                } label: {
                    #if os(macOS)
                    MacSettingsNavigationLabel(title: L("스킨", "Skins"), symbol: "paintpalette.fill")
                    #else
                    Label(L("스킨", "Skins"), systemImage: "paintpalette.fill")
                    #endif
                }
                NavigationLink {
                    BrainView().analyticsScreen("메모리").analyticsPrivate().background(ArcaTheme.bg.ignoresSafeArea())
                        #if os(iOS)
                        .arcaLegacyDark()
                        #endif
                    #if os(macOS)
                    .macProfileDestination(placement: .leadingOverlay)
                    #endif
                } label: {
                    #if os(macOS)
                    MacSettingsNavigationLabel(title: L("메모리 브레인", "Memory Brain"), symbol: "brain.head.profile")
                    #else
                    Label(L("메모리 브레인", "Memory Brain"), systemImage: "brain.head.profile")
                    #endif
                }
                NavigationLink {
                    StorageSettingsView()
                    #if os(macOS)
                    .macProfileDestination()
                    #endif
                } label: {
                    #if os(macOS)
                    MacSettingsNavigationLabel(title: L("저장 공간", "Storage"), symbol: "internaldrive")
                    #else
                    Label(L("저장 공간", "Storage"), systemImage: "internaldrive")
                    #endif
                }
                #if os(macOS)
                Toggle(isOn: Binding(
                    get: { UserDefaults.standard.object(forKey: FloatingCompanionController.enabledKey) as? Bool ?? true },
                    set: { AppServices.shared.setFloatingCompanion(enabled: $0) })) {
                    Label(L("화면에 Arca 띄우기 (어디든 옮길 수 있어요)", "Floating Arca (drag anywhere)"), systemImage: "circle.dotted.and.circle")
                }
                Button {
                    NotificationCenter.default.post(name: .arcaOpenChatWindow, object: nil)
                } label: {
                    Label(L("채팅을 새 창으로 열기 (⇧⌘J)", "Open chat in its own window (⇧⌘J)"), systemImage: "macwindow.on.rectangle")
                }
                #endif
            } footer: {
                Text(L("Gmail, 캘린더, 드라이브, Slack을 연결하면 Arca가 맥락을 미리 알고 있어요.",
                       "Link Gmail, Calendar, Drive and Slack so Arca knows the context ahead of time."))
            }

            ArcaCloudSection()

            Section {
                Picker(L("언어", "Language"), selection: Binding(
                    get: { language.choice },
                    set: { language.set($0) }
                )) {
                    ForEach(ArcaLanguage.Choice.allCases) { choice in
                        Text(choice.label).tag(choice)
                    }
                }
                #if os(macOS)
                .macSettingsPicker(L("언어", "Language"), value: language.choice.label)
                #endif
            } header: {
                Text(L("언어", "Language"))
            } footer: {
                Text(L("맥과 아이폰은 같은 언어 설정을 써요. 기기 설정을 따르면 각 기기의 시스템 언어로 보여요.",
                       "The Mac and iPhone share this setting. If you follow the device setting, each one uses its own system language."))
            }

            Section(L("내 정보", "My Info")) {
                NavigationLink {
                    ProfileView()
                    #if os(macOS)
                    .macProfileDestination()
                    #endif
                } label: {
                    #if os(macOS)
                    MacSettingsNavigationLabel(title: L("프로필", "Profile"), symbol: "person.crop.circle")
                    #else
                    Label(L("프로필", "Profile"), systemImage: "person.crop.circle")
                    #endif
                }
                TextField(L("이름 (받아쓰기에서 내 말에 붙어요)",
                            "Your name (shown on what you say in transcripts)"),
                          text: $ownerName)
                #if os(macOS)
                .macSettingsField(L("이름 (받아쓰기에서 내 말에 붙어요)",
                            "Your name (shown on what you say in transcripts)"))
                #endif
                Picker(L("받아쓰기 언어", "Transcription language"), selection: $localeID) {
                    Text(L("자동 (말하는 언어를 알아봐요)", "Automatic (detects your language)")).tag("auto")
                    Text(L("한국어", "Korean")).tag("ko-KR")
                    Text(L("영어", "English")).tag("en-US")
                }
                #if os(macOS)
                .macSettingsPicker(L("받아쓰기 언어", "Transcription language"), value: localeID == "ko-KR" ? L("한국어", "Korean") : localeID == "en-US" ? L("영어", "English") : L("자동 (말하는 언어를 알아봐요)", "Automatic (detects your language)"))
                #endif
            }

            Section {
                SecureField(L("OpenAI API 키 (sk-로 시작)", "OpenAI API key (starts with sk-)"), text: $openAIKey)
                #if os(macOS)
                .macSettingsField(L("OpenAI API 키 (sk-로 시작)", "OpenAI API key (starts with sk-)"))
                #endif
                SecureField(L("ElevenLabs API 키", "ElevenLabs API key"), text: $elevenLabsKey)
                #if os(macOS)
                .macSettingsField(L("ElevenLabs API 키", "ElevenLabs API key"))
                #endif
                SecureField(L("Anthropic API 키 (sk-ant-로 시작)", "Anthropic API key (starts with sk-ant-)"), text: $anthropicKey)
                #if os(macOS)
                .macSettingsField(L("Anthropic API 키 (sk-ant-로 시작)", "Anthropic API key (starts with sk-ant-)"))
                #endif
                Button(saved ? L("저장했어요", "Saved") : L("키 저장하기", "Save keys")) {
                    #if os(iOS)
                    UINotificationFeedbackGenerator().notificationOccurred(.success)
                    #endif
                    saveKeys()
                }
            } header: {
                Text(L("API 키", "API keys"))
            } footer: {
                Text(L("키는 이 기기의 키체인에만 저장해요. 맥에서는 처음 실행할 때 ~/.arca/voice-keys.json의 키를 자동으로 불러와요. ElevenLabs 키는 회의 받아쓰기(Scribe)에, OpenAI 키는 받아쓰기 예비 엔진에, Anthropic 키는 회의 요약과 노트 작성에 써요.",
                       "Keys are saved only in this device's Keychain. On the Mac, keys in ~/.arca/voice-keys.json load automatically on first launch. The ElevenLabs key powers meeting transcription (Scribe), the OpenAI key is the backup transcriber, and the Anthropic key powers meeting summaries and notes."))
            }

            transcriptionEngineSection

            VoiceEnrollmentSection()

            #if os(macOS)
            permissionsSection
            #endif

            connectorsSection

            #if os(macOS)
            nightlyDigestSection
            #endif

            vitalsSection

            Section {
                Toggle(L("받은 메일로 할 일과 답장 초안 만들기",
                         "Turn incoming mail into tasks and reply drafts"),
                       isOn: $ambientHarvest)
                TextField(L("나를 부르는 Slack 핸들", "Slack handles that ping me"),
                          text: $slackMentionHandles)
                #if os(macOS)
                .macSettingsField(L("나를 부르는 Slack 핸들", "Slack handles that ping me"))
                #endif
                TextField(L("무시할 내 Slack 이름", "My Slack names to ignore"),
                          text: $slackSelfNames)
                #if os(macOS)
                .macSettingsField(L("무시할 내 Slack 이름", "My Slack names to ignore"))
                #endif
            } footer: {
                Text(L("Slack 핸들과 이름은 쉼표로 구분해 적어주세요. Arca는 나를 부르거나 내가 처리할 일만 찾아요. 여기 적은 내 이름으로 온 메시지는 건너뛰어요. 답장은 내가 확인해야 보내요.",
                       "Separate Slack handles and names with commas. Arca only looks for pings and real asks. Messages from your own names here are skipped. Replies go out only after you approve them."))
            }

            #if os(macOS)
            Section {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L("문서함", "Document vault"))
                        Text(documentVaultDisplayPath)
                            #if os(macOS)
                            .arcaTypography(size: 13, lineHeight: 18)
                            #else
                            .font(.caption)
                            #endif
                            #if os(macOS)
                            .foregroundStyle(ArcaTheme.dim)
                            #else
                            .foregroundStyle(.secondary)
                            #endif
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    Spacer()
                    Button(L("폴더 고르기", "Choose folder")) { pickDocumentVault() }
                }
            } footer: {
                Text(L("사업자등록증, 통장사본 같은 공식 서류를 넣어두는 폴더예요. 메일로 서류를 요청받으면 Arca가 파일을 첨부한 답장을 준비해요. 내가 승인해야 보내요.",
                       "A folder for official documents like a business registration or bank copy. When an email asks for one, Arca drafts a reply with the file attached. It sends only after you approve."))
            }
            #endif

            #if os(macOS)
            Section {
                Picker(L("노치 존재감", "Notch presence"), selection: $notchStyle) {
                    Text(L("코지 (눈이 살짝 보여요)", "Cozy (eyes peek out)")).tag("cozy")
                    Text(L("클린 (노치만 보여요)", "Clean (just the notch)")).tag("clean")
                }
                #if os(macOS)
                .macSettingsPicker(L("노치 존재감", "Notch presence"), value: notchStyle == "clean" ? L("클린 (노치만 보여요)", "Clean (just the notch)") : L("코지 (눈이 살짝 보여요)", "Cozy (eyes peek out)"))
                #endif
            } footer: {
                Text(L("코지는 Arca의 눈이 노치 아래에서 커서를 천천히 따라가요. 클린은 일이 생길 때만 Arca가 나타나요. 어느 쪽이든 마우스를 올리면 대시보드가 열려요.",
                       "Cozy keeps Arca's eyes under the notch, slowly following your cursor. Clean shows Arca only when something happens. Either way, hover to open the dashboard."))
            }

            Section {
                Picker(L("자율성 단계", "Autonomy level"), selection: $autonomyRaw) {
                    ForEach(AutonomyLevel.allCases, id: \.rawValue) { level in
                        Text(level.label).tag(level.rawValue)
                    }
                }
                #if os(macOS)
                .macSettingsPicker(L("자율성 단계", "Autonomy level"), value: (AutonomyLevel(rawValue: autonomyRaw) ?? .readOnly).label)
                #endif
                Text((AutonomyLevel(rawValue: autonomyRaw) ?? .readOnly).detail)
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18)
                    #else
                    .font(.caption)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .foregroundStyle(.secondary)
                    #endif
            } header: {
                Text(L("Arca 자율성", "Arca Autonomy"))
            } footer: {
                Text(L("ZONE 중에 들어온 할 일을 Arca가 어디까지 혼자 처리할지 정해요. 이 단계를 넘는 일은 직접 처리하도록 남겨둬요.",
                       "Choose how much Arca handles on its own during ZONE. Anything beyond this level is left for you."))
            }

            Section {
                Picker(L("화면 캡처 핫키", "Screen capture hotkey"), selection: $chatHotkey) {
                    ForEach(ChatHotkey.allCases) { key in
                        Text(key.label).tag(key.rawValue)
                    }
                }
                #if os(macOS)
                .macSettingsPicker(L("화면 캡처 핫키", "Screen capture hotkey"), value: ChatHotkey(rawValue: chatHotkey)?.label ?? chatHotkey)
                #endif
                Picker(L("Arca 채팅 모델", "Arca chat model"), selection: $chatModel) {
                    Text("Claude Sonnet 5").tag("claude-sonnet-5")
                    Text("Claude Opus 4.8").tag("claude-opus-4-8")
                    Text("Claude Fable 5").tag("claude-fable-5")
                }
                #if os(macOS)
                .macSettingsPicker(L("Arca 채팅 모델", "Arca chat model"), value: ["claude-sonnet-5": "Claude Sonnet 5", "claude-opus-4-8": "Claude Opus 4.8", "claude-fable-5": "Claude Fable 5"][chatModel] ?? chatModel)
                #endif
            } header: {
                Text(L("Arca 라이브 채팅", "Arca live chat"))
            } footer: {
                Text(L("핫키를 두 번 누르면 화면을 캡처하고 바로 대화를 시작해요. 스크린샷을 노치로 끌어다 놓아도 돼요. 브라우저를 써야 하면 Codex로 실행할지 먼저 물어봐요. 손쉬운 사용 권한을 켜면 어디서든 핫키를 쓸 수 있어요.",
                       "Press the hotkey twice to capture the screen and start chatting. You can also drag a screenshot onto the notch. If a task needs the browser, Arca asks before running it with Codex. Turn on Accessibility access to use the hotkey anywhere."))
            }

            Section {
                TextField(L("내 메일 주소", "My email"), text: $emailRecipient)
                #if os(macOS)
                .macSettingsField(L("내 메일 주소", "My email"))
                #endif
                    .onChange(of: emailRecipient) { _, value in
                        AccountDefaults.set(value, for: "summaryEmailRecipient")
                    }
                Toggle(L("회의록을 Obsidian에 자동 저장", "Save meeting notes to Obsidian automatically"),
                       isOn: $autoObsidianExport)
                #if os(macOS)
                Toggle(L("회의 참가자 자동 인식 (통화 화면에서 이름을 읽어요)",
                         "Recognize attendees (reads names from the call window)"),
                       isOn: $autoRosterCapture)
                #endif
            } header: {
                Text(L("요약 메일", "Summary email"))
            } footer: {
                Text(summaryFooterText)
            }

            Section {
                Toggle(L("데이 트래커 켜기", "Turn on the Day Tracker"), isOn: $dayTrackerEnabled)
                Toggle(L("스냅샷 포함", "Include snapshots"), isOn: $dayTrackerSnapshots)
                    .disabled(!dayTrackerEnabled)
                Picker(L("간격", "Interval"), selection: $dayTrackerIntervalMin) {
                    Text(L("3분", "3 min")).tag(3)
                    Text(L("5분", "5 min")).tag(5)
                    Text(L("10분", "10 min")).tag(10)
                }
                #if os(macOS)
                .macSettingsPicker(L("간격", "Interval"), value: L("\(dayTrackerIntervalMin)분", "\(dayTrackerIntervalMin) min"))
                #endif
                .disabled(!dayTrackerEnabled || !dayTrackerSnapshots)
                Picker(L("자동 정리 시각", "Digest time"), selection: $dayTrackerDigestHour) {
                    ForEach(18...23, id: \.self) { hour in
                        Text(L("\(hour)시", "\(hour):00")).tag(hour)
                    }
                }
                #if os(macOS)
                .macSettingsPicker(L("자동 정리 시각", "Digest time"), value: L("\(dayTrackerDigestHour)시", "\(dayTrackerDigestHour):00"))
                #endif
                .disabled(!dayTrackerEnabled)
            } header: {
                Text(L("데이 트래커", "Day tracker"))
            } footer: {
                Text(L("모든 기록은 이 Mac에만 저장해요. 정리를 만들 때만 스냅샷 일부를 AI 모델로 보내요.",
                       "Everything stays on this Mac. A few snapshots go to the AI model only when you make a digest."))
            }
            .onChange(of: dayTrackerEnabled) { _, _ in AppServices.shared.dayLog.applySettings() }
            .onChange(of: dayTrackerSnapshots) { _, _ in AppServices.shared.dayLog.applySettings() }
            .onChange(of: dayTrackerIntervalMin) { _, _ in AppServices.shared.dayLog.applySettings() }
            .onChange(of: dayTrackerDigestHour) { _, _ in AppServices.shared.dayLog.applySettings() }
            #endif
    }

    #if os(iOS)
    @State private var signingIn = false

    /// The phone's settings: one thing per row, no keys or engines on show.
    @ViewBuilder private var simpleSections: some View {
        Section {
            NavigationLink {
                ProfileView()
            } label: {
                Label(ownerName.isEmpty ? L("프로필", "Profile") : ownerName, systemImage: "person.crop.circle")
            }
            Picker(L("언어", "Language"), selection: Binding(
                get: { language.choice },
                set: { language.set($0) }
            )) {
                ForEach(ArcaLanguage.Choice.allCases) { choice in
                    Text(choice.label).tag(choice)
                }
            }
            if let email = AccountDefaults.string("cloudAccountEmail") {
                LabeledContent(L("계정", "Account"), value: email)
            } else {
                Button(signingIn ? L("여는 중이에요", "Opening") : L("Google로 로그인", "Sign in with Google")) {
                    signingIn = true
                    Task { @MainActor in
                        _ = await GoogleSignIn.shared.signIn()
                        signingIn = false
                    }
                }
                .disabled(signingIn)
                #if os(iOS)
                // Re-render like the Google path: the row reads AccountDefaults.
                AppleSignInButton { _ in signingIn = true; signingIn = false }
                    .frame(height: 44)
                    .disabled(signingIn)
                #endif
            }
        }
        Section {
            NavigationLink {
                AIAccountView()
            } label: {
                Label(L("AI 계정", "AI account"), systemImage: "sparkles")
            }
            NavigationLink {
                ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark()
            } label: {
                Label(L("연결된 앱", "Connected apps"), systemImage: "app.connected.to.app.below.fill")
            }
            NavigationLink {
                StorageSettingsView()
            } label: {
                Label(L("저장 공간", "Storage"), systemImage: "internaldrive")
            }
            NavigationLink {
                SyncSettingsView()
            } label: {
                SyncSettingsRowLabel()
            }
            .accessibilityIdentifier("settings.sync")
            #if os(iOS)
            NavigationLink {
                PrivateMeetingPairingView()
            } label: {
                Label(L("비공개 회의 사본", "Private meeting copies"), systemImage: "iphone.and.arrow.forward")
            }
            #endif
        }
        Section {
            NavigationLink(L("고급 설정", "Advanced")) {
                Form { fullSections.listRowBackground(ArcaTheme.surface) }
                    #if os(iOS)
                    .scrollContentBackground(.hidden)
                    .background(ArcaTheme.bg)
                    #endif
                    .navigationTitle(L("고급 설정", "Advanced"))
                    #if os(iOS)
                    .navigationBarTitleDisplayMode(.inline)
                    #endif
            }
        }
    }
    #endif

    private var accountSection: some View {
        Section {
            #if os(macOS)
            MacSettingsAccountSummary(name: currentAccount.displayName,
                isDefault: AccountStore.isDefault(currentAccount.id),
                email: currentAccount.email, notice: accountNotice)
            #else
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 8) {
                    Text(currentAccount.displayName)
                        .font(.headline)
                    if AccountStore.isDefault(currentAccount.id) {
                        Text(L("기본 계정", "Default account"))
                            #if os(macOS)
                            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                            #else
                            .font(.caption.weight(.semibold))
                            #endif
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(.secondary.opacity(0.14), in: Capsule())
                    }
                }
                if let email = currentAccount.email, !email.isEmpty {
                    Text(email)
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 18)
                        #else
                        .font(.caption)
                        #endif
                        #if os(macOS)
                        .foregroundStyle(ArcaTheme.dim)
                        #else
                        .foregroundStyle(.secondary)
                        #endif
                }
                if let accountNotice {
                    Text(accountNotice)
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 18)
                        #else
                        .font(.caption)
                        #endif
                        .foregroundStyle(ArcaTheme.o1)
                }
            }
            #endif

            Menu {
                ForEach(accounts) { account in
                    Button {
                        switchAccount(account)
                    } label: {
                        Label(account.displayName, systemImage: account.id == currentAccount.id ? "checkmark" : "person")
                    }
                }
                Divider()
                Button {
                    newAccountName = ""
                    newAccountEmail = ""
                    showingAddAccount = true
                } label: {
                    Label(L("계정 추가하기", "Add account"), systemImage: "plus")
                }
                #if os(macOS)
                Button {
                    startAsNewUser()
                } label: {
                    Label(L("새 사용자로 시작하기 (온보딩 다시 보기)", "Start as a new user (see onboarding)"), systemImage: "sparkles")
                }
                #endif
            } label: {
                #if os(macOS)
                HStack(spacing: 8) {
                    Label(L("계정 바꾸기", "Switch account"), systemImage: "person.crop.circle")
                    Image(systemName: "chevron.down")
                        .font(.system(size: 12, weight: .semibold))
                        .accessibilityHidden(true)
                }
                #else
                Label(L("계정 바꾸기", "Switch account"), systemImage: "person.crop.circle")
                #endif
            }
            #if os(macOS)
            if accountNotice != nil {
                Button {
                    MacPermissionCoach.shared.relaunch()
                } label: {
                    Label(L("지금 다시 시작하기", "Restart now"), systemImage: "arrow.clockwise")
                }
            }
            #endif
        } header: {
            Text(L("계정", "Account"))
        }
    }

    #if os(macOS)
    private var documentVaultDisplayPath: String {
        if let folder = DocumentVault.folderURL {
            return folder.path.replacingOccurrences(of: NSHomeDirectory(), with: "~")
        }
        return L("No folder yet. Choose one.", ko: "아직 폴더가 없어요. 폴더를 골라주세요.")
    }

    private func pickDocumentVault() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = L("Use this folder", ko: "이 폴더 쓰기")
        if panel.runModal() == .OK, let url = panel.url {
            documentVaultPath = url.path
        }
    }
    #endif

    private func saveKeys() {
        if openAIKey.isEmpty {
            KeychainStore.delete(.openAI)
        } else {
            try? KeychainStore.set(openAIKey, for: .openAI)
        }
        if elevenLabsKey.isEmpty {
            KeychainStore.delete(.elevenLabs)
        } else {
            try? KeychainStore.set(elevenLabsKey, for: .elevenLabs)
        }
        if anthropicKey.isEmpty {
            KeychainStore.delete(.anthropic)
        } else {
            try? KeychainStore.set(anthropicKey, for: .anthropic)
        }
        saved = true
        // Recordings that were saved with only an on-device transcript because
        // there was no key can be finished now. Doing it here rather than on the
        // next launch is the difference between a key that visibly worked and a
        // key that seems to have done nothing.
        PassRetryScheduler.shared.keysChanged()
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            saved = false
        }
    }

    private var summaryFooterText: String {
        let vault = obsidianVaultPath.trimmingCharacters(in: .whitespacesAndNewlines)
        let vaultText = vault.isEmpty
            ? L("커넥터에서 볼트를 연결해주세요", "Connect a vault in Connectors")
            : vault
        return L("회의록은 회의 화면에서 승인해야 나가요. 이 주소는 받는 사람 목록에 미리 체크돼요. 요약, 결정 사항, 할 일이 함께 들어가요.\nObsidian: \(vaultText)",
                 "Notes go out only after you approve them on the meeting. This address starts checked in the recipients. It includes the summary, decisions and to-dos.\nObsidian: \(vaultText)")
    }

    private func reloadAccounts() {
        accounts = AccountStore.all()
        currentAccount = AccountStore.current()
    }

    private func switchAccount(_ account: ArcaAccount) {
        #if os(iOS)
        if AccountStore.currentAccountId() != account.id { NowCardSync.invalidate() }
        #endif
        AccountStore.switchTo(id: account.id)
        reloadAccounts()
        loadScopedSettings()
        openAIKey = KeychainStore.get(.openAI) ?? ""
        elevenLabsKey = KeychainStore.get(.elevenLabs) ?? ""
        anthropicKey = ArcaCloud.anthropicKey ?? ""
        accountNotice = L("Arca를 다시 시작하면 계정이 바뀌어요.",
                          "Restart Arca to switch accounts.")
    }

    private func addAccount() {
        let account = AccountStore.add(displayName: newAccountName, email: newAccountEmail)
        #if os(iOS)
        NowCardSync.invalidate()
        #endif
        AccountStore.switchTo(id: account.id)
        reloadAccounts()
        loadScopedSettings()
        openAIKey = KeychainStore.get(.openAI) ?? ""
        elevenLabsKey = KeychainStore.get(.elevenLabs) ?? ""
        anthropicKey = ArcaCloud.anthropicKey ?? ""
        accountNotice = L("Arca를 다시 시작하면 계정이 바뀌어요.",
                          "Restart Arca to switch accounts.")
    }

    #if os(macOS)
    /// A brand-new account with nothing in it, switched to and relaunched —
    /// the owner's account (and everything in it) stays exactly where it is,
    /// one menu pick away. This is how "log out and see the first run" works
    /// in an app that has no server-side login.
    private func startAsNewUser() {
        AccountSwitcher.logOutToFreshAccount()
    }
    #endif

    private func loadScopedSettings() {
        emailRecipient = AccountDefaults.string("summaryEmailRecipient") ?? ""
        obsidianVaultPath = AccountDefaults.string("obsidianVaultPath") ?? ""
    }
}
