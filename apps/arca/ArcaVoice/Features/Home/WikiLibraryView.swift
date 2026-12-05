import SwiftUI
import SwiftData
import ArcaVoiceKit

// design/v5-taste — UNBUILT. Library = 위키 | 회의록.
//
// Nothing new is stored. The wiki is the same markdown `UserWikiView` already
// generates and saves under "userWikiMarkdown"; this only splits it at its `##`
// headings (WikiGenerator always writes 프로필 / 하는 일 / 진행 중인 프로젝트 /
// 사람들과의 관계 / 성향과 취향 / 최근 타임라인) so each chapter can be read as
// its own page.

struct WikiChapter: Identifiable, Hashable {
    let number: Int
    let title: String
    let body: String
    var id: Int { number }

    /// The row's compact renderer keeps block context and applies its line cap.
    var excerpt: String { body }

    /// Level-3 and bold-only headings from the chapter's block grammar.
    var sections: [String] {
        MarkdownBlockParser.parse(body).compactMap { block in
            if case .heading(3, let text) = block { return text }
            return nil
        }
    }

    /// Splits the generated wiki at `## ` headings. Text before the first
    /// heading (if any) is dropped from the index — it's the page title.
    static func split(_ markdown: String) -> [WikiChapter] {
        var out: [WikiChapter] = []
        var title: String?
        var lines: [String] = []
        func flush() {
            if let title { out.append(WikiChapter(number: out.count + 1, title: title,
                                                  body: lines.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines))) }
            lines = []
        }
        for line in markdown.components(separatedBy: "\n") {
            if line.hasPrefix("## ") {
                flush()
                title = String(line.dropFirst(3)).trimmingCharacters(in: .whitespaces)
            } else {
                lines.append(line)
            }
        }
        flush()
        return out
    }
}

#if os(macOS)
struct MacWikiChapterList: View {
    @Binding var selection: Int?
    var searchText: String
    @State private var markdown = ""

    private var chapters: [WikiChapter] { WikiChapter.split(markdown) }
    private var filteredChapters: [WikiChapter] {
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
        return chapters.filter {
            query.isEmpty || $0.title.localizedStandardContains(query) || $0.body.localizedStandardContains(query)
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                VStack(spacing: 2) {
                    Button { selection = nil } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(L("전체 위키", "All wiki"))
                                .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                                .foregroundStyle(ArcaTheme.ink)
                            Text(WikiTitle.display(AppServices.shared.ownerDisplayName))
                                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                                .lineLimit(1)
                        }
                        .modifier(MacLibraryRowSurface(selected: selection == nil))
                    }
                    .buttonStyle(.plain)
                    .arcaInteractiveCursor()
                }
                .padding(6)
                .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
                if !filteredChapters.isEmpty {
                    VStack(spacing: 8) {
                        HStack {
                            Text(L("목차", "Chapters"))
                            Spacer()
                            Text("\(filteredChapters.count)")
                        }
                        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                        .foregroundStyle(ArcaTheme.mute).padding(.horizontal, 8)
                        .accessibilityAddTraits(.isHeader)
                        VStack(spacing: 2) {
                            ForEach(filteredChapters) { chapter in
                                Button { selection = chapter.number } label: {
                                    VStack(alignment: .leading, spacing: 2) {
                                        MarkdownInlineText(chapter.title, allowsLinks: false)
                                            .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                                            .foregroundStyle(ArcaTheme.ink).lineLimit(1)
                                        MarkdownInlineText(chapter.excerpt, allowsLinks: false)
                                            .arcaTypography(size: 13, lineHeight: 18)
                                            .foregroundStyle(ArcaTheme.dim).lineLimit(1)
                                    }
                                    .modifier(MacLibraryRowSurface(selected: selection == chapter.number))
                                }
                                .buttonStyle(.plain)
                                .arcaInteractiveCursor()
                            }
                        }
                        .padding(6)
                        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
                    }
                } else if !searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Text(L("검색 결과가 없어요", "No matching chapters"))
                        .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.mute).padding(12)
                }
            }
        }
        .scrollIndicators(.hidden)
        .onAppear(perform: load)
        .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)) { _ in load() }
    }

    private func load() {
        markdown = AccountDefaults.string("userWikiMarkdown") ?? ""
        if let selection, !chapters.contains(where: { $0.number == selection }) {
            self.selection = nil
        }
    }
}
#endif

struct WikiIndexView: View {
    @Query private var facts: [MemoryFact]
    @Query private var sessions: [RecordingSession]
    @State private var markdown = ""
    @State private var generatedAt: Double = 0
    @State private var open: Set<Int> = []

    private var chapters: [WikiChapter] { WikiChapter.split(markdown) }

    /// "" until the user names themselves — wiki copy falls back via `WikiTitle`.
    private var owner: String { AppServices.shared.ownerDisplayName }

    var body: some View {
        Group { content }
            .onAppear(perform: load)
            // UserWikiScreen writes the same key when it generates.
            .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)) { _ in load() }
    }

    @ViewBuilder private var content: some View {
        if chapters.isEmpty {
            // No wiki yet: the existing screen owns the generate flow.
            VStack(spacing: 0) {
                TodayDigestCard(sessions: sessions)
                    .padding(.bottom, 8)
                UserWikiScreen()
            }
        } else {
            indexBody
        }
    }

    private var indexBody: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Today first: what happened today, then the long book.
            TodayDigestCard(sessions: sessions)
                .padding(.horizontal, -8)
                .padding(.bottom, 28)
            ArcaHeadline(plain: L("\(WikiTitle.ownerLabel(owner, korean: true))에 대해 ",
                                   "The book on \(WikiTitle.ownerLabel(owner, korean: false)), "),
                         ember: L("Arca가 쓴 책.", "by Arca."), style: .title1)
            Text(meta).arcaText(.caption).monospacedDigit()
                .foregroundStyle(ArcaTheme.mute).padding(.top, 10)

            VStack(spacing: 0) {
                ForEach(chapters) { chapter in
                    treeRow(chapter)
                    if chapter.number < chapters.count { ArcaTheme.line.frame(height: 1) }
                }
            }
            .padding(.vertical, 4)
            .arcaCard()
            .padding(.top, 24)
            .padding(.horizontal, -8)
        }
        .padding(.horizontal, 24)
        .padding(.bottom, 32)
    }

    private var meta: String {
        let date = generatedAt > 0
            ? Date(timeIntervalSince1970: generatedAt).formatted(.dateTime.month().day().hour().minute())
            : ""
        return L("\(date) 업데이트 · 회의 \(sessions.count)개와 기억 \(facts.count)개로 썼어요",
                 "Updated \(date) · written from \(sessions.count) meetings and \(facts.count) memories")
    }

    /// Tree view (bencho.dev/blocks/tree-view): a chapter opens its sections
    /// under itself; any row opens the chapter page.
    @ViewBuilder private func treeRow(_ chapter: WikiChapter) -> some View {
        let link = NavigationLink { WikiChapterPage(chapter: chapter, meta: meta) } label: { row(chapter) }
            .buttonStyle(.arcaPress)
        if chapter.sections.isEmpty {
            link
        } else {
            TreeDisclosure(isOpen: Binding(get: { open.contains(chapter.number) },
                                           set: { if $0 { open.insert(chapter.number) } else { open.remove(chapter.number) } })) {
                link
            } children: {
                ForEach(chapter.sections, id: \.self) { section in
                    NavigationLink { WikiChapterPage(chapter: chapter, meta: meta) } label: {
                        MarkdownInlineText(section, allowsLinks: false).arcaText(.sub).foregroundStyle(ArcaTheme.dim).lineLimit(1)
                            .padding(.leading, 54).padding(.trailing, 16).padding(.vertical, 9)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.arcaPress)
                }
                Color.clear.frame(height: 6)
            }
        }
    }

    private func row(_ chapter: WikiChapter) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            Text(String(format: "%02d", chapter.number))
                .font(.system(size: 13, weight: .semibold)).monospacedDigit()
                .foregroundStyle(ArcaTheme.ember)
                .frame(width: 24, alignment: .leading)
            VStack(alignment: .leading, spacing: 2) {
                MarkdownInlineText(chapter.title, allowsLinks: false).arcaText(.headline).foregroundStyle(ArcaTheme.ink)
                MarkdownInlineText(chapter.excerpt, allowsLinks: false).arcaText(.sub).foregroundStyle(ArcaTheme.mute).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16).padding(.vertical, 13)
        .contentShape(Rectangle())
    }

    private func load() {
        markdown = AccountDefaults.string("userWikiMarkdown") ?? ""
        generatedAt = UserDefaults.standard.double(forKey: AccountDefaults.key("userWikiGeneratedAt"))
    }
}

#if os(iOS)
/// Memory › Wiki: the book about me, the people I've met, and my projects.
struct MemoryWikiPane: View {
    enum Kind: Hashable { case me, people, projects }
    @State private var kind: Kind = .me
    @State private var people: [BrainPerson] = []
    @State private var pages: [BrainContext.PageCard] = []
    @State private var loading = false

    /// Brain page slugs: people/…, procs/…, objects/…, arcs/…; anything else is a topic or project.
    private var projectPages: [BrainContext.PageCard] {
        pages.filter { !["people/", "procs/", "objects/", "arcs/"].contains(where: $0.slug.hasPrefix) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 8) {
                chip(.me, L("나", "Me"))
                chip(.people, L("사람", "People"))
                chip(.projects, L("프로젝트", "Projects"))
                Spacer(minLength: 0)
            }
            switch kind {
            case .me:
                WikiIndexView()
            case .people:
                list(people.map { person in
                    (person.id, person.name, [person.company, person.role].compactMap { $0 }.joined(separator: " · "),
                     AnyView(ProfilePersonView(person: person)))
                }, empty: L("아직 만난 사람이 없어요. 회의를 녹음하면 여기에 쌓여요.",
                            "No people yet. They show up here after you record meetings."))
            case .projects:
                list(projectPages.map { page in
                    (page.slug, page.title, page.summary, AnyView(BrainPageView(slug: page.slug, title: page.title)))
                }, empty: L("아직 정리된 프로젝트가 없어요. 대화와 회의가 쌓이면 Arca가 정리해요.",
                            "No projects yet. Arca writes them up as chats and meetings pile up."))
            }
        }
        .task(id: kind) { await load() }
    }

    private func chip(_ value: Kind, _ title: String) -> some View {
        Button { withAnimation(.snappy(duration: 0.2)) { kind = value } } label: {
            Text(title).arcaTypography(size: 14, lineHeight: 18, weight: .semibold)
                .foregroundStyle(kind == value ? ArcaTheme.primaryGlyph : ArcaTheme.ink)
                .padding(.horizontal, 14).frame(height: 34)
                .background(kind == value ? ArcaTheme.primaryButton : ArcaTheme.surface, in: Capsule())
        }
        .buttonStyle(.arcaPress)
        .accessibilityAddTraits(kind == value ? .isSelected : [])
    }

    @ViewBuilder
    private func list(_ rows: [(String, String, String, AnyView)], empty: String) -> some View {
        if rows.isEmpty {
            Text(loading ? L("불러오는 중…", "Loading…") : empty)
                .arcaText(.sub).foregroundStyle(ArcaTheme.mute)
                .frame(maxWidth: .infinity, alignment: .leading).padding(16).arcaCard()
        } else {
            VStack(spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.element.0) { index, row in
                    NavigationLink { row.3 } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(row.1).arcaText(.headline).foregroundStyle(ArcaTheme.ink).lineLimit(1)
                            if !row.2.isEmpty {
                                Text(row.2).arcaText(.sub).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 16).padding(.vertical, 12)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.arcaPress)
                    if index < rows.count - 1 { ArcaTheme.line.frame(height: 1).padding(.leading, 16) }
                }
            }
            .arcaCard()
        }
    }

    private func load() async {
        guard !SidebarFixtureMode.isActive else { return }
        loading = true
        defer { loading = false }
        switch kind {
        case .me: break
        case .people:
            if let list = await PeopleClient.list(limit: 300) { people = list }
        case .projects:
            pages = BrainClient.cachedContext?.pages ?? []
            if let fresh = await BrainClient.refreshContext() { pages = fresh.pages }
        }
    }
}

/// One brain page (a project or topic) as a paper page.
struct BrainPageView: View {
    let slug: String
    let title: String
    @State private var page: BrainClient.Page?
    @State private var failed = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(page?.title ?? title).font(.system(size: 27, weight: .bold)).tracking(-1.2)
                    .foregroundStyle(ArcaTheme.pInk)
                if let page {
                    if !page.summary.isEmpty {
                        Text(page.summary).font(.system(size: 15)).foregroundStyle(ArcaTheme.pMute).padding(.top, 10)
                    }
                    WikiDocument(markdown: page.body).padding(.top, 18)
                } else {
                    Text(failed ? L("페이지를 불러오지 못했어요.", "Couldn't load this page.") : L("불러오는 중…", "Loading…"))
                        .font(.system(size: 15)).foregroundStyle(ArcaTheme.pMute).padding(.top, 14)
                }
            }
            .padding(.horizontal, 24).padding(.top, 26).padding(.bottom, 48)
            .frame(maxWidth: .infinity, alignment: .leading)
            .arcaPaperSheet()
            .padding(.top, 8)
        }
        .scrollContentBackground(.hidden)
        .background { ArcaBackground() }
        .navigationBarTitleDisplayMode(.inline)
        .task {
            page = await BrainClient.page(slug)
            failed = page == nil
        }
    }
}
#endif

/// One chapter as a paper page.
struct WikiChapterPage: View {
    let chapter: WikiChapter
    let meta: String

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(L("\(WikiTitle.display(AppServices.shared.ownerDisplayName, korean: true)) · \(String(format: "%02d", chapter.number))",
                       "\(WikiTitle.display(AppServices.shared.ownerDisplayName, korean: false)) · \(String(format: "%02d", chapter.number))"))
                    .font(.system(size: 12.5, weight: .semibold)).foregroundStyle(ArcaTheme.pMute)
                MarkdownInlineText(chapter.title, tint: ArcaTheme.pInk)
                    .font(.system(size: 27, weight: .bold)).tracking(-1.2)
                    .foregroundStyle(ArcaTheme.pInk).padding(.top, 6)
                Text(meta).font(.system(size: 13, weight: .medium)).monospacedDigit()
                    .foregroundStyle(ArcaTheme.pMute).padding(.top, 10)
                WikiDocument(markdown: chapter.body).padding(.top, 18)
            }
            .padding(.horizontal, 24).padding(.top, 26).padding(.bottom, 48)
            .frame(maxWidth: .infinity, alignment: .leading)
            .arcaPaperSheet()
            .padding(.top, 8)
        }
        .scrollContentBackground(.hidden)
        .background { ArcaBackground() }
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }
}

// MARK: - 오늘 정리

private func todaysSessions(_ sessions: [RecordingSession]) -> [RecordingSession] {
    sessions.filter { Calendar.current.isDateInToday($0.createdAt) }.sorted { $0.createdAt < $1.createdAt }
}

private func digestSummary(_ session: RecordingSession) -> String {
    if let source = session.note?.summaryMarkdown,
       !source.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return source }
    return L("정리하는 중이에요", "Still writing it up")
}

/// The wiki's first card: today's meetings, decisions, tasks and people.
struct TodayDigestCard: View {
    let sessions: [RecordingSession]

    private var digest: TodayDigest {
        TodayDigest(sessions: todaysSessions(sessions), owner: AppServices.shared.ownerName)
    }

    var body: some View {
        let d = digest
        if d.isEmpty {
            HStack(spacing: 14) {
                ArcaPet(size: 56, mood: .idle, animated: false)
                VStack(alignment: .leading, spacing: 3) {
                    Text(L("오늘 정리", "Today")).arcaText(.eyebrow).foregroundStyle(ArcaTheme.o1)
                    Text(L("오늘은 아직 기록이 없어요. 라이브러리에서 Arca를 눌러 녹음해보세요.",
                           "Nothing recorded yet today. Tap Arca in Library to record."))
                        .arcaText(.sub).foregroundStyle(ArcaTheme.dim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .arcaCard()
        } else {
            NavigationLink { TodayDigestPage(sessions: todaysSessions(sessions), digest: d) } label: {
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        Text(L("오늘 정리", "Today")).arcaText(.eyebrow).foregroundStyle(ArcaTheme.o1)
                        Spacer()
                        Text(Date.now.formatted(.dateTime.month().day().weekday()))
                            .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                    }
                    Text(stats(d)).arcaText(.headline).foregroundStyle(ArcaTheme.ink)
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(Array(todaysSessions(sessions).prefix(3).enumerated()), id: \.offset) { _, session in
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                Text(session.createdAt.formatted(.dateTime.hour().minute()))
                                    .arcaText(.caption).monospacedDigit().foregroundStyle(ArcaTheme.mute)
                                    .frame(width: 58, alignment: .leading)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(session.title).arcaText(.sub).foregroundStyle(ArcaTheme.ink).lineLimit(1)
                                    MarkdownInlineText(digestSummary(session), allowsLinks: false)
                                        .arcaText(.caption).foregroundStyle(ArcaTheme.dim).lineLimit(1)
                                }
                            }
                        }
                    }
                    HStack(spacing: 4) {
                        Text(L("오늘 회의록 보기", "See today's notes"))
                        Image(systemName: "chevron.right")
                    }
                    .arcaText(.caption).foregroundStyle(ArcaTheme.ember)
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
                .arcaCard()
            }
            .buttonStyle(.arcaPress)
        }
    }

    private func stats(_ d: TodayDigest) -> String {
        var parts = [L("회의 \(d.meetings.count)개", "\(d.meetings.count) meetings")]
        if !d.decisions.isEmpty { parts.append(L("결정 \(d.decisions.count)개", "\(d.decisions.count) decisions")) }
        if !d.tasks.isEmpty { parts.append(L("새 할 일 \(d.tasks.count)개", "\(d.tasks.count) new tasks")) }
        if !d.people.isEmpty { parts.append(L("만난 사람 \(d.people.count)명", "\(d.people.count) people")) }
        return parts.joined(separator: " · ")
    }
}

/// Today in full: every meeting (tap for its 회의록), then decisions, tasks, people.
struct TodayDigestPage: View {
    let sessions: [RecordingSession]
    let digest: TodayDigest

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                ArcaHeadline(plain: L("오늘 ", "Today, "), ember: L("이렇게 지나갔어요.", "in short."), style: .title1)
                group(L("회의", "Meetings")) {
                    ForEach(sessions) { session in
                        NavigationLink { SessionDetailView(session: session) } label: {
                            HStack(spacing: 12) {
                                Text(session.createdAt.formatted(.dateTime.hour().minute()))
                                    .arcaText(.caption).monospacedDigit().foregroundStyle(ArcaTheme.mute)
                                    .frame(width: 58, alignment: .leading)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(session.title).arcaText(.headline).foregroundStyle(ArcaTheme.ink).lineLimit(1)
                                    MarkdownInlineText(digestSummary(session), allowsLinks: false)
                                        .arcaText(.sub).foregroundStyle(ArcaTheme.dim).lineLimit(2)
                                }
                                Spacer(minLength: 4)
                                Image(systemName: "chevron.right").foregroundStyle(ArcaTheme.mute)
                            }
                            .padding(.vertical, 10)
                        }
                        .buttonStyle(.plain)
                    }
                }
                if !digest.decisions.isEmpty { group(L("결정한 것", "Decisions")) { bullets(digest.decisions, "checkmark.seal.fill") } }
                if !digest.tasks.isEmpty { group(L("새로 생긴 할 일", "New tasks")) { bullets(digest.tasks, "circle") } }
                if !digest.people.isEmpty {
                    group(L("만난 사람", "People")) {
                        Text(digest.people.joined(separator: ", ")).arcaText(.body).foregroundStyle(ArcaTheme.ink)
                    }
                }
            }
            .padding(24)
        }
        .scrollContentBackground(.hidden)
        .background { ArcaBackground() }
        .navigationTitle(L("오늘 정리", "Today"))
    }

    private func group<C: View>(_ title: String, @ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).arcaText(.eyebrow).foregroundStyle(ArcaTheme.o1)
            VStack(alignment: .leading, spacing: 0) { content() }
                .padding(.horizontal, 16).padding(.vertical, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .arcaCard()
        }
    }

    private func bullets(_ items: [String], _ symbol: String) -> some View {
        ForEach(items, id: \.self) { item in
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(systemName: symbol).font(.caption).foregroundStyle(ArcaTheme.ember)
                MarkdownInlineText(item).arcaText(.body).foregroundStyle(ArcaTheme.ink)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.vertical, 7)
        }
    }
}
