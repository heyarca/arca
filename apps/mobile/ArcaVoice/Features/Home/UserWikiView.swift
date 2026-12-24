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

    @State private var markdown = ""
    @State private var generatedAt: Double = 0
    @State private var isGenerating = false
    @State private var errorText: String?

    private var generatedDate: Date? {
        generatedAt > 0 ? Date(timeIntervalSince1970: generatedAt) : nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if markdown.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                emptyState
            } else {
                header
                ScrollView {
                    MarkdownText(markdown, font: .system(.body, design: .rounded), tint: ArcaTheme.link)
                        .font(.system(.body, design: .rounded))
                        .foregroundStyle(ArcaTheme.ink)
                        .lineSpacing(5)
                        .textSelection(.enabled)
                        .frame(maxWidth: 760, alignment: .leading)
                        .padding(.vertical, 8)
                }
            }
            if let errorText {
                Text(errorText).arcaTypography(size: 13, lineHeight: 19).foregroundStyle(ArcaTheme.o1)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.vertical, 20)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .onAppear(perform: loadScopedWiki)
    }

    private var header: some View {
        HStack(alignment: .top) {
            VStack(alignment: .leading, spacing: 5) {
                Text(WikiTitle.display(ownerName))
                    .font(.system(.largeTitle, design: .rounded, weight: .bold))
                Text(L("Arca가 기록한 내 이야기", "Your story, as Arca recorded it"))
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
            ArcaWordButton(title: L("다시 만들기", "Rebuild"), action: generate).disabled(isGenerating)
        }
    }

    private var emptyState: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(isGenerating ? L("위키를 만드는 중이에요", "Writing your wiki") : L("아직 위키가 없어요", "No wiki yet"))
                .arcaText(.headline).foregroundStyle(ArcaTheme.ink)
            Text(L("녹음과 대화에서 알게 된 내 이야기를 Arca가 한 권으로 정리해요.",
                   "Arca writes one book about you from what your recordings and chats told it."))
                .arcaTypography(size: 15, lineHeight: 22).foregroundStyle(ArcaTheme.mute)
                .fixedSize(horizontal: false, vertical: true)
            if !isGenerating {
                ArcaWordButton(title: L("위키 만들기", "Create wiki"), prominent: true, action: generate).padding(.top, 12)
            }
        }
    }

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

/// Loads the account-scoped inputs for the Wiki on either platform.
struct UserWikiScreen: View {
    @Query(sort: \MemoryFact.createdAt, order: .reverse) private var facts: [MemoryFact]
    @Query(sort: \RecordingSession.createdAt, order: .reverse) private var sessions: [RecordingSession]

    var body: some View {
        UserWikiView(ownerName: AppServices.shared.ownerDisplayName,
                     facts: facts,
                     sessions: sessions)
            .background(ArcaTheme.bg)
    }
}
