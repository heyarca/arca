import ArcaVoiceKit
import SwiftUI

/// One row of the section: something to download, keep or remove.
private enum SpeechDownload: Hashable {
    case cohere(CohereModel), speakers

    var title: String {
        switch self {
        case .cohere(.nano): "Cohere Nano"
        case .cohere(.full): "Cohere 2B"
        case .speakers: L("화자 구분", "Speaker separation")
        }
    }

    var detail: String {
        switch self {
        case .cohere(.nano): L("자막과 녹음 후 전사 · 585MB", "Live and saved audio · 585 MB")
        case .cohere(.full): L("녹음 후 전사 · 2.19GB", "Saved audio · 2.19 GB")
        case .speakers: L("8명까지 목소리로 구분 · 102MB", "Up to 8 voices · 102 MB")
        }
    }

    var supported: Bool {
        guard case .cohere(let model) = self else { return true }
        return model.supported
    }
}

/// Both entry points show the same download, even after leaving the form.
@MainActor @Observable
final class SpeechModelDownloads {
    static let shared = SpeechModelDownloads()
    private(set) var installed = Set(CohereModel.allCases.filter(\.installed))
    private(set) var speakers = SpeakerModel.installed
    fileprivate private(set) var active: SpeechDownload?
    private(set) var fraction = 0.0
    private(set) var message: String?
    private(set) var finished = false
    private var job: Task<Void, Never>?
    /// The running download is one that nobody asked for.
    private var isAutomatic = false
    /// Something is being downloaded or removed. The next one waits.
    var busy: Bool { job != nil }

    func refresh() {
        installed = Set(CohereModel.allCases.filter(\.installed))
        speakers = SpeakerModel.installed
    }

    /// Gets the speaker model by itself each time the app is opened, until it is
    /// here. Wi-Fi only, like every model. Says nothing when it fails: the
    /// built-in diarizer goes on, and the next opening tries again.
    func installSpeakersIfDue(isRecording: Bool) {
        guard job == nil, SpeakerAutoInstall().isDue(isRecording: isRecording) else { return }
        clearMessage()
        isAutomatic = true
        // A short visit to the app is enough for most of the download.
        let grace = FinalPassRunner.BackgroundGrace(name: "ARCA speaker model")
        job = Task {
            defer {
                grace.end()
                isAutomatic = false
                active = nil
                job = nil
                refresh()
            }
            do {
                try await CohereModelStore.shared.installSpeakers(progress: follow(.speakers))
                DebugTrace.log("speaker model: installed")
                await EngineFactory.prepareSpeakerModel()
                DebugTrace.log("speaker model: ready")
            } catch {
                DebugTrace.log("speaker model: not installed, next opening tries again (\(error.localizedDescription))")
            }
        }
    }

    fileprivate func has(_ item: SpeechDownload) -> Bool {
        guard case .cohere(let model) = item else { return speakers }
        return installed.contains(model)
    }

    fileprivate func download(_ item: SpeechDownload) {
        guard job == nil else { return }
        clearMessage()
        job = Task {
            defer {
                active = nil
                job = nil
                refresh()
            }
            do {
                if case .cohere(let model) = item {
                    try await CohereModelStore.shared.install(model, progress: follow(item))
                    refresh()
                }
                // Words without the people who said them are half a transcript.
                if !speakers {
                    try await CohereModelStore.shared.installSpeakers(progress: follow(.speakers))
                    await EngineFactory.prepareSpeakerModel()
                }
                SpeakerAutoInstall().declined = false
                try Task.checkCancellation()
                // Downloading must never override a later switch to the cloud.
                finished = true
            } catch where Task.isCancelled {
                message = nil
            } catch let error as CohereAssetError {
                message = error.localizedDescription
            } catch {
                message = L("모델을 받지 못했어요. Wi-Fi 연결과 저장 공간을 확인하고 다시 시도해 주세요.",
                            "Download failed. Check Wi-Fi and free space, then try again.")
            }
        }
    }

    private func follow(_ item: SpeechDownload) -> @Sendable (Double) -> Void {
        fraction = 0
        active = item
        return { [weak self] value in
            Task { @MainActor in
                guard let self, self.active == item else { return }
                self.fraction = max(self.fraction, value)
            }
        }
    }

    func cancel() {
        if isAutomatic { SpeakerAutoInstall().declined = true }
        job?.cancel()
    }
    func clearMessage() {
        message = nil
        finished = false
    }

    fileprivate func remove(_ item: SpeechDownload) {
        guard job == nil else { return }
        clearMessage()
        job = Task {
            defer { job = nil; refresh() }
            do {
                guard case .cohere(let model) = item else {
                    try await CohereModelStore.shared.removeSpeakers()
                    SpeakerAutoInstall().declined = true
                    return
                }
                try await CohereModelStore.shared.remove(model)
                let defaults = UserDefaults.standard
                if defaults.string(forKey: EngineFactory.localModelKey) == model.rawValue {
                    let backup: CohereSelection = model == .full && CohereModel.nano.installed ? .nano : .apple
                    defaults.set(backup.rawValue, forKey: EngineFactory.localModelKey)
                }
            } catch {
                message = L("모델을 지우지 못했어요. 다시 시도해 주세요.", "Couldn't remove the model. Try again.")
            }
        }
    }
}

struct CohereModelSection: View {
    let engine: TranscriptionEngine
    @AppStorage(EngineFactory.localModelKey) private var choice = CohereSelection.apple
    @State private var downloads = SpeechModelDownloads.shared
    @State private var removal: SpeechDownload?

    var body: some View {
        // A phone that can't run a model has nothing to offer a cloud user.
        if engine == .localFree || CohereModel.nano.supported { section }
    }

    private var section: some View {
        Section {
            // With the cloud there is nothing to pick: the best one stands in.
            if engine == .localFree {
                Picker(L("사용할 모델", "Model"), selection: Binding(get: { choice }, set: { selected in
                    choice = selected
                    EngineFactory.transcriptionEngine = .localFree
                    downloads.clearMessage()
                })) {
                    Text("Apple").tag(CohereSelection.apple)
                    if downloads.installed.contains(.nano) {
                        Text("Cohere Nano").tag(CohereSelection.nano)
                    }
                    if downloads.installed.contains(.full) {
                        Text("Cohere 2B").tag(CohereSelection.full)
                    }
                }
                .disabled(downloads.busy)
            }

            ForEach(CohereModel.allCases.map(SpeechDownload.cohere) + [.speakers], id: \.self) { item in
                row(item)
            }

            if let message = downloads.message {
                Text(message).font(.footnote).foregroundStyle(.secondary)
            } else if downloads.finished {
                Text(engine == .localFree && choice == .apple && !downloads.installed.isEmpty
                     ? L("설치를 마쳤어요. 위에서 사용할 모델을 고르세요.", "Installed. Choose the model above to use it.")
                     : L("설치를 마쳤어요.", "Installed."))
                    .font(.footnote).foregroundStyle(.secondary)
            }
        } header: {
            Text(L("iPhone 받아쓰기", "iPhone transcription"))
        } footer: {
            Text(engine == .localFree
                 ? L("Wi-Fi로 모델을 한 번 받으면 오프라인에서도 받아적어요. 2B는 녹음이 끝난 뒤에만 써요. 자막은 설치한 Nano로 보여 주고 Nano가 없으면 Apple을 써요. 화면을 끄면 받아쓰기가 멈췄다가 앱을 다시 열 때 이어질 수 있어요. 2B는 앱을 열어둬야 해요. 기기가 뜨거워지면 자막이 잠시 멈출 수 있어요.",
                     "Download over Wi-Fi once to transcribe offline. 2B runs after recording. With 2B selected, captions use Nano if installed, otherwise Apple. With the screen off, transcription may pause until you open Arca again. 2B needs Arca open. Captions may pause when the phone gets hot.")
                 : L("모델을 받아두면 인터넷이 없거나 이번 달 클라우드 시간을 다 썼을 때 이 iPhone이 녹음을 받아 적어요. 화면을 끄면 멈췄다가 앱을 다시 열 때 이어질 수 있어요. 클라우드를 다시 쓸 수 있게 되면 클라우드로 다시 받아 적어요.",
                     "With a model installed, this iPhone transcribes your recordings when you're offline or this month's cloud time is used up. With the screen off, it may pause until you open Arca again. Once the cloud is available again, it redoes them."))
        }
        .onAppear {
            downloads.refresh()
            let current = EngineFactory.localModelPlan(choice).final
            if choice != .apple, current?.rawValue != choice.rawValue {
                choice = current == .nano ? .nano : .apple
            }
        }
        .confirmationDialog(L("모델을 지울까요?", "Remove this model?"),
                            isPresented: Binding(get: { removal != nil }, set: { if !$0 { removal = nil } }),
                            titleVisibility: .visible, presenting: removal) { item in
            Button(L("모델 지우기", "Remove model"), role: .destructive) { downloads.remove(item) }
        } message: { _ in
            Text(L("녹음과 받아쓰기 기록은 그대로 남아요.", "Your recordings and transcripts will stay on this device."))
        }
    }

    @ViewBuilder
    private func row(_ item: SpeechDownload) -> some View {
        let title = item.title
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text(title)
                    Text(item.detail)
                        .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                if downloads.active == item {
                    Button(L("취소", "Cancel")) { downloads.cancel() }
                } else if downloads.has(item) {
                    Button(role: .destructive) { removal = item } label: {
                        Image(systemName: "trash").accessibilityLabel(L("\(title) 지우기", "Remove \(title)"))
                    }
                    .disabled(downloads.busy)
                } else if item.supported {
                    Button(L("받기", "Get")) { downloads.download(item) }
                        .accessibilityLabel(L("\(title) 받기", "Download \(title)"))
                        .disabled(downloads.busy)
                } else {
                    Text(L("지원 안 됨", "Unavailable")).font(.caption).foregroundStyle(.secondary)
                }
            }
            if downloads.active == item {
                ProgressView(value: downloads.fraction) {
                    Text(downloads.fraction >= 1 ? L("파일 확인 중", "Verifying files")
                                                  : L("모델 받는 중", "Downloading model"))
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        .buttonStyle(.borderless)
    }
}
