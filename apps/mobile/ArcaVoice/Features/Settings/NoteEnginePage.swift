import SwiftUI
import ArcaVoiceKit

/// Settings › Note engine: the two ways Arca writes up a recording, and what
/// the chosen one still needs.
struct NoteEnginePage: View {
    @State private var engine = EngineFactory.transcriptionEngine
    @State private var hasScribe = EngineFactory.hasScribe
    @State private var downloads = SpeechModelDownloads.shared

    var body: some View {
        Form {
            Section {
                ForEach(TranscriptionEngine.allCases) { row($0) }
            } footer: {
                Text(engine.detail)
            }
            .listRowBackground(ArcaTheme.surface)
            Group {
                switch engine {
                case .cloudDiarized: if !hasScribe { key }
                case .localFree: models
                }
            }
            .listRowBackground(ArcaTheme.surface)
        }
        .formStyle(.grouped)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        .navigationTitle(L("회의록 엔진", "Note engine"))
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            engine = EngineFactory.transcriptionEngine
            hasScribe = EngineFactory.hasScribe
            downloads.refresh()
        }
    }

    private func row(_ choice: TranscriptionEngine) -> some View {
        Button {
            engine = choice
            EngineFactory.transcriptionEngine = choice
            if choice == .localFree { downloads.getFreeEngine() }
        } label: {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(choice.title).arcaText(.headline).foregroundStyle(ArcaTheme.ink)
                    Text(choice.summary).arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
                Image(systemName: "checkmark").font(.system(size: 16, weight: .semibold)).foregroundStyle(ArcaTheme.ink)
                    .opacity(engine == choice ? 1 : 0).accessibilityHidden(true)
            }
            .padding(.vertical, 4).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(engine == choice ? .isSelected : [])
        .accessibilityIdentifier("note-engine-\(choice.rawValue)")
    }

    /// The best engine without its transcriber still works, only not at its best.
    private var key: some View {
        Section {
            NavigationLink { ElevenLabsKeyView() } label: {
                Text(L("ElevenLabs 키 넣기", "Add your ElevenLabs key")).foregroundStyle(ArcaTheme.ink)
            }
            .accessibilityIdentifier("note-engine-key")
        } footer: {
            Text(L("가장 정확한 받아쓰기(Scribe v3)에 필요해요. 넣기 전까지는 덜 정확하게 받아 적어요.",
                   "The most accurate transcript (Scribe v3) needs it. Until then the transcript is less accurate."))
        }
    }

    @ViewBuilder private var models: some View {
        Section {
            if downloads.hasFreeEngine {
                LabeledContent(L("모델", "Models"), value: L("받았어요", "Downloaded"))
            } else if let progress = downloads.freeEngineProgress {
                HStack(spacing: 12) {
                    ProgressView(value: progress).tint(ArcaTheme.ink)
                    Text(progress, format: .percent.precision(.fractionLength(0))).arcaText(.caption).monospacedDigit()
                        .foregroundStyle(ArcaTheme.mute)
                    Button(L("취소", "Cancel")) { downloads.cancel() }.buttonStyle(.borderless)
                }
            } else {
                Button(L("모델 받기 (\(SpeechModelDownloads.freeEngineSize))", "Download the models (\(SpeechModelDownloads.freeEngineSize))")) {
                    downloads.getFreeEngine()
                }
                .foregroundStyle(ArcaTheme.ink)
                .disabled(downloads.busy)
            }
        } footer: {
            VStack(alignment: .leading, spacing: 6) {
                if let message = downloads.message { Text(message).foregroundStyle(ArcaTheme.o1) }
                if !downloads.hasFreeEngine {
                    Text(L("Wi-Fi에서만 받아요. 다 받기 전에는 iPhone에 들어 있는 받아쓰기를 써요.",
                           "Wi-Fi only. Until they are here, it uses the transcription that comes with iPhone."))
                }
                // The words still come out. The notes are what is missing.
                if EngineFactory.summarizer(for: .localFree) == nil {
                    Text(EngineFactory.noWriterMessage(for: .localFree)).foregroundStyle(ArcaTheme.o1)
                }
            }
        }
    }
}

/// Paste an ElevenLabs key: with it, Scribe v3 writes down the words.
struct ElevenLabsKeyView: View {
    var body: some View {
        APIKeyPage(kind: .elevenLabs, placeholder: L("ElevenLabs 키", "ElevenLabs key"),
                   title: L("ElevenLabs 키를 넣어 주세요", "Paste your ElevenLabs key"),
                   savedTitle: L("ElevenLabs 키를 저장했어요", "ElevenLabs key saved"),
                   savedSub: L("다음 녹음부터 Scribe v3가 받아 적어요.", "Scribe v3 transcribes your next recordings."),
                   create: URL(string: "https://elevenlabs.io/app/developers/api-keys"))
    }
}
