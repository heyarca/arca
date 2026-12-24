import SwiftUI
import ArcaVoiceKit

enum SettingsStatusColor {
    static let success = Color.adaptive(light: 0x237A3B, dark: 0x52DB73)
}

struct SettingsView: View {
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
    @State private var connectingSlug: String?
    @State private var composioKey = ""
    @State private var composioUserId = ""
    @AppStorage("dayTrackerEnabled") private var dayTrackerEnabled = false
    @AppStorage("dayTrackerSnapshots") private var dayTrackerSnapshots = false
    @AppStorage("dayTrackerIntervalMin") private var dayTrackerIntervalMin = 5
    @AppStorage("dayTrackerDigestHour") private var dayTrackerDigestHour = 21
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "system"
    @AppStorage(RecordingPage.settingKey) private var usesNotetaker = true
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
        Form {
            simpleSections.listRowBackground(ArcaTheme.surface)
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        }
        .navigationTitle(L("설정", "Settings"))
        .navigationBarTitleDisplayMode(.inline)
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
            .pickerStyle(.inline)
            .labelsHidden()
            .onChange(of: transcriptionEngine) { _, engine in
                EngineFactory.transcriptionEngine = engine
            }

            Text(transcriptionEngine.detail)
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            if transcriptionEngine == .cloudDiarized, !EngineFactory.hasFinalPassKey {
                Label(L("인터넷에 연결되면 이 엔진이 자동으로 켜져요.",
                        "This engine turns on by itself once you're online."),
                      systemImage: "exclamationmark.triangle.fill")
                    .font(.caption)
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
                        .font(.callout.weight(.semibold))
                        .foregroundStyle(ArcaTheme.o1)
                    Text(L("아래에 키와 사용자 ID를 넣어주세요. 맥에서는 ~/.arca/connections.json 파일이 있으면 자동으로 읽어요.",
                           "Enter a key and user ID below. On the Mac, Arca reads ~/.arca/connections.json automatically."))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                SecureField(L("Composio API 키", "Composio API key"), text: $composioKey)
                TextField(L("Composio 사용자 ID", "Composio user ID"), text: $composioUserId)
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
                        .foregroundStyle(connectorHub.accounts[connector.slug] != nil
                                         ? SettingsStatusColor.success : .secondary)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(connector.displayName)
                        Text(connectorHub.accounts[connector.slug] != nil
                             ? L("연결됨", "Connected")
                             : L("미연결", "Not connected"))
                            .font(.caption)
                            .foregroundStyle(connectorHub.accounts[connector.slug] != nil
                                             ? SettingsStatusColor.success : .secondary)
                    }
                    Spacer()
                    if connectorHub.accounts[connector.slug] == nil {
                        Button(L("연결하기", "Connect")) {
                            connectFromSettings(connector)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        .disabled(!connectorHub.isConfigured || connectingSlug == connector.slug)
                    } else {
                        Image(systemName: "checkmark.circle.fill")
                            .foregroundStyle(SettingsStatusColor.success)
                    }
                }
            }

            NavigationLink {
                ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark()
            } label: {
                Label(L("커넥터 모두 보기 (가져오기·Obsidian·membase)",
                        "See all connectors (import, Obsidian, membase)"),
                      systemImage: "app.connected.to.app.below.fill")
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
                await UIApplication.shared.open(url)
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
            .disabled(!vitalsEnabled)
            Toggle(L("말로 기록한 식사를 애플 건강에 쓰기", "Write meals I log by voice to Apple Health"),
                   isOn: $vitalsWriteToHealth)
                .disabled(!vitalsEnabled)
            Button(L("건강 권한 다시 요청하기", "Ask for Health access again")) {
                Task { await VitalsEngine.shared.requestPermission() }
            }
            .disabled(!vitalsEnabled)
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
                } label: {
                    SyncSettingsRowLabel()
                }
                .accessibilityIdentifier("settings.sync")
            } header: {
                Text(L("동기화", "Sync"))
            }
            chatProjectSyncSection

            Section {
                NavigationLink {
                    ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark()
                } label: {
                    Label(L("커넥터", "Connectors"), systemImage: "app.connected.to.app.below.fill")
                }
                NavigationLink {
                    SkinsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark()
                } label: {
                    Label(L("스킨", "Skins"), systemImage: "paintpalette.fill")
                }
                NavigationLink {
                    BrainView().analyticsScreen("메모리").analyticsPrivate().background(ArcaTheme.bg.ignoresSafeArea())
                        .arcaLegacyDark()
                } label: {
                    Label(L("메모리 브레인", "Memory Brain"), systemImage: "brain.head.profile")
                }
                NavigationLink {
                    StorageSettingsView()
                } label: {
                    Label(L("저장 공간", "Storage"), systemImage: "internaldrive")
                }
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
            } header: {
                Text(L("언어", "Language"))
            } footer: {
                Text(L("맥과 아이폰은 같은 언어 설정을 써요. 기기 설정을 따르면 각 기기의 시스템 언어로 보여요.",
                       "The Mac and iPhone share this setting. If you follow the device setting, each one uses its own system language."))
            }

            Section(L("내 정보", "My Info")) {
                NavigationLink {
                    ProfileView()
                } label: {
                    Label(L("프로필", "Profile"), systemImage: "person.crop.circle")
                }
                TextField(L("이름 (받아쓰기에서 내 말에 붙어요)",
                            "Your name (shown on what you say in transcripts)"),
                          text: $ownerName)
                Picker(L("받아쓰기 언어", "Transcription language"), selection: $localeID) {
                    Text(L("자동 (말하는 언어를 알아봐요)", "Automatic (detects your language)")).tag("auto")
                    Text(L("한국어", "Korean")).tag("ko-KR")
                    Text(L("영어", "English")).tag("en-US")
                }
            }

            Section {
                SecureField(L("OpenAI API 키 (sk-로 시작)", "OpenAI API key (starts with sk-)"), text: $openAIKey)
                SecureField(L("ElevenLabs API 키", "ElevenLabs API key"), text: $elevenLabsKey)
                SecureField(L("Anthropic API 키 (sk-ant-로 시작)", "Anthropic API key (starts with sk-ant-)"), text: $anthropicKey)
                Button(saved ? L("저장했어요", "Saved") : L("키 저장하기", "Save keys")) {
                    UINotificationFeedbackGenerator().notificationOccurred(.success)
                    saveKeys()
                }
            } header: {
                Text(L("API 키", "API keys"))
            } footer: {
                Text(L("키는 이 기기의 키체인에만 저장해요. 맥에서는 처음 실행할 때 ~/.arca/voice-keys.json의 키를 자동으로 불러와요. ElevenLabs 키는 회의 받아쓰기(Scribe)에, OpenAI 키는 받아쓰기 예비 엔진에, Anthropic 키는 회의 요약과 노트 작성에 써요.",
                       "Keys are saved only in this device's Keychain. On the Mac, keys in ~/.arca/voice-keys.json load automatically on first launch. The ElevenLabs key powers meeting transcription (Scribe), the OpenAI key is the backup transcriber, and the Anthropic key powers meeting summaries and notes."))
            }

            transcriptionEngineSection
            CohereModelSection(engine: transcriptionEngine)

            VoiceEnrollmentSection()


            connectorsSection


            vitalsSection

            Section {
                Toggle(L("받은 메일로 할 일과 답장 초안 만들기",
                         "Turn incoming mail into tasks and reply drafts"),
                       isOn: $ambientHarvest)
                TextField(L("나를 부르는 Slack 핸들", "Slack handles that ping me"),
                          text: $slackMentionHandles)
                TextField(L("무시할 내 Slack 이름", "My Slack names to ignore"),
                          text: $slackSelfNames)
            } footer: {
                Text(L("Slack 핸들과 이름은 쉼표로 구분해 적어주세요. Arca는 나를 부르거나 내가 처리할 일만 찾아요. 여기 적은 내 이름으로 온 메시지는 건너뛰어요. 답장은 내가 확인해야 보내요.",
                       "Separate Slack handles and names with commas. Arca only looks for pings and real asks. Messages from your own names here are skipped. Replies go out only after you approve them."))
            }


    }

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
                if PhoneMemory.shared.copy.owner != nil { CloudMemoryLink() }
            } else {
                Button(signingIn ? L("여는 중이에요", "Opening") : L("Google로 로그인", "Sign in with Google")) {
                    signingIn = true
                    Task { @MainActor in
                        _ = await GoogleSignIn.shared.signIn()
                        signingIn = false
                    }
                }
                .disabled(signingIn)
                // Re-render like the Google path: the row reads AccountDefaults.
                AppleSignInButton { _ in signingIn = true; signingIn = false }
                    .frame(height: 44)
                    .disabled(signingIn)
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
            NavigationLink {
                PrivateMeetingPairingView()
            } label: {
                Label(L("비공개 회의 사본", "Private meeting copies"), systemImage: "iphone.and.arrow.forward")
            }
            Toggle(isOn: $usesNotetaker) {
                Label(L("새 노트 화면", "New notes page"), systemImage: "text.book.closed")
            }
        }
        Section {
            NavigationLink(L("고급 설정", "Advanced")) {
                Form { fullSections.listRowBackground(ArcaTheme.surface) }
                    .scrollContentBackground(.hidden)
                    .background(ArcaTheme.bg)
                    .navigationTitle(L("고급 설정", "Advanced"))
                    .navigationBarTitleDisplayMode(.inline)
            }
        }
    }

    private var accountSection: some View {
        Section {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 8) {
                    Text(currentAccount.displayName)
                        .font(.headline)
                    if AccountStore.isDefault(currentAccount.id) {
                        Text(L("기본 계정", "Default account"))
                            .font(.caption.weight(.semibold))
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(.secondary.opacity(0.14), in: Capsule())
                    }
                }
                if let email = currentAccount.email, !email.isEmpty {
                    Text(email)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                if let accountNotice {
                    Text(accountNotice)
                        .font(.caption)
                        .foregroundStyle(ArcaTheme.o1)
                }
            }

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
            } label: {
                Label(L("계정 바꾸기", "Switch account"), systemImage: "person.crop.circle")
            }
        } header: {
            Text(L("계정", "Account"))
        }
    }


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
        if AccountStore.currentAccountId() != account.id { NowCardSync.invalidate() }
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
        NowCardSync.invalidate()
        AccountStore.switchTo(id: account.id)
        reloadAccounts()
        loadScopedSettings()
        openAIKey = KeychainStore.get(.openAI) ?? ""
        elevenLabsKey = KeychainStore.get(.elevenLabs) ?? ""
        anthropicKey = ArcaCloud.anthropicKey ?? ""
        accountNotice = L("Arca를 다시 시작하면 계정이 바뀌어요.",
                          "Restart Arca to switch accounts.")
    }


    private func loadScopedSettings() {
        emailRecipient = AccountDefaults.string("summaryEmailRecipient") ?? ""
        obsidianVaultPath = AccountDefaults.string("obsidianVaultPath") ?? ""
    }
}
