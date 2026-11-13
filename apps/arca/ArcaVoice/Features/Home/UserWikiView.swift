import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Cross-platform on purpose. Nothing here is Mac-specific — the memories and
/// sessions it reads already sync between devices, so gating it to macOS meant
/// the iPhone was missing a section for no reason other than where it happened
/// to be written first.
struct UserWikiView: View {
    let ownerName: String
    let facts: [MemoryFact]
    let sessions: [RecordingSession]
    #if os(macOS)
    var chapterNumber: Int? = nil
    #endif

    @State private var markdown = ""
    @State private var generatedAt: Double = 0
    @State private var isGenerating = false
    @State private var errorText: String?

    private var generatedDate: Date? {
        generatedAt > 0 ? Date(timeIntervalSince1970: generatedAt) : nil
    }

    var body: some View {
        #if os(macOS)
        macBody
            .onAppear(perform: loadScopedWiki)
        #else
        VStack(alignment: .leading, spacing: 16) {
            header
            if markdown.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                emptyState
            } else {
                ScrollView {
                    Text(.init(markdown))
                        .font(.system(.body, design: .rounded))
                        .foregroundStyle(ArcaTheme.ink)
                        .lineSpacing(5)
                        .textSelection(.enabled)
                        .frame(maxWidth: 760, alignment: .leading)
                        .padding(.vertical, 8)
                }
            }
            if let errorText {
                Text(errorText)
                    .font(.caption)
                    .foregroundStyle(.orange)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 10))
            }
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .onAppear(perform: loadScopedWiki)
        #endif
    }

    #if !os(macOS)
    private var header: some View {
        HStack(alignment: .top) {
            VStack(alignment: .leading, spacing: 5) {
                Text(WikiTitle.display(ownerName))
                    .font(.system(.largeTitle, design: .rounded, weight: .bold))
                Text(L("ARCA가 기록한 내 이야기", "Your story, as ARCA recorded it"))
                    .font(.system(.callout, design: .rounded))
                    .foregroundStyle(ArcaTheme.dim)
                if let generatedDate {
                    Text(L("\(generatedDate.formatted(date: .abbreviated, time: .shortened))에 만들었어요",
                           "Last generated \(generatedDate.formatted(date: .abbreviated, time: .shortened))"))
                        .font(.caption)
                        .foregroundStyle(ArcaTheme.mute)
                }
            }
            Spacer()
            Button {
                generate()
            } label: {
                Label(markdown.isEmpty ? L("위키 만들기", "Create wiki") : L("다시 만들기", "Rebuild"), systemImage: "sparkles")
                    .font(.system(.callout, design: .rounded, weight: .semibold))
                    .padding(.horizontal, 13)
                    .padding(.vertical, 8)
                    .background(ArcaSkins.current.mid, in: RoundedRectangle(cornerRadius: 12))
                    .foregroundStyle(.white)
            }
            .buttonStyle(.arcaPress)
            .disabled(isGenerating)
        }
    }

    private var emptyState: some View {
        VStack(spacing: 16) {
            Spacer()
            ArcaMascot.full.image(width: 118)
            Text(isGenerating
                 ? L("위키를 만드는 중이에요", "Writing your wiki")
                 : L("ARCA가 알게 된 내용으로 여기에 위키를 만들어요.",
                     "Your wiki appears here, built from what ARCA knows about you."))
                .font(.system(.title3, design: .rounded, weight: .semibold))
                .foregroundStyle(ArcaTheme.ink)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 520)
            Button {
                generate()
            } label: {
                Label(L("위키 만들기", "Create wiki"), systemImage: "book.closed.fill")
                    .font(.system(.callout, design: .rounded, weight: .bold))
                    .padding(.horizontal, 16)
                    .padding(.vertical, 9)
                    .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 12))
            }
            .buttonStyle(.arcaPress)
            .disabled(isGenerating)
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    #endif

    #if os(macOS)
    private var selectedChapter: WikiChapter? {
        WikiChapter.split(markdown).first { $0.number == chapterNumber }
    }

    private var macBody: some View {
        VStack(spacing: 0) {
            HStack(alignment: .top) {
                Color.clear.frame(width: 43, height: 43)
                Spacer(minLength: 8)
                ArcaHeaderTitlePill(title: L("위키", "Wiki"))
                Spacer(minLength: 8)
                Menu {
                    Button(action: generate) {
                        Label(markdown.isEmpty ? L("위키 만들기", "Create wiki") : L("다시 만들기", "Rebuild"),
                              systemImage: "sparkles")
                    }
                    .disabled(isGenerating)
                } label: {
                    Image(systemName: "ellipsis").font(.system(size: 20, weight: .medium))
                        .foregroundStyle(ArcaTheme.ink).frame(width: 43, height: 43)
                        .arcaGlass(radius: 21.5, desktop: true)
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .accessibilityLabel(L("위키 메뉴", "Wiki options"))
            }
            .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(selectedChapter?.title ?? WikiTitle.display(ownerName))
                            .arcaTypography(size: 26, lineHeight: 32, weight: .bold, tracking: -0.624)
                        Text(L("ARCA가 기록한 내 이야기", "Your story, as ARCA recorded it"))
                            .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                        if let generatedDate {
                            Text(L("\(generatedDate.formatted(date: .abbreviated, time: .shortened))에 만들었어요",
                                   "Last generated \(generatedDate.formatted(date: .abbreviated, time: .shortened))"))
                                .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
                        }
                    }
                    if isGenerating {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text(L("위키를 만드는 중이에요", "Writing your wiki"))
                                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                        }
                    }
                    if markdown.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        VStack(spacing: 16) {
                            ArcaMascot.full.image(width: 118)
                            Text(L("ARCA가 알게 된 내용으로 여기에 위키를 만들어요.",
                                   "Your wiki appears here, built from what ARCA knows about you."))
                                .arcaTypography(size: 16, lineHeight: 22).multilineTextAlignment(.center)
                            Button(action: generate) {
                                Label(L("위키 만들기", "Create wiki"), systemImage: "sparkles")
                                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                                    .foregroundStyle(ArcaTheme.primaryGlyph)
                                    .padding(.horizontal, 20).padding(.vertical, 12)
                                    .background(ArcaTheme.primaryButton, in: Capsule())
                            }
                            .buttonStyle(.plain).disabled(isGenerating)
                        }
                        .padding(24).frame(maxWidth: .infinity)
                        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
                    } else {
                        Text(.init(selectedChapter?.body ?? markdown))
                            .arcaTypography(size: 15, lineHeight: 22, tracking: -0.15)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(24)
                            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
                    }
                    if let errorText {
                        Text(errorText).arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.o1).padding(16)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 20))
                    }
                }
                .foregroundStyle(ArcaTheme.ink)
                .frame(maxWidth: 680, alignment: .leading)
                .padding(.horizontal, 24).padding(.top, 4).padding(.bottom, 24)
                .frame(maxWidth: .infinity)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(ArcaTheme.bg)
    }
    #endif

    private func generate() {
        guard !isGenerating else { return }
        guard let apiKey = ArcaCloud.anthropicKey, !apiKey.isEmpty else {
            errorText = L("설정에서 Anthropic 키를 넣으면 위키를 만들 수 있어요.",
                          "Add your Anthropic key in Settings to generate your wiki.")
            return
        }
        isGenerating = true
        errorText = nil
        let model = UserDefaults.standard.string(forKey: "chatModel") ?? "claude-sonnet-5"
        let memoryInputs = facts
            .sorted { $0.createdAt > $1.createdAt }
            .prefix(200)
            .map { WikiGenerator.MemoryInput(text: $0.text, kind: $0.kindRaw, date: $0.createdAt) }
        let sessionInputs = sessions
            .sorted { $0.createdAt > $1.createdAt }
            .map { WikiGenerator.SessionInput(title: $0.title, date: $0.createdAt) }

        Task { @MainActor in
            defer { isGenerating = false }
            do {
                let generated = try await WikiGenerator(apiKey: apiKey, model: model)
                    .generate(ownerName: ownerName, memories: Array(memoryInputs), sessions: sessionInputs)
                markdown = generated
                AccountDefaults.set(generated, for: "userWikiMarkdown")
                try? Data(generated.utf8).write(to: ArcaVault.folder(.wiki).appendingPathComponent("Wiki.md"), options: .atomic)
                generatedAt = Date.now.timeIntervalSince1970
                UserDefaults.standard.set(generatedAt, forKey: AccountDefaults.key("userWikiGeneratedAt"))
            } catch {
                errorText = UserFacingError.message(for: error)
            }
        }
    }

    private func loadScopedWiki() {
        markdown = AccountDefaults.string("userWikiMarkdown") ?? ""
        generatedAt = UserDefaults.standard.double(forKey: AccountDefaults.key("userWikiGeneratedAt"))
    }
}

/// Self-contained 위키 screen — fetches its own inputs so any surface can push it
/// without threading queries through. The Mac companion already has the facts and
/// sessions in hand and feeds `UserWikiView` directly.
struct UserWikiScreen: View {
    #if os(macOS)
    var chapterNumber: Int? = nil
    #endif
    @Query(sort: \MemoryFact.createdAt, order: .reverse) private var facts: [MemoryFact]
    @Query(sort: \RecordingSession.createdAt, order: .reverse) private var sessions: [RecordingSession]

    var body: some View {
        #if os(macOS)
        UserWikiView(ownerName: AppServices.shared.ownerDisplayName,
                     facts: facts, sessions: sessions, chapterNumber: chapterNumber)
            .background(ArcaTheme.bg)
        #else
        UserWikiView(ownerName: AppServices.shared.ownerDisplayName,
                     facts: facts,
                     sessions: sessions)
            .background(ArcaTheme.bg)
        #endif
    }
}
