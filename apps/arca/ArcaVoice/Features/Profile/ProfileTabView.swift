import SwiftUI
import ArcaVoiceKit
import SwiftData
#if os(iOS)
import QuickLook
#endif
import UniformTypeIdentifiers
#if os(macOS)
import AppKit
#endif

private var profileDesktopGlass: Bool {
    #if os(macOS)
    true
    #else
    false
    #endif
}

struct ProfileTabView: View {
    /// iPhone: `.connect` is the Connect tab (my card and the people Arca met, like the Mac's Connect);
    /// `.settings` is the screen behind the drawer's profile row (account, Mac link, voice, apps, all
    /// settings). The Mac window shows everything.
    enum Mode { case all, connect, settings }
    var mode: Mode = .all
    /// Closes the settings screen when it is presented over Chat.
    var onClose: (() -> Void)? = nil
    #if os(iOS)
    @State private var macLink = PhoneMacLink.shared
    #endif
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @AppStorage("ownerName") private var ownerName = ""
    @State private var profile = ArcaProfileClient.Profile()
    @State private var photo: Data?
    @State private var editing = false
    @State private var settings = false
    @State private var hub = ConnectorHub()
    @State private var linkStatus: ArcaCloudAccount.LinkStatus?
    @State private var previewPath: [String] = []
    @State private var refreshed = false
    @State private var recentPeople: [BrainPerson] = []
    @State private var peopleCount: Int?
    @State private var connect = ConnectCardModel.app()
    @State private var connectEditor: ConnectEditorRequest?
    @State private var insightSession: RecordingSession?

    private var name: String {
        [profile.displayName, AccountDefaults.string("cloudAccountName") ?? "", ownerName]
            .first { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty } ?? L("나", "Me")
    }

    var body: some View {
        NavigationStack(path: $previewPath) {
            ProfilePage {
                if mode == .connect {
                    ArcaFloatingHeader { EmptyView() } center: {
                        ArcaHeaderTitlePill(title: L("연결", "Connect"))
                    } trailing: {
                        ArcaHeaderCapsuleButton(title: L("편집", "Edit")) { editing = true }
                    }
                } else {
                    ArcaFloatingHeader {
                        if let onClose {
                            ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close"), action: onClose)
                        } else {
                            ArcaHeaderRoundButton(symbol: "gearshape", label: L("설정", "Settings")) { settings = true }
                        }
                    } center: {
                        ArcaHeaderIdentity(name: name.split(separator: " ").first.map(String.init) ?? name) {
                            ProfileIdentityAvatar(name: name, photo: photo, url: profile.avatarUrl, size: 58)
                        }
                    } trailing: {
                        ArcaHeaderCapsuleButton(title: L("편집", "Edit")) { editing = true }
                    }
                }
            } content: {
                if !profile.headline.isEmpty || !profile.company.isEmpty {
                    Text([profile.headline, profile.company].filter { !$0.isEmpty }.joined(separator: " · "))
                        .arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                        .frame(maxWidth: .infinity)
                }
                if mode != .settings {
                ArcaInfoCard {
                    ConnectProfileCard(model: connect, onEdit: { connectEditor = $0 }) { ConnectAccountPage() }
                }
                ArcaActionCard(caption: L("만난 사람들", "People you met"), symbol: "person.2") {
                    NavigationLink { ProfilePeopleView() } label: {
                        HStack(spacing: 0) {
                            if let peopleCount {
                                Text(L("\(peopleCount)명 · ", peopleCount == 1 ? "1 person · " : "\(peopleCount) people · ")).foregroundStyle(ArcaTheme.mute)
                            }
                            Text(L("모두 보기", "See everyone"))
                        }
                        .frame(maxWidth: .infinity, minHeight: 50)
                    }
                    .buttonStyle(.plain)
                }
                .overlay(alignment: .topTrailing) {
                    if !dynamicTypeSize.isAccessibilitySize {
                        HStack(spacing: -6) {
                            ForEach(recentPeople.prefix(3)) { person in
                                ProfileIdentityAvatar(name: person.name, personID: person.id, size: 22)
                                    .overlay(Circle().stroke(ArcaTheme.surface, lineWidth: 2))
                            }
                        }
                        .padding(.top, 19).padding(.trailing, 18)
                        .accessibilityHidden(true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                }
                #if os(iOS)
                if mode == .settings {
                ArcaInfoCard {
                    ProfileCardTitle(title: L("맥 연결", "Your Mac"), symbol: "desktopcomputer")
                    ArcaInfoFields {
                        ArcaInfoField(label: L("상태", "Status"), value: macStatus)
                        if !macLink.outbox.items.isEmpty {
                            ArcaInfoField(label: L("맥이 켜지면 보낼 메시지", "Waiting for your Mac"),
                                          value: L("\(macLink.outbox.items.count)개", "\(macLink.outbox.items.count)"))
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityIdentifier("profile.mac")
                ArcaListCard {
                    ProfileCardTitle(title: L("둘러보기", "Explore"), symbol: "sparkles")
                        .padding(.horizontal, 18).padding(.top, 21).padding(.bottom, 6)
                    NavigationLink { insightsScreen } label: {
                        ProfileSettingsRow(title: L("하루 기록", "Your days"), value: "", separator: false)
                    }
                    .accessibilityIdentifier("profile.insights")
                    Color.clear.frame(height: 6)
                }
                .buttonStyle(.plain)
                }
                #endif
                #if os(iOS)
                if mode == .connect {
                    ArcaListCard {
                        NavigationLink { ProfileConnectionsView(hub: hub) } label: {
                            ProfileSettingsRow(title: L("연결된 앱", "Connected apps"),
                                               value: hub.lastError == nil ? "\(hub.accounts.count)" : "—",
                                               separator: false)
                        }
                    }
                    .buttonStyle(.plain)
                }
                #endif
                if mode != .connect {
                ArcaListCard {
                    ProfileCardTitle(title: L("설정", "Settings"), symbol: "gearshape")
                        .padding(.horizontal, 18).padding(.top, 21).padding(.bottom, 6)
                    NavigationLink {
                        Form {
                            ArcaCloudSection()
                                #if os(iOS)
                                .listRowBackground(ArcaTheme.surface)
                                #endif
                        }.formStyle(.grouped)
                            #if os(iOS)
                            .scrollContentBackground(.hidden)
                            .background(ArcaTheme.bg)
                            #endif
                            .navigationTitle(L("Arca 계정", "Arca account"))
                            #if os(iOS)
                            .navigationBarTitleDisplayMode(.inline)
                            #endif
                    } label: {
                        ProfileSettingsRow(title: L("Arca 계정", "Arca account"), value: accountLabel)
                    }
                    NavigationLink { ProfileVoiceSettingsView() } label: {
                        ProfileSettingsRow(title: L("내 목소리", "Your voice"), value: L("받아쓰기", "Transcription"))
                    }
                    NavigationLink { ProfileConnectionsView(hub: hub) } label: {
                        ProfileSettingsRow(title: L("연결된 앱", "Connected apps"), value: hub.lastError == nil ? "\(hub.accounts.count)" : "—")
                    }
                    NavigationLink {
                        BrainView().analyticsScreen("메모리").analyticsPrivate().background(ArcaTheme.bg.ignoresSafeArea())
                        #if os(iOS)
                        .arcaLegacyDark()
                        #endif
                            .navigationTitle(L("메모리", "Memory"))
                            #if os(iOS)
                            .navigationBarTitleDisplayMode(.inline)
                            #endif
                    } label: {
                        ProfileSettingsRow(title: L("메모리", "Memory"), value: "")
                    }
                    NavigationLink { SyncSettingsView() } label: {
                        ProfileSettingsRow(title: L("기기 간 동기화", "Sync across devices"),
                                           value: SyncStatusText.chip(SyncCenter.shared.status).0)
                    }
                    .accessibilityIdentifier("profile.sync")
                    NavigationLink { SettingsView() } label: {
                        ProfileSettingsRow(title: L("모든 설정", "All settings"), value: "", separator: false)
                    }
                    Color.clear.frame(height: 6)
                }
                .buttonStyle(.plain)
                }
            }
            .navigationDestination(isPresented: $editing) { ProfileView() }
            .navigationDestination(isPresented: $settings) { SettingsView() }
            .navigationDestination(item: $insightSession) { SessionDetailView(session: $0) }
            .navigationDestination(item: $connectEditor) { request in
                ConnectCardEditor(model: connect, editor: connect.editorModel(for: request, profile: profile))
                    .onDisappear { Task { await connect.load() } }
            }
            .task {
                guard !SidebarFixtureMode.isActive else { return }
                #if DEBUG
                if let scene = UserDefaults.standard.string(forKey: "arcaProfileScene"), scene != "unpaired", previewPath.isEmpty {
                    previewPath = [scene]
                }
                if let fixture = connect.fixtureEditor { connectEditor = fixture.0 }
                if UserDefaults.standard.bool(forKey: "arcaProfileSeed") {
                    recentPeople = ProfileCraftFixtures.people
                    peopleCount = recentPeople.count
                    return
                }
                #endif
                await refreshIdentity()
                guard !refreshed else { return }
                refreshed = true
                await refreshConnectionsAndPeople()
            }
            #if DEBUG
            .navigationDestination(for: String.self) { scene in
                switch scene {
                case "people": ProfilePeopleView()
                #if os(iOS)
                case "person", "person-bottom", "person-failure", "person-empty", "person-declined", "person-unknown", "person-recording", "person-recording-gone", "person-recorder", "person-recorder-stopped", "person-recorder-failed":
                    ProfilePersonView(person: ProfileCraftFixtures.person)
                #endif
                case "connections": ProfileConnectionsView(hub: hub)
                case "voice": ProfileVoiceSettingsView()
                case "settings": SettingsView()
                #if targetEnvironment(simulator)
                case "ai-account": AIAccountView()
                case "ai-key": ClaudeKeyView()
                #endif
                default: EmptyView()
                }
            }
            #endif
            .onReceive(NotificationCenter.default.publisher(for: .arcaCloudLinked)) { _ in
                Task { await refreshIdentity(); await connect.accountChanged(); await refreshConnectionsAndPeople() }
            }
        }
    }

    #if os(iOS)
    private var insightsScreen: some View {
        DayLogView { insightSession = $0 }
            .navigationTitle(L("인사이트", "Insights"))
            .navigationBarTitleDisplayMode(.inline)
    }

    private var macStatus: String {
        switch macLink.state {
        case .online: macLink.lastSeen.map { L("연결됨 · \(PhoneCard.ago(from: $0)) 전 확인", "Connected · checked \(PhoneCard.ago(from: $0)) ago") } ?? L("연결됨", "Connected")
        case .connecting: L("연결하는 중", "Connecting")
        case .offline: L("연결 안 됨", "Not connected")
        case .noMac: L("맥에서 Arca에 로그인해 주세요", "Sign in to Arca on your Mac")
        }
    }
    #endif

    private var accountLabel: String {
        guard let linkStatus else { return L("확인 필요", "Check status") }
        return linkStatus.linked ? L("연결됨", "Linked") : L("미연결", "Not linked")
    }

    private func refreshIdentity() async {
        photo = ProfilePhotoStore.load()
        if let remote = await ArcaProfileClient.fetch() { profile = remote }
        linkStatus = await ArcaCloudAccount.refreshLinkStatus()
    }

    private func refreshConnectionsAndPeople() async {
        await hub.refresh()
        if let page = await PeopleClient.page() {
            recentPeople = page.people
            peopleCount = page.nextOffset == nil ? page.people.count : nil
        }
    }
}

struct ProfilePage<Header: View, Content: View>: View {
    @ViewBuilder var header: () -> Header
    @ViewBuilder var content: () -> Content
    #if DEBUG
    @Environment(\.profileSnapshot) private var snapshot
    #endif

    private var pageContent: some View {
        VStack(alignment: .leading, spacing: 12, content: content)
            .frame(maxWidth: 408, alignment: .leading)
            .padding(.horizontal, 16).padding(.top, 12).padding(.bottom, 24)
            .frame(maxWidth: .infinity)
    }

    var body: some View {
        Group {
            #if DEBUG
            if snapshot {
                VStack(spacing: 0) { pageContent; Spacer(minLength: 0) }
            } else {
                ScrollView { pageContent }
                    .defaultScrollAnchor(["person-bottom", "person-declined", "person-unknown"].contains(UserDefaults.standard.string(forKey: "arcaProfileScene") ?? "") ? .bottom : .top)
            }
            #else
            ScrollView { pageContent }
            #endif
        }
        .background(ArcaTheme.bg.ignoresSafeArea())
        .safeAreaInset(edge: .top, spacing: 0) {
            #if os(macOS)
            header().padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 1)
                .frame(maxWidth: .infinity).background(ArcaTheme.bg.ignoresSafeArea(edges: .top))
            #else
            header().padding(.horizontal, 16).padding(.top, 6).padding(.bottom, 1)
                .frame(maxWidth: .infinity).background(ArcaTheme.bg.ignoresSafeArea(edges: .top))
            #endif
        }
        .foregroundStyle(ArcaTheme.ink)
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        #endif
    }
}

private struct ProfileBackHeader: View {
    @Environment(\.dismiss) private var dismiss
    var title: String
    var showsBack = true
    var body: some View {
        ArcaFloatingHeader {
            if showsBack {
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back"), desktop: profileDesktopGlass) { dismiss() }
            }
        } center: {
            ArcaHeaderTitlePill(title: title, desktop: profileDesktopGlass)
        } trailing: { EmptyView() }
    }
}

struct ProfileCardTitle: View {
    var title: String
    var symbol: String
    var body: some View {
        Label(title, systemImage: symbol)
            .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct ProfileSettingsRow: View {
    var title: String
    var value: String
    var separator = true
    var body: some View {
        ArcaListRow(height: 44, showsSeparator: separator) {
            HStack(spacing: profileDesktopGlass ? 9 : 8) {
                Text(title)
                    #if os(macOS)
                    .lineLimit(1)
                    .layoutPriority(1)
                    #endif
                #if !os(macOS)
                Spacer(minLength: 8)
                #endif
                #if os(macOS)
                if !value.isEmpty {
                    Text(value).foregroundStyle(ArcaTheme.mute)
                        .lineLimit(1)
                        .minimumScaleFactor(0.9)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                } else {
                    Spacer(minLength: 0)
                }
                #else
                if !value.isEmpty { Text(value).foregroundStyle(ArcaTheme.mute) }
                #endif
                #if os(macOS)
                ArcaRowChevron()
                #else
                Image(systemName: "chevron.right").font(.system(size: 16, weight: .semibold)).foregroundStyle(ArcaTheme.mute).accessibilityHidden(true)
                #endif
            }
            .contentShape(Rectangle())
        }
        #if os(macOS)
        .padding(.bottom, separator ? 1 : 0)
        .contentShape(Rectangle())
        #endif
    }
}

struct ProfileIdentityAvatar: View {
    var name: String
    var photo: Data? = nil
    var url = ""
    var personID: String? = nil
    var size: CGFloat

    var body: some View {
        Group {
            if let photo, let image = image(photo) { image.resizable().scaledToFill() }
            else if let remote = URL(string: url), !url.isEmpty {
                AsyncImage(url: remote) { phase in
                    if let image = phase.image { image.resizable().scaledToFill() } else { initial }
                }
            } else { initial }
        }
        .frame(width: size, height: size).clipShape(Circle())
        .overlay {
            #if os(macOS)
            if personID == nil { Circle().stroke(.white.opacity(0.9), lineWidth: 1.5).padding(-0.75) }
            #else
            if personID == nil { Circle().stroke(.white.opacity(0.9), lineWidth: 1.5) }
            #endif
        }
        .shadow(color: .black.opacity(personID == nil ? 0.12 : 0), radius: 10, y: 3)
        .accessibilityHidden(true)
    }

    private var initial: some View {
        ZStack {
            LinearGradient(colors: avatarColors, startPoint: .top, endPoint: .bottom)
            Text(String(name.prefix(1)).uppercased())
                .font(ArcaFont.font(size == 22 ? 10 : size * 0.375, weight: .semibold)).foregroundStyle(.white)
                .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        }
    }

    private var avatarColors: [Color] {
        guard let personID else { return [Color(hex: 0x8E96A8), Color(hex: 0x565D6E)] }
        let pairs: [(UInt32, UInt32)] = [
            (0x6CC5B0, 0x3E9C88), (0x7FA3E8, 0x4C6FC0), (0x8CC97A, 0x5A9E48),
            (0xE59AB0, 0xC05C7E), (0xA893E8, 0x7459C8), (0xE8C26A, 0xC99A2E)
        ]
        let index = personID.unicodeScalars.reduce(0) { ($0 + Int($1.value)) % pairs.count }
        return [Color(hex: pairs[index].0), Color(hex: pairs[index].1)]
    }

    private func image(_ data: Data) -> Image? {
        #if os(iOS)
        UIImage(data: data).map(Image.init(uiImage:))
        #else
        NSImage(data: data).map(Image.init(nsImage:))
        #endif
    }
}

struct ProfilePeopleView: View {
    @State private var people: [BrainPerson] = []
    @State private var query = ""
    @State private var loading = false
    @State private var failed = false
    @State private var failedReset = true
    @State private var nextOffset: Int?
    @State private var searching = false
    @State private var loadedQuery: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ProfilePage {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back"), desktop: profileDesktopGlass) { dismiss() }
                #if os(macOS)
                .keyboardShortcut("[", modifiers: .command)
                #endif
            } center: {
                ArcaHeaderTitlePill(title: L("사람들", "People"), desktop: profileDesktopGlass)
            } trailing: {
                ArcaHeaderRoundButton(symbol: "magnifyingglass", label: L("검색", "Search"), desktop: profileDesktopGlass) {
                    searching.toggle()
                    if !searching { query = "" }
                }
            }
        } content: {
            #if os(macOS)
            MacPeopleListContent(people: people, query: $query, searching: searching, loading: loading,
                                 failed: failed, failedReset: failedReset, nextOffset: nextOffset,
                                 caption: peopleCaption) { reset in Task { await load(reset: reset) } }
            #else
            if searching {
                TextField(L("이름, 회사, 이메일 검색", "Search name, company, email"), text: $query)
                    .textFieldStyle(.roundedBorder).submitLabel(.search)
            }
            Text(peopleCaption)
                .arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                .frame(maxWidth: .infinity)
            if people.isEmpty {
                if loading { ProgressView().frame(maxWidth: .infinity).padding() }
                else {
                    ArcaInfoCard {
                        ProfileCardTitle(title: failed ? L("불러오지 못했어요", "Couldn't load people") : L("아직 만난 사람이 없어요", "No people yet"), symbol: "person.2")
                        Text(failed
                             ? L("연결 상태와 Arca 계정을 확인한 뒤 다시 시도해주세요.", "Check your connection and Arca account, then try again.")
                             : (query.isEmpty ? L("회의 참가자를 연결하거나 Arca Connect에서 만난 사람이 여기에 보여요.", "People linked to meeting speakers or met in Arca Connect appear here.") : L("검색 조건에 맞는 사람이 없어요.", "No people match your search.")))
                            .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                        if failed { Button(L("다시 시도", "Try again")) { Task { await load(reset: true) } } }
                    }
                }
            } else {
                ProfilePeopleGroups(people: people)
                if failed {
                    Button(L("불러오지 못했어요. 다시 시도", "Couldn't load people. Try again")) { Task { await load(reset: failedReset) } }
                } else if nextOffset != nil {
                    Button { Task { await load(reset: false) } } label: {
                        Text(loading ? L("불러오는 중", "Loading") : L("더 보기", "Load more"))
                            .arcaTypography(size: 15, lineHeight: 20, weight: .medium).foregroundStyle(ArcaTheme.link)
                    }.disabled(loading)
                }
            }
            #endif
        }
        .analyticsPrivate()
        .task(id: query) {
            guard loadedQuery != query else { return }
            if !query.isEmpty { try? await Task.sleep(for: .milliseconds(300)) }
            guard !Task.isCancelled else { return }
            await load(reset: true)
        }
        .refreshable { await load(reset: true) }
    }

    private var peopleCaption: String {
        #if os(iOS)
        if loadedQuery == query, nextOffset == nil {
            return query.isEmpty
                ? L("\(people.count)명 · Arca 계정에 저장했어요", people.count == 1 ? "1 person · kept in your Arca account" : "\(people.count) people · kept in your Arca account")
                : L("검색 결과 \(people.count)명", people.count == 1 ? "1 person found" : "\(people.count) people found")
        }
        #endif
        return L("Arca 계정에 저장한 사람들", "People kept in your Arca account")
    }

    private func load(reset: Bool) async {
        #if DEBUG
        if UserDefaults.standard.bool(forKey: "arcaProfileSeed") {
            people = ProfileCraftFixtures.people.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
            loadedQuery = query
            return
        }
        #endif
        let requestedQuery = query
        let offset = reset ? 0 : (nextOffset ?? 0)
        loading = true
        failed = false
        failedReset = reset
        let page = await PeopleClient.page(query: requestedQuery, offset: offset)
        guard !Task.isCancelled, requestedQuery == query else { return }
        loading = false
        guard let page else { failed = true; return }
        loadedQuery = requestedQuery
        if reset { people = page.people }
        else {
            let existing = Set(people.map(\.id))
            people += page.people.filter { !existing.contains($0.id) }
        }
        nextOffset = page.nextOffset.flatMap { $0 > offset ? $0 : nil }
    }
}
#if os(macOS)

private struct MacPeopleListContent: View {
    let people: [BrainPerson]
    @Binding var query: String
    let searching: Bool
    let loading: Bool
    let failed: Bool
    let failedReset: Bool
    let nextOffset: Int?
    let caption: String
    let onLoad: (Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if searching {
                TextField(L("이름, 회사, 이메일 검색", "Search name, company, email"), text: $query)
                    .macSettingsField(L("검색", "Search"))
                    .foregroundStyle(ArcaTheme.ink)
                    .submitLabel(.search)
            }
            Text(caption)
                .arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                .frame(maxWidth: .infinity)
            if people.isEmpty {
                if loading { ProgressView().frame(maxWidth: .infinity).padding() }
                else {
                    ArcaInfoCard {
                        ProfileCardTitle(title: failed ? L("불러오지 못했어요", "Couldn't load people") : L("아직 만난 사람이 없어요", "No people yet"), symbol: "person.2")
                        Text(failed
                             ? L("연결 상태와 Arca 계정을 확인한 뒤 다시 시도해주세요.", "Check your connection and Arca account, then try again.")
                             : (query.isEmpty ? L("회의 참가자를 연결하거나 Arca Connect에서 만난 사람이 여기에 보여요.", "People linked to meeting speakers or met in Arca Connect appear here.") : L("검색 조건에 맞는 사람이 없어요.", "No people match your search.")))
                            .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                        if failed {
                            Button(L("다시 시도", "Try again")) { onLoad(true) }
                            .buttonStyle(MacSettingsButtonStyle())
                        }
                    }
                }
            } else {
                ProfilePeopleGroups(people: people)
                if failed {
                    Button(L("불러오지 못했어요. 다시 시도", "Couldn't load people. Try again")) { onLoad(failedReset) }
                    .buttonStyle(MacSettingsButtonStyle())
                } else if nextOffset != nil {
                    Button { onLoad(false) } label: {
                        Text(loading ? L("불러오는 중", "Loading") : L("더 보기", "Load more"))
                    }
                    .buttonStyle(MacSettingsButtonStyle())
                    .disabled(loading)
                }
            }
        }
    }
}
#endif

private struct ProfilePeopleGroups: View {
    var people: [BrainPerson]
    private var recent: [BrainPerson] {
        people.filter { person in
            guard let date = person.lastMetAt else { return false }
            return Calendar.current.isDate(date, equalTo: .now, toGranularity: .weekOfYear)
        }
    }
    private var earlier: [BrainPerson] {
        let ids = Set(recent.map(\.id))
        return people.filter { !ids.contains($0.id) }
    }
    var body: some View {
        VStack(spacing: 14) {
            if !recent.isEmpty { group(recent, title: L("이번 주", "This week"), isRecent: true) }
            if !earlier.isEmpty { group(earlier, title: L("이전", "Earlier")) }
        }
    }

    private func group(_ rows: [BrainPerson], title: String, isRecent: Bool = false) -> some View {
        VStack(spacing: 8) {
            HStack {
                Text(title)
                Spacer()
                Text("\(rows.count)")
            }
            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
            .foregroundStyle(isRecent ? ArcaTheme.o1 : ArcaTheme.mute).padding(.horizontal, 8)
            ArcaListCard {
                ForEach(rows) { person in
                    NavigationLink {
                        ProfilePersonView(person: person)
                    #if os(macOS)
                    .macProfileDestination(hasBackHeader: true)
                    #endif
                    } label: {
                        ArcaListRow(showsSeparator: person.id != rows.last?.id) {
                            HStack(spacing: 12) {
                                ProfileIdentityAvatar(name: person.name, personID: person.id, size: 40)
                                VStack(alignment: .leading, spacing: 2) {
                                    HStack(alignment: .firstTextBaseline) {
                                        Text(person.name).arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                                        #if os(iOS)
                                        if person.encounterCount == 1, let date = person.lastMetAt,
                                           Calendar.current.isDate(date, equalTo: .now, toGranularity: .weekOfYear) {
                                            Spacer(minLength: 4)
                                            Text(L("새 만남", "New"))
                                                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                                                .foregroundStyle(ArcaTheme.o1)
                                        }
                                        #endif
                                    }
                                    if !person.subtitle.isEmpty {
                                        Text(person.subtitle).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                                    }
                                    if person.lastMetAt != nil || person.lastPlace != nil {
                                        HStack(spacing: 5) {
                                            Image(systemName: "mappin.and.ellipse").font(.system(size: 13)).accessibilityHidden(true)
                                            Text(ProfilePersonDate.metLabel(person))
                                        }
                                        .arcaTypography(size: 12, lineHeight: 16, weight: .medium).foregroundStyle(ArcaTheme.mute)
                                        .padding(.top, 2)
                                    }
                                    if !person.verified {
                                        Text(L("신원 미확인", "Identity unverified")).arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .padding(.vertical, 12).contentShape(Rectangle())
                        }
                    }
                    .buttonStyle(.plain)
                    #if os(macOS)
                    .arcaInteractiveCursor()
                    #endif
                }
            }
        }
    }
}


private struct ProfileContactCard: Transferable {
    let person: BrainPerson
    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .vCard) { card in
            card.person.vCardData
        }.suggestedFileName { card in
            card.person.name.replacingOccurrences(of: "/", with: "-") + ".vcf"
        }
    }
}

struct ProfilePersonView: View {
    let person: BrainPerson
    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var modelContext
    @State private var detail: BrainPersonDetail?
    private struct LocalRecordingSummary {
        let directory: String
        let title: String
        let decisionCount: Int
    }

    @State private var meetingSessions: [String: LocalRecordingSummary] = [:]
    #if DEBUG && targetEnvironment(simulator)
    @State private var previewRecordingDirectory: String?
    #endif
    @State private var loading = true
    @State private var failed = false
    @State private var showRecorder = false
    #if os(iOS)
    @State private var contactPreviewURL: URL?
    @State private var contactPreviewDirectory: URL?
    @State private var contactExportError: String?
    #endif
    @State private var services = AppServices.shared
    private var current: BrainPerson { detail?.person ?? person }
    private var firstName: String { current.name.split(separator: " ").first.map(String.init) ?? current.name }

    var body: some View {
        ProfilePage {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back"), desktop: profileDesktopGlass) { dismiss() }
                #if os(macOS)
                .keyboardShortcut("[", modifiers: .command)
                #endif
            } center: {
                ArcaHeaderIdentity(name: firstName, desktop: profileDesktopGlass) {
                    ProfileIdentityAvatar(name: current.name, personID: current.id, size: 58)
                }
            } trailing: {
                #if os(macOS)
                ArcaHeaderRoundMenu(label: L("더 보기", "More")) { contactMenu }
                #else
                Menu { contactMenu } label: {
                    Image(systemName: "ellipsis").font(.system(size: 20, weight: .medium)).frame(width: 43, height: 43).arcaGlass(radius: 22)
                }
                .accessibilityLabel(L("더 보기", "More"))
                #endif
            }
        } content: {
            if !current.subtitle.isEmpty {
                Text(current.subtitle).arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                    .frame(maxWidth: .infinity)
            }
            contact
            timeline
            if current.recordingConsent == false {
                ArcaInfoCard {
                    Label(consent, systemImage: "mic")
                        .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                        .foregroundStyle(ArcaTheme.mute)
                }
            } else {
                ArcaActionCard(caption: consent, symbol: "mic") {
                    Button {
                        showRecorder = true
                        if services.coordinator.phase == .idle {
                            services.startRecording(participants: [MeetingParticipant(name: current.name, email: current.emails.first)])
                        }
                    } label: {
                        Text(services.coordinator.phase == .idle ? L("대화 시작", "Start conversation") : L("녹음 열기", "Open recording"))
                                .frame(maxWidth: .infinity, minHeight: 50)
                                #if os(macOS)
                                .contentShape(Capsule())
                                #endif
                    }.buttonStyle(.plain)
                        #if os(macOS)
                        .arcaInteractiveCursor()
                        #endif
                }
            }
        }
        .task {
            await load()
            #if DEBUG
            #if os(iOS)
            if UserDefaults.standard.bool(forKey: "arcaProfileContactPreview") { previewContact() }
            #endif
            #if targetEnvironment(simulator)
            if ["person-recording", "person-recording-gone"].contains(UserDefaults.standard.string(forKey: "arcaProfileScene") ?? ""),
               previewRecordingDirectory == nil,
               let encounter = detail?.encounters.first(where: { session(for: $0) != nil }),
               let recording = session(for: encounter) {
                previewRecordingDirectory = recording.directory
            }
            if ["person-recorder", "person-recorder-stopped", "person-recorder-failed"].contains(UserDefaults.standard.string(forKey: "arcaProfileScene") ?? ""),
               !services.coordinator.isInertPreview {
                services.coordinator.prepareInertRecordingPreview()
                showRecorder = true
            }
            #endif
            #endif
        }
        #if DEBUG && targetEnvironment(simulator)
        .navigationDestination(isPresented: Binding(
            get: { previewRecordingDirectory != nil },
            set: { if !$0 { previewRecordingDirectory = nil } }
        )) {
            if let directory = previewRecordingDirectory {
                ProfileRecordingDestination(directory: directory)
            }
        }
        #endif
        .navigationDestination(isPresented: $showRecorder) {
            RecordView(onSaved: { saved in
                showRecorder = false
                services.sessionToOpen = saved
            })
                .environment(AppServices.shared.coordinator)
                #if os(macOS)
                .macProfileDestination()
                #endif
                #if DEBUG && targetEnvironment(simulator)
                .task {
                    if ["person-recorder-stopped", "person-recorder-failed"].contains(UserDefaults.standard.string(forKey: "arcaProfileScene") ?? ""),
                       services.coordinator.isInertPreview {
                        await Task.yield()
                        if UserDefaults.standard.string(forKey: "arcaProfileScene") == "person-recorder-failed" {
                            services.coordinator.errorMessage = "Fictional recording could not be saved. No audio was captured."
                        }
                        await services.coordinator.stop(modelContext: modelContext, ownerName: "Me")
                    }
                }
                #endif
        }
        .onChange(of: services.coordinator.phase) { _, phase in
            if phase == .idle, services.coordinator.errorMessage == nil { showRecorder = false }
        }
        #if os(iOS)
        .quickLookPreview($contactPreviewURL)
        .onChange(of: contactPreviewURL) { _, url in
            if url == nil { removeContactPreview() }
        }
        .alert(L("연락처를 열지 못했어요", "Couldn't open contact card"), isPresented: Binding(
            get: { contactExportError != nil }, set: { if !$0 { contactExportError = nil } }
        )) { Button(L("확인", "OK")) { contactExportError = nil } }
        message: { Text(contactExportError ?? "") }
        #endif
        .analyticsPrivate()
    }

    @ViewBuilder private var contactMenu: some View {
        ShareLink(item: ProfileContactCard(person: current), preview: SharePreview(current.name)) {
            Label(L("연락처 공유", "Share contact"), systemImage: "square.and.arrow.up")
        }
        ForEach(current.emails, id: \.self) { email in
            Button {
                #if os(iOS)
                UIPasteboard.general.string = email
                #else
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(email, forType: .string)
                #endif
            } label: {
                Label(L("이메일 복사: \(email)", "Copy email: \(email)"), systemImage: "doc.on.doc")
            }
        }
    }

    #if os(iOS)
    private func removeContactPreview() {
        guard let directory = contactPreviewDirectory else { return }
        try? FileManager.default.removeItem(at: directory)
        contactPreviewDirectory = nil
    }

    private func previewContact() {
        removeContactPreview()
        do {
            let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            contactPreviewDirectory = directory
            let filename = current.name.replacingOccurrences(of: "/", with: "-")
            let url = directory.appendingPathComponent(filename.isEmpty ? "Contact" : filename).appendingPathExtension("vcf")
            try current.vCardData.write(to: url, options: .atomic)
            contactPreviewURL = url
        } catch {
            removeContactPreview()
            contactExportError = error.localizedDescription
        }
    }
    #endif

    private var contact: some View {
        ArcaInfoCard {
            ProfileCardTitle(title: L("연락처", "Contact"), symbol: "person.crop.rectangle")
            ArcaInfoFields {
                ForEach(current.emails, id: \.self) { email in ArcaInfoField(label: L("이메일", "Email"), value: email) }
                ForEach(current.phones, id: \.self) { phone in ArcaInfoField(label: L("전화번호", "Phone"), value: phone) }
                if current.emails.isEmpty && current.phones.isEmpty {
                    Text(L("저장된 연락처가 없어요.", "No contact details saved."))
                        .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                }
            }.textSelection(.enabled)
            if !socialLinks.isEmpty {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) { socials }
                    VStack(alignment: .leading, spacing: 10) { socials }
                }
            }
            #if os(macOS)
            ShareLink(item: ProfileContactCard(person: current), preview: SharePreview(current.name)) {
                Text(L("연락처 카드 공유", "Share contact card")).underline()
                    .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.link)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
            }.buttonStyle(.plain).arcaInteractiveCursor()
            #else
            Button(action: previewContact) {
                Text(L("연락처 카드 공유", "Share contact card")).underline()
                    .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.link)
                    .frame(minHeight: 44)
            }.buttonStyle(.plain)
            #endif
        }
    }

    private var socialLinks: [(label: String, url: URL, icon: String?)] {
        let names = ["linkedin": "LinkedIn", "x": "X", "instagram": "Instagram", "github": "GitHub", "youtube": "YouTube", "tiktok": "TikTok", "facebook": "Facebook", "threads": "Threads", "whatsapp": "WhatsApp", "website": L("웹사이트", "Website")]
        let socials = (current.socials ?? [:]).sorted { $0.key < $1.key }.map { (label: names[$0.key] ?? $0.key, value: $0.value, icon: $0.key == "github" ? "Brand-github" : nil) }
        let links = (current.links ?? []).map { (label: URL(string: $0)?.host ?? $0, value: $0, icon: nil as String?) }
        return (socials + links).compactMap { item in
            guard let url = URL(string: item.value), ["https", "http"].contains(url.scheme?.lowercased() ?? ""), url.host != nil else { return nil }
            return (item.label, url, item.icon)
        }
    }

    private var socials: some View {
        ForEach(Array(socialLinks.enumerated()), id: \.offset) { _, link in
            Link(destination: link.url) {
                if let icon = link.icon {
                    Image(icon).resizable().renderingMode(.template).scaledToFit()
                        .frame(width: 20, height: 20).frame(width: 44, height: 44).arcaGlass(radius: 22, desktop: profileDesktopGlass)
                } else {
                    Text(link.label).arcaTypography(size: 13, lineHeight: 18, weight: .medium)
                        .padding(.horizontal, 12).frame(minHeight: 44).arcaGlass(radius: 22, desktop: profileDesktopGlass)
                }
            }.buttonStyle(.plain).accessibilityLabel(link.label)
            #if os(macOS)
            .arcaInteractiveCursor()
            #endif
        }
    }

    private var timeline: some View {
        ArcaInfoCard {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                ProfileCardTitle(title: L("\(firstName)님과의 만남", "With \(firstName)"), symbol: "clock")
                if let detail {
                    let count = detail.encounters.filter { $0.via == "meeting" }.count
                    if count > 0 {
                        Text(L("회의 \(count)회", count == 1 ? "1 meeting" : "\(count) meetings"))
                            .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                }
            }
            #if os(macOS)
            if loading || failed {
                MacPersonHistoryStatus(loading: loading, failed: failed, hasDetail: detail != nil,
                                       onRetry: { Task { await load() } }) { summary }
            }
            #else
            if loading {
                ProgressView(L("만남을 불러오는 중", "Loading history"))
            }
            if failed {
                Text(detail == nil
                     ? L("자세한 만남을 불러오지 못했어요. 저장된 연락처는 볼 수 있어요.", "Couldn't load history. Your saved contact is still available.")
                     : L("새로 불러오지 못했어요. 이전에 불러온 만남을 표시해요.", "Couldn't refresh history. Showing history loaded earlier."))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                if detail == nil { summary }
                Button { Task { await load() } } label: {
                    Text(L("다시 시도", "Try again")).foregroundStyle(ArcaTheme.link).frame(minHeight: 44)
                }.buttonStyle(.plain)
            }
            #endif
            if let detail {
                if detail.encounters.isEmpty && detail.commitments.open.isEmpty {
                    Text(L("저장된 만남이 없어요.", "No encounters saved."))
                        .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                }
                VStack(alignment: .leading, spacing: 14) {
                    ForEach(detail.commitments.open) { promise in
                        timelineRow(symbol: "circle.fill", accent: true, title: promise.title,
                                    caption: promise.due.map { L("약속 · 기한 \($0)", "Promise · due \($0)") } ?? L("약속 · 기한 없음", "Promise · no due date"))
                    }
                    ForEach(detail.encounters) { encounter in
                        if let session = session(for: encounter) {
                            NavigationLink { ProfileRecordingDestination(directory: session.directory) } label: {
                                timelineRow(symbol: "checkmark.circle.fill", title: session.title,
                                            caption: encounterCaption(encounter, session: session))
                                    #if os(macOS)
                                    .contentShape(Rectangle())
                                    #endif
                            }.buttonStyle(.plain)
                                #if os(macOS)
                                .arcaInteractiveCursor()
                                #endif
                        } else {
                            timelineRow(symbol: encounter.via == "ring" ? "circle.circle" : "checkmark.circle.fill",
                                        title: encounter.placeLabel ?? encounter.place ?? encounterTitle(encounter),
                                        caption: encounterCaption(encounter))
                        }
                    }
                }
            }
        }
    }

    private var summary: some View {
        ArcaInfoFields {
            ArcaInfoField(label: L("만난 횟수", "Times met"), value: "\(person.encounterCount)")
            if person.lastMetAt != nil || person.lastPlace != nil {
                ArcaInfoField(label: L("최근 만남", "Last met"), value: ProfilePersonDate.metLabel(person))
            }
        }
    }

    private func timelineRow(symbol: String, accent: Bool = false, title: String, caption: String) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: symbol).font(.system(size: 17)).foregroundStyle(accent ? ArcaTheme.o1 : ArcaTheme.ink)
                .frame(width: 20, height: 22).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).arcaTypography(size: 15, lineHeight: 20, weight: accent ? .semibold : .medium)
                    .foregroundStyle(ArcaTheme.ink)
                Text(caption).arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(accent ? ArcaTheme.o1 : ArcaTheme.dim)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func session(for encounter: BrainPersonEncounter) -> LocalRecordingSummary? {
        guard let ref = encounter.sourceRef, ref.hasPrefix("meeting:") else { return nil }
        return meetingSessions[String(ref.dropFirst("meeting:".count))]
    }

    private func resolveMeetingSessions() {
        let directories = Array(Set((detail?.encounters ?? []).compactMap { encounter -> String? in
            guard let ref = encounter.sourceRef, ref.hasPrefix("meeting:") else { return nil }
            return String(ref.dropFirst("meeting:".count))
        }))
        guard !directories.isEmpty else { meetingSessions = [:]; return }
        let query = FetchDescriptor<RecordingSession>(predicate: #Predicate { directories.contains($0.directoryName) })
        let sessions = (try? modelContext.fetch(query)) ?? []
        meetingSessions = sessions.reduce(into: [:]) { result, session in
            let decisions = (session.note?.decisionsJSON).flatMap { try? JSONDecoder().decode([String].self, from: $0) } ?? []
            result[session.directoryName] = LocalRecordingSummary(
                directory: session.directoryName, title: session.title, decisionCount: decisions.count)
        }
    }

    private func encounterTitle(_ encounter: BrainPersonEncounter) -> String {
        switch encounter.via {
        case "meeting": L("회의", "Meeting")
        case "ring": L("반지 탭", "Ring tap")
        case "card": L("명함 공유", "Card shared")
        case "qr": L("QR 코드", "QR code")
        case "link": L("링크 공유", "Link shared")
        case "chat": L("대화", "Conversation")
        default: L("만남", "Encounter")
        }
    }

    private func encounterCaption(_ encounter: BrainPersonEncounter, session: LocalRecordingSummary? = nil) -> String {
        var parts = [Calendar.current.isDateInToday(encounter.at) ? L("오늘", "Today") : ProfilePersonDate.shortDate(encounter.at)]
        if encounter.via == "meeting" {
            parts[0] += ", " + encounter.at.formatted(.dateTime.hour().minute().locale(ArcaLanguageResolver.formatterLocale))
        }
        if let place = encounter.place, place != encounter.placeLabel { parts.append(place) }
        if encounter.via == "ring" { parts.append(L("반지 탭", "ring tap")) }
        if let session, session.decisionCount > 0 {
            parts.append(L("결정 \(session.decisionCount)개", session.decisionCount == 1 ? "1 decision" : "\(session.decisionCount) decisions"))
        }
        return parts.joined(separator: " · ")
    }

    private var consent: String {
        switch current.recordingConsent {
        case true: L("기억해도 된다고 했어요", "They said it's okay to remember")
        case false: L("기억하는 데 동의하지 않았어요", "They haven't agreed to be remembered")
        case nil: L("기억해도 되는지 아직 묻지 않았어요", "They haven't been asked about remembering")
        }
    }

    private func load() async {
        loading = detail == nil
        failed = false
        #if DEBUG
        if UserDefaults.standard.string(forKey: "arcaProfileScene") == "person-failure" {
            failed = true
            loading = false
            return
        }
        if UserDefaults.standard.bool(forKey: "arcaProfileSeed") {
            detail = ProfileCraftFixtures.detail(for: person)
            ProfileCraftFixtures.seedSession(in: modelContext)
            resolveMeetingSessions()
            loading = false
            return
        }
        #endif
        let result = await PeopleClient.detail(id: person.id)
        guard !Task.isCancelled else { return }
        if let result { detail = result }
        resolveMeetingSessions()
        failed = result == nil
        loading = false
    }
}
#if os(macOS)

private struct MacPersonHistoryStatus<Summary: View>: View {
    let loading: Bool
    let failed: Bool
    let hasDetail: Bool
    let onRetry: () -> Void
    @ViewBuilder var summary: () -> Summary

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if loading {
                ProgressView(L("만남을 불러오는 중", "Loading history"))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            }
            if failed {
                Text(!hasDetail
                     ? L("자세한 만남을 불러오지 못했어요. 저장된 연락처는 볼 수 있어요.", "Couldn't load history. Your saved contact is still available.")
                     : L("새로 불러오지 못했어요. 이전에 불러온 만남을 표시해요.", "Couldn't refresh history. Showing history loaded earlier."))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                if !hasDetail { summary() }
                Button(action: onRetry) {
                    Text(L("다시 시도", "Try again"))
                }
                .buttonStyle(MacSettingsButtonStyle())
            }
        }
    }
}
#endif

private struct ProfileRecordingDestination: View {
    let directory: String
    #if DEBUG && targetEnvironment(simulator)
    @Environment(\.modelContext) private var context
    #endif

    var body: some View {
        RecordingDestination(directory: directory) {
            ProfilePage {
                ProfileBackHeader(title: L("녹음", "Recording"), showsBack: !profileDesktopGlass)
            } content: {
                Text(L("이 녹음은 더 이상 사용할 수 없어요.", "This recording is no longer available."))
                    .arcaText(.body).foregroundStyle(ArcaTheme.mute)
            }
        }
        #if os(macOS)
        .macProfileDestination(placement: .leadingOverlay)
        #endif
        #if DEBUG && targetEnvironment(simulator)
        .task {
            if UserDefaults.standard.string(forKey: "arcaProfileScene") == "person-recording-gone" {
                let selectedDirectory = directory
                let query = FetchDescriptor<RecordingSession>(predicate: #Predicate { $0.directoryName == selectedDirectory })
                if let session = try? context.fetch(query).first {
                    context.delete(session)
                    try? context.save()
                }
            }
        }
        #endif
    }
}

private enum ProfilePersonDate {
    static func shortDate(_ date: Date) -> String {
        if Calendar.current.isDateInToday(date) { return L("오늘", "today") }
        let format = Date.FormatStyle.dateTime.month(.abbreviated).day().locale(ArcaLanguageResolver.formatterLocale)
        return date.formatted(Calendar.current.isDate(date, equalTo: .now, toGranularity: .year) ? format : format.year())
    }

    static func metLabel(_ person: BrainPerson) -> String {
        [person.lastPlace, person.lastMetAt.map(shortDate)].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

#if os(iOS)
struct ProfileConnectionsSheet: View {
    @State private var hub = ConnectorHub()

    var body: some View {
        NavigationStack {
            ProfileConnectionsView(hub: hub)
        }
    }
}
#endif

struct ProfileConnectionsView: View {
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    let hub: ConnectorHub
    #if os(iOS)
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase
    @State private var connecting: String?
    @State private var connectionError: String?
    #endif
    @State private var refreshed = false
    var body: some View {
        ProfilePage { ProfileBackHeader(title: L("연결된 앱", "Connected apps")) } content: {
            Text(L("연결만으로 메시지를 보내지는 않아요", "Connecting never sends anything on its own"))
                .arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                .frame(maxWidth: .infinity)
            if let error = hub.lastError {
                Text(error).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            }
            if !hub.isConfigured && hub.lastError == nil {
                Text(L("모든 설정에서 Composio 키를 추가하면 앱을 연결할 수 있어요.", "Add a Composio key in All settings to connect apps."))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            }
            #if os(iOS)
            if let connectionError {
                Text(connectionError).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            }
            if connecting != nil { ProgressView(L("연결하는 중", "Connecting")) }
            #endif
            connections(connected: true)
            connections(connected: false)
            ArcaInfoCard {
                NavigationLink { ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark() } label: {
                    ArcaInsetPill { Text(L("연결 관리", "Manage connections")) }
                }.buttonStyle(.plain)
            }
        }
        .task { await hub.refresh(); refreshed = true }
        .refreshable { await hub.refresh(); refreshed = true }
        #if os(iOS)
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { Task { await hub.refresh(); refreshed = true } }
        }
        #endif
    }

    @ViewBuilder
    private func connections(connected: Bool) -> some View {
        let rows = ConnectorHub.catalog.filter { (hub.accounts[$0.slug] != nil) == connected }
        if connected || !rows.isEmpty {
            ArcaListCard {
                HStack(spacing: 8) {
                    ProfileCardTitle(title: connected ? L("연결됨", "Connected") : L("연결 가능한 앱", "Available"), symbol: connected ? "link" : "plus")
                    Text("\(rows.count)").arcaTypography(size: 13, lineHeight: 16, weight: .medium).foregroundStyle(ArcaTheme.dim)
                }
                .padding(.horizontal, 18).padding(.top, 21).padding(.bottom, 6)
                if connected && rows.isEmpty && refreshed {
                    Text(L("아직 연결한 앱이 없어요", "No connected apps yet"))
                        .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim).padding(18)
                }
                ForEach(rows) { connector in
                    #if os(iOS)
                    if connected {
                        NavigationLink { ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark() } label: {
                            connectorRow(connector, connected: true, last: connector.id == rows.last?.id)
                        }.buttonStyle(.plain)
                    } else {
                        Button {
                            Task {
                                connectionError = nil
                                connecting = connector.slug
                                defer { connecting = nil }
                                do { openURL(try await hub.connectURL(for: connector.slug)) }
                                catch { connectionError = error.localizedDescription }
                            }
                        } label: {
                            connectorRow(connector, connected: false, last: connector.id == rows.last?.id)
                        }.buttonStyle(.plain).disabled(connecting != nil || !hub.isConfigured)
                    }
                    #else
                    NavigationLink { ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark() } label: {
                        connectorRow(connector, connected: connected, last: connector.id == rows.last?.id)
                    }.buttonStyle(.plain)
                    #endif
                }
                Color.clear.frame(height: 8)
            }
        }
    }
    private func connectorRow(_ connector: ConnectorInfo, connected: Bool, last: Bool) -> some View {
        ArcaListRow(showsSeparator: !last) {
            let layout = dynamicTypeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10))
                : AnyLayout(HStackLayout(spacing: 10))
            layout {
                HStack(spacing: 10) {
                    BrandMark(slug: connector.toolkitSlug, tile: .white,
                              glyph: connected ? connector.brandColor : Color(hex: 0x9EA2AC), size: 44)
                        .overlay(RoundedRectangle(cornerRadius: 12).stroke(ArcaTheme.line.opacity(0.85), lineWidth: 1))
                        .shadow(color: .black.opacity(0.05), radius: 2, y: 1)
                        .overlay(alignment: .bottomTrailing) {
                            if connected {
                                Circle().fill(Color(hex: 0x23A55A)).frame(width: 11, height: 11)
                                    .overlay(Circle().stroke(.white, lineWidth: 2)).offset(x: 2, y: 2)
                            }
                        }
                        .frame(width: 48, height: 48)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(connector.displayName).arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                        if let identity = hub.identities[connector.slug], !identity.isEmpty {
                            Text(identity).arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
                                .lineLimit(1).truncationMode(.middle)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                if connected {
                    HStack(spacing: 5) {
                        Circle().fill(Color(hex: 0x23A55A)).frame(width: 6, height: 6)
                        Text(L("연결됨", "Connected")).arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                            .foregroundStyle(ArcaTheme.dim)
                    }
                } else {
                    Text(L("연결하기", "Connect")).arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                        .fixedSize(horizontal: true, vertical: false)
                        .frame(maxWidth: dynamicTypeSize.isAccessibilitySize ? .infinity : nil)
                        .padding(.vertical, 7).padding(.horizontal, 13).arcaGlass(radius: 15)
                }
            }
            .padding(.vertical, 5)
        }
    }

}

private struct ProfileVoiceSettingsView: View {
    @AppStorage("ownerName") private var ownerName = "Me"
    @AppStorage("transcribeLocale") private var locale = "auto"
    @State private var engine = EngineFactory.transcriptionEngine

    var body: some View {
        Form {
            Section {
                TextField(L("이름 (받아쓰기에서 내 말에 붙어요)", "Your name (shown on what you say in transcripts)"), text: $ownerName)
                Picker(L("받아쓰기 언어", "Transcription language"), selection: $locale) {
                    Text(L("자동 (말하는 언어를 알아봐요)", "Automatic (detects your language)")).tag("auto")
                    Text(L("한국어", "Korean")).tag("ko-KR")
                    Text(L("영어", "English")).tag("en-US")
                }
                Picker(L("받아쓰기 엔진", "Transcription engine"), selection: $engine) {
                    ForEach(TranscriptionEngine.allCases) { Text($0.title).tag($0) }
                }.onChange(of: engine) { _, value in EngineFactory.transcriptionEngine = value }
                Text(engine.detail).font(.caption).foregroundStyle(.secondary)
            }
            #if os(iOS)
            .listRowBackground(ArcaTheme.surface)
            #endif
        }
        .formStyle(.grouped).navigationTitle(L("내 목소리", "Your voice"))
        #if os(iOS)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }
}

#if DEBUG
private struct ProfileSnapshotKey: EnvironmentKey {
    static let defaultValue = false
}
private extension EnvironmentValues {
    var profileSnapshot: Bool {
        get { self[ProfileSnapshotKey.self] }
        set { self[ProfileSnapshotKey.self] = newValue }
    }
}

@MainActor
enum ProfileCraftFixtures {
    static func detail(for person: BrainPerson) -> BrainPersonDetail {
        guard person.id == Self.person.id else { return BrainPersonDetail(person: person) }
        var contact = person
        let scene = UserDefaults.standard.string(forKey: "arcaProfileScene")
        contact.recordingConsent = scene == "person-declined" ? false : (scene == "person-unknown" ? nil : true)
        contact.socials = ["github": "https://github.com/example", "linkedin": "https://www.linkedin.com/in/example", "x": "https://x.com/example"]
        contact.links = ["https://example.com"]
        if scene == "person-empty" { return BrainPersonDetail(person: contact) }
        return BrainPersonDetail(person: contact, encounters: [
            BrainPersonEncounter(id: "preview-meeting", at: .now, via: "meeting", source: "meeting", sourceRef: "meeting:profile-preview-meeting"),
            BrainPersonEncounter(id: "preview-ring", at: Calendar.current.date(byAdding: .day, value: -10, to: .now)!, place: "SLUSH, Helsinki", placeLabel: "SLUSH, Helsinki", via: "ring", source: "connect")
        ], commitments: BrainPersonCommitments(open: [
            BrainPersonCommitment(id: "preview-promise", title: "Jiwoo reviews the contract draft", status: "accepted", due: "Friday", createdAt: .now)
        ]))
    }

    #if os(macOS)
    static func recordingDestination(directory: String) -> some View {
        ProfileRecordingDestination(directory: directory)
    }
    #endif

    static func seedSession(in context: ModelContext) {
        let directory = "profile-preview-meeting"
        let query = FetchDescriptor<RecordingSession>(predicate: #Predicate { $0.directoryName == directory })
        guard (try? context.fetch(query).isEmpty) == true else { return }
        let session = RecordingSession(title: "Investor call", source: .voiceMemo, directoryName: directory)
        session.state = .ready
        let note = SessionNote(roughMarkdown: "Preview meeting with an invented person.")
        note.decisionsJSON = try? JSONEncoder().encode(["Review the contract draft", "Send a follow-up"])
        session.note = note
        context.insert(session)
        try? context.save()
    }

    static let person = BrainPerson(
        id: "6f1c2b9e-1111-4222-8333-944455556666", slug: "people/jiwoo-kim", name: "Jiwoo Kim", company: "Voyager VC", role: "Partner",
        emails: ["jiwoo@example.com"], recordingConsent: nil, lastMetAt: .now, encounterCount: 2,
        lastPlace: "Investor call", verified: true)
    static let people = [person,
        BrainPerson(id: "preview-sora", slug: "people/sora-lee", name: "Sora Lee", company: "Meridian", role: "Product lead",
                    lastMetAt: .now, encounterCount: 1, lastPlace: "SLUSH, Helsinki", verified: true),
        BrainPerson(id: "preview-alex", slug: "people/alex-park", name: "Alex Park", company: "Loop", role: "Designer",
                    lastMetAt: Calendar.current.date(byAdding: .day, value: -14, to: .now), encounterCount: 1, lastPlace: "Café Onion", verified: true)
    ]
}

#if os(macOS)
extension ProfilePeopleView {
    static func fixture() -> ProfilePeopleView {
        var view = ProfilePeopleView()
        view._people = State(initialValue: ProfileCraftFixtures.people)
        view._loadedQuery = State(initialValue: "")
        return view
    }
}

extension ProfilePersonView {
    static func fixture(_ scene: String) -> ProfilePersonView {
        let person = ProfileCraftFixtures.person
        var view = ProfilePersonView(person: person)
        view._detail = State(initialValue: scene == "person-failure" ? nil : ProfileCraftFixtures.detail(for: person))
        view._loading = State(initialValue: false)
        view._failed = State(initialValue: scene == "person-failure")
        return view
    }
}

@MainActor
enum ProfileCraftPreviews {
    static func renderAll(into directory: URL) {
        let scenes: [(String, AnyView)] = [
            ("profile", AnyView(ProfileTabView())),
            ("people", AnyView(ProfilePage { ProfileBackHeader(title: L("사람들", "People")) } content: {
                Text(L("Arca 계정에 저장한 사람들", "People kept in your Arca account"))
                    .arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute).frame(maxWidth: .infinity)
                ProfilePeopleGroups(people: ProfileCraftFixtures.people)
            })),
            ("connections", AnyView(ProfileConnectionsView(hub: ConnectorHub())))
        ]
        for scheme in [ColorScheme.light, .dark] {
            for (name, view) in scenes {
                let renderer = ImageRenderer(content: view
                    .environment(\.profileSnapshot, true)
                    .safeAreaInset(edge: .bottom, spacing: 0) {
                        ArcaFloatingTabBar(selection: .constant(.connect)).padding(.bottom, 21)
                            .frame(maxWidth: .infinity).background(ArcaTheme.bg)
                    }
                    .padding(.top, 60).background(ArcaTheme.bg)
                    .environment(\.colorScheme, scheme).frame(width: 440, height: 956))
                renderer.scale = 2
                guard let image = renderer.cgImage else { continue }
                let rep = NSBitmapImageRep(cgImage: image)
                try? rep.representation(using: .png, properties: [:])?
                    .write(to: directory.appendingPathComponent("\(name)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
    }
}
#endif
#endif
#if DEBUG && os(macOS)

extension ProfilePeopleView {
    static func presentationFixture(_ state: String) -> some View {
        let populated = ["search", "pagination", "page-error", "korean"].contains(state)
        let people = state == "korean" ? [BrainPerson(
            id: "fictional-korean", slug: "people/fictional-korean", name: "김서하 연구 협력 담당자",
            company: "가상의 긴 이름을 가진 연구 협력 스튜디오", role: "프로덕트 디자이너", encounterCount: 1)] : ProfileCraftFixtures.people
        return ProfilePage {
            ArcaHeaderTitlePill(title: L("사람들", "People"), desktop: true)
        } content: {
            MacPeopleListContent(people: populated ? people : [], query: .constant(state == "search" ? "Alexandria Rowan Juniper" : ""),
                                 searching: ["search", "empty", "korean"].contains(state), loading: ["busy", "pagination"].contains(state),
                                 failed: ["error", "page-error"].contains(state), failedReset: state != "page-error",
                                 nextOffset: state == "pagination" ? 3 : nil,
                                 caption: L("Arca 계정에 저장한 사람들", "People kept in your Arca account")) { _ in }
        }
        .allowsHitTesting(false)
    }
}

extension ProfilePersonView {
    static func historyFixture(_ state: String) -> some View {
        ArcaInfoCard {
            ProfileCardTitle(title: L("서하님과의 만남", "With Alexandria Rowan Juniper"), symbol: "clock")
            MacPersonHistoryStatus(loading: state == "busy", failed: state != "busy", hasDetail: state == "refresh-error", onRetry: {}) {
                ArcaInfoFields {
                    ArcaInfoField(label: L("만난 횟수", "Times met"), value: "2")
                    ArcaInfoField(label: L("최근 만남", "Last met"), value: L("가상의 연구 협력 회의", "Fictional research collaboration meeting"))
                }
            }
        }
        .allowsHitTesting(false)
    }
}
#endif
