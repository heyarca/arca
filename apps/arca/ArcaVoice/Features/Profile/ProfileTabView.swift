import SwiftUI
import ArcaVoiceKit
#if os(macOS)
import AppKit
#endif

struct ProfileTabView: View {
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

    private var name: String {
        [profile.displayName, AccountDefaults.string("cloudAccountName") ?? "", ownerName]
            .first { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty } ?? L("나", "Me")
    }

    var body: some View {
        NavigationStack(path: $previewPath) {
            ProfilePage {
                ArcaFloatingHeader {
                    ArcaHeaderRoundButton(symbol: "gearshape", label: L("설정", "Settings")) { settings = true }
                } center: {
                    ArcaHeaderIdentity(name: name.split(separator: " ").first.map(String.init) ?? name) {
                        ProfileIdentityAvatar(name: name, photo: photo, url: profile.avatarUrl, size: 58)
                    }
                } trailing: {
                    ArcaHeaderCapsuleButton(title: L("편집", "Edit")) { editing = true }
                }
            } content: {
                if !profile.headline.isEmpty || !profile.company.isEmpty {
                    Text([profile.headline, profile.company].filter { !$0.isEmpty }.joined(separator: " · "))
                        .arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                        .frame(maxWidth: .infinity)
                }
                ArcaInfoCard { ProfileConnectLink() }
                ArcaActionCard(caption: L("만난 사람들", "People you met"), symbol: "person.2") {
                    NavigationLink { ProfilePeopleView() } label: {
                        HStack(spacing: 0) {
                            if let peopleCount {
                                Text(L("\(peopleCount)명 · ", "\(peopleCount) people · ")).foregroundStyle(ArcaTheme.mute)
                            }
                            Text(L("모두 보기", "See everyone"))
                        }
                        .frame(maxWidth: .infinity, minHeight: 50)
                    }
                    .buttonStyle(.plain)
                }
                .overlay(alignment: .topTrailing) {
                    HStack(spacing: -6) {
                        ForEach(recentPeople.prefix(3)) { person in
                            ProfileIdentityAvatar(name: person.name, personID: person.id, size: 22)
                                .overlay(Circle().stroke(ArcaTheme.surface, lineWidth: 2))
                        }
                    }
                    .padding(.top, 19).padding(.trailing, 18)
                    .accessibilityHidden(true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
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
                            .navigationTitle(L("ARCA 계정", "ARCA account"))
                            #if os(iOS)
                            .navigationBarTitleDisplayMode(.inline)
                            #endif
                    } label: {
                        ProfileSettingsRow(title: L("ARCA 계정", "ARCA account"), value: accountLabel)
                    }
                    NavigationLink { ProfileVoiceSettingsView() } label: {
                        ProfileSettingsRow(title: L("내 목소리", "Your voice"), value: L("받아쓰기", "Transcription"))
                    }
                    NavigationLink { ProfileConnectionsView(hub: hub) } label: {
                        ProfileSettingsRow(title: L("연결된 앱", "Connected apps"), value: hub.lastError == nil ? "\(hub.accounts.count)" : "—")
                    }
                    NavigationLink {
                        BrainView().analyticsScreen("메모리").analyticsPrivate().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark()
                            .navigationTitle(L("메모리", "Memory"))
                            #if os(iOS)
                            .navigationBarTitleDisplayMode(.inline)
                            #endif
                    } label: {
                        ProfileSettingsRow(title: L("메모리", "Memory"), value: "")
                    }
                    NavigationLink { SettingsView() } label: {
                        ProfileSettingsRow(title: L("모든 설정", "All settings"), value: "", separator: false)
                    }
                    Color.clear.frame(height: 6)
                }
                .buttonStyle(.plain)
            }
            .navigationDestination(isPresented: $editing) { ProfileView() }
            .navigationDestination(isPresented: $settings) { SettingsView() }
            .task {
                #if DEBUG
                if let scene = UserDefaults.standard.string(forKey: "arcaProfileScene"), previewPath.isEmpty {
                    previewPath = [scene]
                }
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
                case "person": ProfilePersonView(person: ProfileCraftFixtures.person)
                case "connections": ProfileConnectionsView(hub: hub)
                case "voice": ProfileVoiceSettingsView()
                case "settings": SettingsView()
                default: EmptyView()
                }
            }
            #endif
            .onReceive(NotificationCenter.default.publisher(for: .arcaCloudLinked)) { _ in
                Task { await refreshIdentity(); await refreshConnectionsAndPeople() }
            }
        }
    }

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

private struct ProfilePage<Header: View, Content: View>: View {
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
            } else { ScrollView { pageContent } }
            #else
            ScrollView { pageContent }
            #endif
        }
        .background(ArcaTheme.bg.ignoresSafeArea())
        .safeAreaInset(edge: .top, spacing: 0) {
            header().padding(.horizontal, 16).padding(.top, 6).padding(.bottom, 1)
                .frame(maxWidth: .infinity).background(ArcaTheme.bg.opacity(0.95))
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
    var body: some View {
        ArcaFloatingHeader {
            ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) { dismiss() }
        } center: {
            ArcaHeaderTitlePill(title: title)
        } trailing: { EmptyView() }
    }
}

private struct ProfileCardTitle: View {
    var title: String
    var symbol: String
    var body: some View {
        Label(title, systemImage: symbol)
            .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct ProfileSettingsRow: View {
    var title: String
    var value: String
    var separator = true
    var body: some View {
        ArcaListRow(height: 44, showsSeparator: separator) {
            HStack(spacing: 8) {
                Text(title)
                Spacer(minLength: 8)
                if !value.isEmpty { Text(value).foregroundStyle(ArcaTheme.mute) }
                Image(systemName: "chevron.right").font(.system(size: 16, weight: .semibold)).foregroundStyle(ArcaTheme.mute).accessibilityHidden(true)
            }
            .contentShape(Rectangle())
        }
    }
}

private struct ProfileIdentityAvatar: View {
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
            if personID == nil { Circle().stroke(.white.opacity(0.9), lineWidth: 1.5) }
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

private struct ProfileConnectLink: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ProfileCardTitle(title: "ARCA Connect", symbol: "person.crop.rectangle")
            Text(L("명함과 반지는 ARCA Connect 앱에서 설정해요", "Set up your card and ring in the ARCA Connect app"))
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            Link(destination: URL(string: "https://ring.heyarca.app")!) {
                ArcaInsetPill { Label(L("웹사이트 열기", "Open website"), systemImage: "arrow.up.right") }
            }
            .buttonStyle(.plain)
        }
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
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) { dismiss() }
            } center: {
                ArcaHeaderTitlePill(title: L("사람들", "People"))
            } trailing: {
                ArcaHeaderRoundButton(symbol: "magnifyingglass", label: L("검색", "Search")) {
                    searching.toggle()
                    if !searching { query = "" }
                }
            }
        } content: {
            if searching {
                TextField(L("이름, 회사, 이메일 검색", "Search name, company, email"), text: $query)
                    .textFieldStyle(.roundedBorder).submitLabel(.search)
            }
            Text(L("ARCA 계정에 저장한 사람들", "People kept in your ARCA account"))
                .arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                .frame(maxWidth: .infinity)
            if people.isEmpty {
                if loading { ProgressView().frame(maxWidth: .infinity).padding() }
                else {
                    ArcaInfoCard {
                        ProfileCardTitle(title: failed ? L("불러오지 못했어요", "Couldn't load people") : L("아직 만난 사람이 없어요", "No people yet"), symbol: "person.2")
                        Text(failed
                             ? L("연결 상태와 ARCA 계정을 확인한 뒤 다시 시도해주세요.", "Check your connection and ARCA account, then try again.")
                             : (query.isEmpty ? L("회의 참가자를 연결하거나 ARCA Connect에서 만난 사람이 여기에 보여요.", "People linked to meeting speakers or met in ARCA Connect appear here.") : L("검색 조건에 맞는 사람이 없어요.", "No people match your search.")))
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
                    NavigationLink { ProfilePersonView(person: person) } label: {
                        ArcaListRow(showsSeparator: person.id != rows.last?.id) {
                            HStack(spacing: 12) {
                                ProfileIdentityAvatar(name: person.name, personID: person.id, size: 40)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(person.name).arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                                    if !person.subtitle.isEmpty {
                                        Text(person.subtitle).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                                    }
                                    if person.lastMetAt != nil || person.lastPlace != nil {
                                        HStack(spacing: 5) {
                                            Image(systemName: "mappin.and.ellipse").font(.system(size: 13)).accessibilityHidden(true)
                                            Text(ProfilePersonView.metLabel(person))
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
                }
            }
        }
    }
}

struct ProfilePersonView: View {
    let person: BrainPerson
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ProfilePage {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) { dismiss() }
            } center: {
                ArcaHeaderIdentity(name: person.name.split(separator: " ").first.map(String.init) ?? person.name) { ProfileIdentityAvatar(name: person.name, personID: person.id, size: 58) }
            } trailing: { EmptyView() }
        } content: {
            if !person.subtitle.isEmpty {
                Text(person.subtitle).arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                    .frame(maxWidth: .infinity)
            }
            ArcaInfoCard {
                ProfileCardTitle(title: L("연락처", "Contact"), symbol: "person.crop.rectangle")
                ArcaInfoFields {
                    ForEach(person.emails, id: \.self) { email in
                        ArcaInfoField(label: L("이메일", "Email"), value: email)
                    }
                    ForEach(person.phones, id: \.self) { phone in
                        ArcaInfoField(label: L("전화번호", "Phone"), value: phone)
                    }
                    if person.emails.isEmpty && person.phones.isEmpty {
                        Text(L("저장된 연락처가 없어요.", "No contact details saved."))
                            .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                    }
                }.textSelection(.enabled)
            }
            ArcaInfoCard {
                ProfileCardTitle(title: L("만남", "Encounters"), symbol: "clock")
                ArcaInfoFields {
                    ArcaInfoField(label: L("만난 횟수", "Times met"), value: "\(person.encounterCount)")
                    if person.lastMetAt != nil || person.lastPlace != nil {
                        ArcaInfoField(label: L("최근 만남", "Last met"), value: Self.metLabel(person))
                    }
                    ArcaInfoField(label: L("기억 동의", "Consent to remember"), value: consent)
                }
            }
        }
        .analyticsPrivate()
    }

    private var consent: String {
        switch person.recordingConsent {
        case true: L("동의했어요", "Agreed")
        case false: L("동의하지 않았어요", "Not agreed")
        case nil: L("아직 확인하지 않았어요", "Not asked")
        }
    }

    static func metLabel(_ person: BrainPerson) -> String {
        [person.lastPlace, person.lastMetAt.map { $0.formatted(date: .abbreviated, time: .omitted) }]
            .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

struct ProfileConnectionsView: View {
    let hub: ConnectorHub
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
                    NavigationLink {
                        ConnectorsView().background(ArcaTheme.bg.ignoresSafeArea()).arcaLegacyDark()
                    } label: {
                        ArcaListRow(showsSeparator: connector.id != rows.last?.id) {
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
                                if connected {
                                    HStack(spacing: 5) {
                                        Circle().fill(Color(hex: 0x23A55A)).frame(width: 6, height: 6)
                                        Text(L("연결됨", "Connected")).arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                                            .foregroundStyle(ArcaTheme.dim)
                                    }
                                } else {
                                    Text(L("연결하기", "Connect")).arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                                        .padding(.vertical, 7).padding(.horizontal, 13).arcaGlass(radius: 15)
                                }
                            }
                            .padding(.vertical, 5)
                        }
                    }.buttonStyle(.plain)
                }
                Color.clear.frame(height: 8)
            }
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
    static let person = BrainPerson(
        id: "preview-jiwoo", slug: "people/jiwoo-kim", name: "Jiwoo Kim", company: "Voyager VC", role: "Partner",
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
@MainActor
enum ProfileCraftPreviews {
    static func renderAll(into directory: URL) {
        let scenes: [(String, AnyView)] = [
            ("profile", AnyView(ProfileTabView())),
            ("people", AnyView(ProfilePage { ProfileBackHeader(title: L("사람들", "People")) } content: {
                Text(L("ARCA 계정에 저장한 사람들", "People kept in your ARCA account"))
                    .arcaTypography(size: 12, lineHeight: 18).foregroundStyle(ArcaTheme.mute).frame(maxWidth: .infinity)
                ProfilePeopleGroups(people: ProfileCraftFixtures.people)
            })),
            ("person", AnyView(ProfilePersonView(person: ProfileCraftFixtures.person))),
            ("connections", AnyView(ProfileConnectionsView(hub: ConnectorHub())))
        ]
        for scheme in [ColorScheme.light, .dark] {
            for (name, view) in scenes {
                let renderer = ImageRenderer(content: view
                    .environment(\.profileSnapshot, true)
                    .safeAreaInset(edge: .bottom, spacing: 0) {
                        ArcaFloatingTabBar(selection: .constant(.profile)).padding(.bottom, 21)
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
