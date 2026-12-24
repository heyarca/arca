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

    private var content: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Today first: what happened today, then the long book.
            TodayDigestRow(sessions: sessions)
            // No wiki yet: the existing screen owns the generate flow.
            if chapters.isEmpty { UserWikiScreen() } else { indexBody }
        }
    }

    private var indexBody: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(L("\(WikiTitle.ownerLabel(owner, korean: true))에 대해 Arca가 쓴 책",
                   "The book on \(WikiTitle.ownerLabel(owner, korean: false)), by Arca"))
                .arcaText(.title2).foregroundStyle(ArcaTheme.ink)
                .fixedSize(horizontal: false, vertical: true)
            Text(meta).arcaTypography(size: 13, lineHeight: 19).monospacedDigit()
                .foregroundStyle(ArcaTheme.mute).padding(.top, 4)
                .fixedSize(horizontal: false, vertical: true)
            VStack(spacing: 0) {
                ForEach(chapters) { chapter in
                    treeRow(chapter)
                    if chapter.number < chapters.count { ArcaHairline() }
                }
            }
            .padding(.top, 10)
        }
        .padding(.top, 18).padding(.bottom, 32)
    }

    private var meta: String {
        let sources = L("회의 \(sessions.count)개와 기억 \(facts.count)개로 썼어요",
                        "From \(sessions.count == 1 ? "1 meeting" : "\(sessions.count) meetings") and \(facts.count == 1 ? "1 memory" : "\(facts.count) memories")")
        guard generatedAt > 0 else { return sources }
        let date = Date(timeIntervalSince1970: generatedAt).formatted(.dateTime.month().day().hour().minute())
        return L("\(date) 업데이트 · \(sources)", "Updated \(date) · \(sources)")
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
                            .padding(.leading, 38).padding(.vertical, 9)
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
            Text("\(chapter.number)")
                .arcaText(.caption).monospacedDigit()
                .foregroundStyle(ArcaTheme.mute)
                .frame(width: 24, alignment: .leading)
            VStack(alignment: .leading, spacing: 3) {
                MarkdownInlineText(chapter.title, allowsLinks: false).arcaText(.headline).foregroundStyle(ArcaTheme.ink)
                MarkdownInlineText(chapter.excerpt, allowsLinks: false).arcaText(.caption).foregroundStyle(ArcaTheme.mute).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 13)
        .contentShape(Rectangle())
    }

    private func load() {
        markdown = AccountDefaults.string("userWikiMarkdown") ?? ""
        generatedAt = UserDefaults.standard.double(forKey: AccountDefaults.key("userWikiGeneratedAt"))
    }
}

/// Memory › Wiki: the book about me, the people I've met, and my projects.
struct MemoryWikiPane: View {
    enum Kind: Hashable { case me, people, projects }
    @State private var kind: Kind = .me
    @State private var people: [BrainPerson] = []
    @State private var pages: [BrainContext.PageCard] = []
    @State private var loading = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// Brain page slugs: people/…, procs/…, objects/…, arcs/…; anything else is a topic or project.
    private var projectPages: [BrainContext.PageCard] {
        pages.filter { !["people/", "procs/", "objects/", "arcs/"].contains(where: $0.slug.hasPrefix) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 4) {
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
        Button { withAnimation(reduceMotion ? nil : .smooth(duration: 0.2)) { kind = value } } label: {
            Text(title).arcaTypography(size: 14, lineHeight: 18, weight: .semibold)
                .foregroundStyle(kind == value ? ArcaTheme.ink : ArcaTheme.mute)
                .padding(.horizontal, 14).frame(height: 34)
                .background(kind == value ? ArcaTheme.surface : .clear, in: Capsule())
                .contentShape(.interaction, Rectangle().inset(by: -5))
        }
        .buttonStyle(.arcaPress)
        .accessibilityAddTraits(kind == value ? .isSelected : [])
    }

    @ViewBuilder
    private func list(_ rows: [(String, String, String, AnyView)], empty: String) -> some View {
        if rows.isEmpty {
            Text(loading ? L("불러오는 중…", "Loading…") : empty)
                .arcaTypography(size: 15, lineHeight: 22).foregroundStyle(ArcaTheme.mute)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 6)
        } else {
            VStack(spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.element.0) { index, row in
                    NavigationLink { row.3 } label: {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(row.1).arcaText(.headline).foregroundStyle(ArcaTheme.ink).lineLimit(1)
                            if !row.2.isEmpty {
                                Text(row.2).arcaText(.caption).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.vertical, 13)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.arcaPress)
                    if index < rows.count - 1 { ArcaHairline() }
                }
            }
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
        .navigationBarTitleDisplayMode(.inline)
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

/// The wiki's first row: how much today brought. A day without recordings has none.
private struct TodayDigestRow: View {
    let sessions: [RecordingSession]

    private var digest: TodayDigest {
        TodayDigest(sessions: todaysSessions(sessions), owner: AppServices.shared.ownerName)
    }

    var body: some View {
        let d = digest
        if !d.isEmpty {
            NavigationLink { TodayDigestPage(sessions: todaysSessions(sessions), digest: d) } label: {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(L("오늘 정리", "Today")).arcaText(.headline).foregroundStyle(ArcaTheme.ink)
                        Text(stats(d)).arcaText(.caption).monospacedDigit().foregroundStyle(ArcaTheme.mute).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(ArcaTheme.mute).accessibilityHidden(true)
                }
                .padding(.vertical, 13)
                .contentShape(Rectangle())
            }
            .buttonStyle(.arcaPress)
            ArcaHairline()
        }
    }

    private func stats(_ d: TodayDigest) -> String {
        func count(_ number: Int, _ one: String, _ many: String) -> String { "\(number) \(number == 1 ? one : many)" }
        var parts = [L("회의 \(d.meetings.count)개", count(d.meetings.count, "meeting", "meetings"))]
        if !d.decisions.isEmpty { parts.append(L("결정 \(d.decisions.count)개", count(d.decisions.count, "decision", "decisions"))) }
        if !d.tasks.isEmpty { parts.append(L("새 할 일 \(d.tasks.count)개", count(d.tasks.count, "new to-do", "new to-dos"))) }
        if !d.people.isEmpty { parts.append(L("만난 사람 \(d.people.count)명", count(d.people.count, "person", "people"))) }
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
                Text(L("오늘 이렇게 지나갔어요", "Today, in short")).arcaText(.title1).foregroundStyle(ArcaTheme.ink)
                group(L("회의", "Meetings")) {
                    ForEach(sessions) { session in
                        NavigationLink { RecordingPage(session: session) } label: {
                            HStack(spacing: 12) {
                                Text(session.createdAt.formatted(.dateTime.hour().minute()))
                                    .arcaText(.caption).monospacedDigit().foregroundStyle(ArcaTheme.mute)
                                    .frame(width: 58, alignment: .leading)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(session.title).arcaText(.headline).foregroundStyle(ArcaTheme.ink).lineLimit(1)
                                    MarkdownInlineText(digestSummary(session), allowsLinks: false)
                                        .arcaText(.caption).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                                }
                                Spacer(minLength: 0)
                            }
                            .padding(.vertical, 10)
                        }
                        .buttonStyle(.plain)
                    }
                }
                if !digest.decisions.isEmpty { group(L("정한 것", "Decisions")) { decisions } }
                if !digest.tasks.isEmpty { group(L("새로 생긴 할 일", "New to-dos")) { points(digest.tasks) } }
                if !digest.people.isEmpty {
                    group(L("만난 사람", "People")) {
                        Text(digest.people.joined(separator: ", ")).arcaText(.body).foregroundStyle(ArcaTheme.ink)
                    }
                }
            }
            .frame(maxWidth: ArcaReading.width, alignment: .leading)
            .padding(.horizontal, ArcaReading.margin).padding(.vertical, 16)
            .frame(maxWidth: .infinity)
        }
        .scrollContentBackground(.hidden)
        .background { ArcaBackground() }
        .navigationTitle(L("오늘 정리", "Today"))
        .navigationBarTitleDisplayMode(.inline)
    }

    private func group<C: View>(_ title: String, @ViewBuilder _ content: @escaping () -> C) -> some View {
        NotetakerSection(title: title) {
            VStack(alignment: .leading, spacing: 0) { content() }
        }
    }

    private var decisions: some View {
        ForEach(digest.decisions, id: \.self) { line in
            NotetakerDecision(decision: .init(line: line))
            if line != digest.decisions.last { ArcaHairline() }
        }
        .foregroundStyle(ArcaTheme.ink)
    }

    private func points(_ items: [String]) -> some View {
        ForEach(items, id: \.self) { NotetakerPoint(text: $0).foregroundStyle(ArcaTheme.ink).padding(.vertical, 4) }
    }
}
