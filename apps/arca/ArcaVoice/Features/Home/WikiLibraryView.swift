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

/// The Library tab's sidebar column.
struct LibraryRoot: View {
    @Binding var selection: RecordingSession?
    enum Pane: Hashable { case wiki, meetings }
    @State private var pane: Pane = .wiki

    var body: some View {
        VStack(spacing: 0) {
            ArcaSegmented(selection: $pane, options: [(.wiki, L("위키", "Wiki")), (.meetings, L("회의록", "Meetings"))])
                .padding(.horizontal, ArcaSpacing.gutter)
                .padding(.bottom, ArcaSpacing.md)
            switch pane {
            case .wiki: WikiIndexView()
            case .meetings: SessionListView(selection: $selection)
            }
        }
        .background { ArcaBackground(glow: .init(x: 0.85, y: 0.02), intensity: 0.4) }
    }
}

struct WikiChapter: Identifiable, Hashable {
    let number: Int
    let title: String
    let body: String
    var id: Int { number }

    /// First sentence-ish line of the chapter, for the index row.
    var excerpt: String {
        let line = body.split(separator: "\n").first { !$0.trimmingCharacters(in: .whitespaces).isEmpty } ?? ""
        return line.replacingOccurrences(of: "**", with: "")
            .trimmingCharacters(in: CharacterSet(charactersIn: "-•* ").union(.whitespaces))
    }

    /// `###` / bold-only lines inside the chapter — the tree's children.
    var sections: [String] {
        body.split(separator: "\n").compactMap { raw in
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix("### ") { return String(line.dropFirst(4)) }
            if line.hasPrefix("**"), line.hasSuffix("**"), line.count > 4 { return line.replacingOccurrences(of: "**", with: "") }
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

    var body: some View {
        Group { content }
            .onAppear(perform: load)
            // UserWikiScreen writes the same key when it generates.
            .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)) { _ in load() }
    }

    @ViewBuilder private var content: some View {
        if chapters.isEmpty {
            // No wiki yet: the existing screen owns the generate flow.
            UserWikiScreen()
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    ArcaHeadline(plain: L("\(AppServices.shared.ownerDisplayName)에 대해 ", "The book on \(AppServices.shared.ownerDisplayName), "),
                                 ember: L("ARCA가 쓴 책.", "by ARCA."), style: .title1)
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
            .scrollContentBackground(.hidden)
        }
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
                        Text(section).arcaText(.sub).foregroundStyle(ArcaTheme.dim).lineLimit(1)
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
                Text(chapter.title).arcaText(.headline).foregroundStyle(ArcaTheme.ink)
                Text(chapter.excerpt).arcaText(.sub).foregroundStyle(ArcaTheme.mute).lineLimit(1)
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

/// One chapter as a paper page.
struct WikiChapterPage: View {
    let chapter: WikiChapter
    let meta: String

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(L("\(AppServices.shared.ownerDisplayName)의 위키 · \(String(format: "%02d", chapter.number))",
                       "\(AppServices.shared.ownerDisplayName)'s wiki · \(String(format: "%02d", chapter.number))"))
                    .font(.system(size: 12.5, weight: .semibold)).foregroundStyle(ArcaTheme.pMute)
                Text(chapter.title)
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
        .background { ArcaBackground(glow: .init(x: 0.8, y: 0), intensity: 0.45) }
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }
}
