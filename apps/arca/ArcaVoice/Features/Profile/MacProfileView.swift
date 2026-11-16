#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct MacProfileView: View {
    var onNavigate: (ArcaSection) -> Void
    var onTry: (String) -> Void
    var destination: ArcaSection = .profile
    @Query private var facts: [MemoryFact]
    @Environment(\.modelContext) private var modelContext
    @AppStorage("ownerName") private var ownerName = ""
    @AppStorage("notchStyle") private var notchStyle = "cozy"
    @AppStorage("autonomyLevel") private var autonomyRaw = AutonomyLevel.readOnly.rawValue
    @State private var profile = ArcaProfileClient.Profile()
    @State private var handles: [ConnectHandle] = []
    @State private var recentPeople: [BrainPerson] = []
    @State private var peopleCount: Int?
    @State private var photo: Data?
    @State private var loading = false
    @State private var failed = false
    @State private var loaded = false
    @State private var refreshGeneration = 0
    @State private var readySkillCount: Int?
    @State private var editing = false
    @State private var settings = false
    @State private var skills = false
    @State private var shop = false
    @State private var hub = ConnectorHub()
    @State private var progress = CompanionProgress.shared
    @State private var language = ArcaLanguage.shared

    private var name: String {
        [profile.displayName, AccountDefaults.string("cloudAccountName") ?? "", ownerName]
            .first { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty } ?? L("나", "Me")
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                HStack(alignment: .top) {
                    Color.clear.frame(width: 150, height: 43)
                    Spacer(minLength: 0)
                    ArcaHeaderIdentity(name: name.split(separator: " ").first.map(String.init) ?? name, desktop: true) {
                        ProfileIdentityAvatar(name: name, photo: photo, url: profile.avatarUrl, size: 58)
                    }
                    Spacer(minLength: 0)
                    ArcaHeaderCapsuleButton(title: L("편집", "Edit"), desktop: true) { editing = true }
                        .frame(width: 150, height: 43, alignment: .trailing)
                }
                .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8)
                GeometryReader { geometry in
                    ScrollView {
                        if geometry.size.width >= 1186 {
                            HStack(alignment: .top, spacing: 12) {
                                firstColumn.frame(width: 394)
                                secondColumn.frame(width: 394)
                                thirdColumn.frame(width: 342)
                            }.frame(maxWidth: .infinity)
                        } else {
                            LazyVGrid(columns: [GridItem(.adaptive(minimum: 342, maximum: 394), spacing: 12)], alignment: .center, spacing: 12) {
                                myCard.frame(maxHeight: .infinity, alignment: .top)
                                settingsCard.frame(maxHeight: .infinity, alignment: .top)
                                growthCard.frame(maxHeight: .infinity, alignment: .top)
                                connectionsCard.frame(maxHeight: .infinity, alignment: .top)
                                thirdColumn.frame(maxHeight: .infinity, alignment: .top)
                            }
                        }
                    }.padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 16)
                }
            }
            .background(ArcaTheme.bg).foregroundStyle(ArcaTheme.ink)
            .navigationDestination(isPresented: $editing) { ProfileView().macProfileDestination().onDisappear(perform: reload) }
            .navigationDestination(isPresented: $settings) { SettingsView().macProfileDestination().onDisappear(perform: reload) }
            .navigationDestination(isPresented: $skills) { SkillsView(onTry: onTry).macProfileDestination() }
            .navigationDestination(isPresented: $shop) { ShopView().macProfileDestination() }
            .task(id: refreshGeneration) { await refresh() }
            .onReceive(NotificationCenter.default.publisher(for: .arcaCloudLinked)) { _ in reload() }
        }
        .onAppear { openDestination() }
        .onChange(of: destination) { _, _ in openDestination() }
        .onChange(of: settings) { _, value in if !value, destination == .settings { onNavigate(.profile) } }
        .onChange(of: skills) { _, value in if !value, destination == .skills { onNavigate(.profile) } }
        .onChange(of: shop) { _, value in if !value, destination == .shop { onNavigate(.profile) } }
    }

    private var firstColumn: some View {
        VStack(spacing: 12) { myCard; settingsCard }
    }
    private var secondColumn: some View {
        VStack(spacing: 12) { growthCard; connectionsCard }
    }
    private var thirdColumn: some View {
        VStack(spacing: 12) {
            ArcaActionCard(caption: L("만난 사람들", "People you met"), symbol: "person.2", symbolSize: 13) {
                NavigationLink { ProfilePeopleView().macProfileDestination(hasBackHeader: true) } label: {
                    HStack(spacing: 0) {
                        if let peopleCount { Text(L("\(peopleCount)명 · ", "\(peopleCount) people · ")).fontWeight(.regular).foregroundStyle(ArcaTheme.mute) }
                        Text(L("모두 보기", "See everyone"))
                    }.frame(maxWidth: .infinity, minHeight: 50).contentShape(Capsule())
                }.buttonStyle(.plain).arcaInteractiveCursor()
            }
            .overlay(alignment: .topTrailing) {
                HStack(spacing: -6) {
                    ForEach(recentPeople.prefix(3)) { person in
                        ProfileIdentityAvatar(name: person.name, personID: person.id, size: 22)
                            .overlay(Circle().stroke(ArcaTheme.surface, lineWidth: 2))
                    }
                }.padding(.top, 19).padding(.trailing, 18).accessibilityHidden(true)
            }
            ArcaActionCard(caption: L("메모리", "Memory"), symbol: "point.3.connected.trianglepath.dotted", symbolAsset: "MacSidebarMemory") {
                Button { onNavigate(.memory) } label: {
                    (Text(L("\(facts.count)개의 기억 · ", "\(facts.count) memories · ")).fontWeight(.regular).foregroundColor(ArcaTheme.mute) + Text(L("그래프 열기", "Open the graph")))
                        .frame(maxWidth: .infinity, minHeight: 50).contentShape(Capsule())
                }.buttonStyle(.plain).arcaInteractiveCursor()
            }
            if !ArcaEdition.isBeta {
                ArcaActionCard(caption: L("컨디션", "Condition"), symbol: "waveform.path.ecg", symbolAsset: "MacSidebarCondition") {
                    Button { onNavigate(.condition) } label: {
                        (Text(L("준비도 \(VitalsEngine.shared.ringScore.map(String.init) ?? "—") · ", "Readiness \(VitalsEngine.shared.ringScore.map(String.init) ?? "—") · ")).fontWeight(.regular).foregroundColor(ArcaTheme.mute) + Text(L("오늘 보기", "See today")))
                            .frame(maxWidth: .infinity, minHeight: 50).contentShape(Capsule())
                    }.buttonStyle(.plain).arcaInteractiveCursor()
                }
            }
            devicesCard
        }.frame(maxWidth: 342)
    }

    private var myCard: some View {
        ArcaInfoCard {
            HStack(spacing: 8) {
                ProfileCardTitle(title: L("내 명함", "My card"), symbol: "person.text.rectangle")
                if let handle = handles.first {
                    Text(handle.ringURL?.absoluteString.replacingOccurrences(of: "https://", with: "") ?? handle.handle)
                        .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.dim).lineLimit(1)
                }
            }
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 12) {
                    ProfileIdentityAvatar(name: name, photo: photo, url: profile.avatarUrl, size: 48)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(name).arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                        if !profile.company.isEmpty {
                            Text(profile.company).arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
                if !profile.headline.isEmpty { Text(profile.headline).arcaTypography(size: 15, lineHeight: 20, tracking: -0.15) }
            }.padding(14).frame(maxWidth: .infinity, alignment: .leading)
                .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 20))
                .overlay(RoundedRectangle(cornerRadius: 20).strokeBorder(ArcaTheme.ink.opacity(0.05)))
            if let handle = handles.first {
                HStack(spacing: 8) {
                    Link(destination: handle.ringURL ?? URL(string: "https://ring.heyarca.app")!) {
                        ArcaInsetPill { Text(L("ARCA Connect 열기", "Open ARCA Connect")) }
                    }.arcaInteractiveCursor()
                    if let url = handle.shareURL {
                        ShareLink(item: url) { ArcaInsetPill { Text(L("링크 공유", "Share link")) } }
                            .arcaInteractiveCursor()
                    }
                }.buttonStyle(.plain)
                .contextMenu {
                    ForEach(handles, id: \.relayOwnerId) { handle in
                        if let url = handle.shareURL { ShareLink(item: url) { Text(handle.handle) } }
                    }
                }
            } else {
                ProfileConnectLink()
            }
            if loading {
                ProgressView(L("연결 정보를 불러오는 중", "Loading Connect link"))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            }
            if failed {
                Text(L("새로 불러오지 못했어요. 다시 시도해주세요.", "Couldn't refresh your profile. Try again."))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                Button(L("다시 시도", "Try again"), action: reload).buttonStyle(MacSettingsButtonStyle())
            }
        }
    }

    private var settingsCard: some View {
        ArcaListCard {
            HStack {
                ProfileCardTitle(title: L("설정", "Settings"), symbol: "gearshape")
                Button { settings = true } label: {
                    Text("⌘,").arcaTypography(size: 11, lineHeight: 14, weight: .semibold)
                        .frame(height: 14)
                        .foregroundStyle(ArcaTheme.mute).padding(.horizontal, 6).padding(.vertical, 2)
                        .background(ArcaTheme.ink.opacity(0.07), in: RoundedRectangle(cornerRadius: 6))
                }.buttonStyle(.plain).arcaInteractiveCursor().accessibilityLabel(L("모든 설정", "All settings"))
            }.padding(.horizontal, 18).padding(.top, 21).padding(.bottom, 6)
            Button { settings = true } label: { ProfileSettingsRow(title: L("언어", "Language"), value: language.choice.label) }
                .arcaInteractiveCursor()
            Button { settings = true } label: { ProfileSettingsRow(title: L("노치의 ARCA", "ARCA in the notch"), value: notchStyle == "cozy" ? L("포근하게", "Cozy") : L("깔끔하게", "Clean")) }
                .arcaInteractiveCursor()
            Button { settings = true } label: { ProfileSettingsRow(title: L("플로팅 ARCA", "Floating ARCA"), value: (UserDefaults.standard.object(forKey: FloatingCompanionController.enabledKey) as? Bool ?? true) ? L("켜짐", "On") : L("꺼짐", "Off")) }
                .arcaInteractiveCursor()
            Button { settings = true } label: { ProfileSettingsRow(title: L("ARCA가 혼자 할 수 있는 일", "What ARCA may do alone"), value: AutonomyLevel(rawValue: autonomyRaw)?.label ?? "") }
                .arcaInteractiveCursor()
            NavigationLink { StorageSettingsView().macProfileDestination() } label: { ProfileSettingsRow(title: L("저장 공간", "Storage"), value: StorageJanitor.format(StorageJanitor.shared.report.audioBytes + StorageJanitor.shared.report.dayLogBytes + StorageJanitor.shared.report.logBytes), separator: false) }
                .arcaInteractiveCursor()
            Color.clear.frame(height: 6)
        }.buttonStyle(.plain)
        .contextMenu {
            Button(L("모든 설정", "All settings")) { settings = true }
        }
    }

    private var growthCard: some View {
        ArcaInfoCard(bottomPadding: 6) {
            ProfileCardTitle(title: "ARCA", symbol: "sparkles")
            HStack(spacing: 14) {
                ArcaPet(size: 64, mood: .idle)
                VStack(alignment: .leading, spacing: 6) {
                    Text(L("레벨 \(progress.level)", "Level \(progress.level)"))
                        .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    GeometryReader { geometry in
                        Capsule().fill(ArcaTheme.progressTrack)
                            .overlay(alignment: .leading) {
                                Capsule().fill(ArcaTheme.ember)
                                    .frame(width: geometry.size.width * CGFloat(progress.xpIntoLevel) / CGFloat(progress.xpPerLevel))
                            }
                    }.frame(height: 6)
                    Text(L("다음 레벨까지 \(progress.xpIntoLevel) / \(progress.xpPerLevel) XP", "\(progress.xpIntoLevel) / \(progress.xpPerLevel) XP to level \(progress.level + 1)"))
                        .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
                }
            }
            if !ArcaEdition.isBeta {
                VStack(spacing: 0) {
                    NavigationLink { SkillsView(onTry: onTry).macProfileDestination() } label: { ProfileSettingsRow(title: L("스킬", "Skills"), value: readySkillCount.map { L("\(SkillsView.catalog.count)개 중 \($0)개", "\($0) of \(SkillsView.catalog.count)") } ?? L("불러오는 중", "Loading…")) }
                        .arcaInteractiveCursor()
                    NavigationLink { ShopView().macProfileDestination() } label: { ProfileSettingsRow(title: L("코트", "Coats"), value: L("\(progress.ownedSkinIds.count)개 보유", "\(progress.ownedSkinIds.count) owned"), separator: false) }
                        .arcaInteractiveCursor()
                }.padding(.horizontal, -18)
            }
        }.buttonStyle(.plain)
        .contextMenu { NavigationLink { SkinsView().macProfileDestination() } label: { Text(L("스킨", "Skins")) } }
    }

    private var connectionsCard: some View {
        ArcaListCard {
            ProfileCardTitle(title: L("연결된 앱", "Connected apps"), symbol: "link")
                .padding(.horizontal, 18).padding(.top, 21).padding(.bottom, 6)
            ForEach(["GMAIL", "GOOGLECALENDAR", "SLACK"], id: \.self) { slug in
                NavigationLink { ConnectorsView().macProfileDestination().onDisappear(perform: reload) } label: {
                    HStack(spacing: 9) {
                        Group {
                            if slug == "SLACK" {
                                Image(systemName: "number").font(.system(size: 18))
                            } else {
                                Image(slug == "GMAIL" ? "MacChatMail" : "MacActionsCalendar").resizable()
                                    .renderingMode(.template).frame(width: 18, height: 18)
                            }
                        }.frame(width: 18).foregroundStyle(ArcaTheme.dim).accessibilityHidden(true)
                        Text(slug == "GMAIL" ? "Gmail" : slug == "SLACK" ? "Slack" : "Google Calendar")
                        Spacer(minLength: 0)
                        Text(hub.accounts[slug] == nil ? L("연결", "Connect") : L("연결됨", "Connected"))
                            .foregroundStyle(hub.accounts[slug] == nil ? ArcaTheme.link : ArcaTheme.mute)
                        if hub.accounts[slug] != nil {
                            ArcaRowChevron()
                        }
                    }.arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                        .frame(height: 44).padding(.horizontal, 18)
                        .overlay(alignment: .bottom) { if slug != "SLACK" { ArcaTheme.line.frame(height: 1).padding(.horizontal, 18) } }
                        .padding(.bottom, slug == "SLACK" ? 0 : 1)
                        .contentShape(Rectangle())
                }.arcaInteractiveCursor()
            }
            Color.clear.frame(height: 6)
        }.buttonStyle(.plain)
        .contextMenu { NavigationLink { ConnectorsView().macProfileDestination().onDisappear(perform: reload) } label: { Text(L("모든 연결", "All connectors")) } }
    }

    private var devicesCard: some View {
        MacProfileDevicesCard()
    }

    private func openDestination() {
        settings = destination == .settings
        skills = destination == .skills
        shop = destination == .shop
    }

    private func reload() {
        loaded = false
        refreshGeneration += 1
    }

    private func refresh() async {
        guard !loaded else { return }
        loaded = true
        loading = true
        failed = false
        if StorageJanitor.shared.report == StorageJanitor.Report() {
            StorageJanitor.shared.measure(context: modelContext)
        }
        photo = ProfilePhotoStore.load()
        let updatedProfile = await ArcaProfileClient.fetch()
        let updatedHandles = await PeopleClient.connectHandles()
        let people = await PeopleClient.page()
        guard !Task.isCancelled else { return }
        if let updatedProfile { profile = updatedProfile }
        if let updatedHandles { handles = updatedHandles.sorted { $0.handle.localizedStandardCompare($1.handle) == .orderedAscending } }
        if let people { recentPeople = people.people; peopleCount = people.nextOffset == nil ? people.people.count : nil }
        await hub.refresh()
        guard !Task.isCancelled else { return }
        readySkillCount = SkillsView.catalog.filter { SkillsView.isAwake($0, accounts: hub.accounts) }.count
        failed = updatedProfile == nil || updatedHandles == nil || people == nil
        loading = false
    }
}

#if DEBUG
import AppKit

extension MacProfileView {
    static func fixture(_ state: String) -> MacProfileView {
        var profile = ArcaProfileClient.Profile()
        profile.displayName = state == "korean" ? "서하 윤" : state == "long" ? "Alexandria Rowan Juniper Research Studio" : "Mira Rowan"
        profile.company = state == "long" ? "Fictional Juniper Research and Community Design Studio" : "Juniper Studio"
        profile.headline = state == "korean" ? "사람과 에이전트가 함께 일하는 방법을 만들어요." : "Building thoughtful tools for people and their work."
        var view = MacProfileView(onNavigate: { _ in }, onTry: { _ in })
        view._profile = State(initialValue: profile)
        view._handles = State(initialValue: state == "empty" ? [] : [ProfileCraftFixtures.handle])
        view._recentPeople = State(initialValue: state == "empty" ? [] : people(state))
        view._peopleCount = State(initialValue: state == "empty" ? 0 : people(state).count)
        view._loading = State(initialValue: state == "loading")
        view._failed = State(initialValue: state == "error")
        view._loaded = State(initialValue: true)
        view._readySkillCount = State(initialValue: state == "connected" ? 4 : 2)
        if state == "connected" { view._hub = State(initialValue: ConnectorHub.profileFixture()) }
        if state == "photo" { view._photo = State(initialValue: portrait()) }
        return view
    }

    private static func portrait() -> Data? {
        let image = NSImage(size: NSSize(width: 96, height: 96), flipped: false) { bounds in
            NSColor(calibratedRed: 0.93, green: 0.81, blue: 0.61, alpha: 1).setFill()
            NSBezierPath(rect: bounds).fill()
            NSColor(calibratedRed: 0.25, green: 0.39, blue: 0.58, alpha: 1).setFill()
            NSBezierPath(ovalIn: NSRect(x: 29, y: 43, width: 38, height: 40)).fill()
            NSBezierPath(ovalIn: NSRect(x: 10, y: -24, width: 76, height: 74)).fill()
            return true
        }
        return image.tiffRepresentation.flatMap { NSBitmapImageRep(data: $0)?.representation(using: .png, properties: [:]) }
    }

    private static func people(_ state: String) -> [BrainPerson] {
        guard state == "many" else { return ProfileCraftFixtures.people }
        return (1...40).map { index in
            BrainPerson(id: "fictional-\(index)", slug: "people/fictional-\(index)", name: "Fictional guest \(index)", encounterCount: 1)
        }
    }
}

#endif
#endif
