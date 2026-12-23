import ArcaVoiceKit
import SwiftUI

/// Both entry points show the same download, even after leaving the form.
@MainActor @Observable
private final class SpeechModelDownloads {
    static let shared = SpeechModelDownloads()
    private(set) var installed = Set(CohereModel.allCases.filter(\.installed))
    private(set) var active: CohereModel?
    private(set) var fraction = 0.0
    private(set) var message: String?
    private(set) var finished = false
    private var job: Task<Void, Never>?
    /// Something is being downloaded or removed. The next one waits.
    var busy: Bool { job != nil }

    func refresh() {
        installed = Set(CohereModel.allCases.filter(\.installed))
    }

    func download(_ model: CohereModel) {
        guard job == nil else { return }
        clearMessage()
        fraction = 0
        active = model
        job = Task {
            defer {
                active = nil
                job = nil
                refresh()
            }
            do {
                try await CohereModelStore.shared.install(model) { [weak self] value in
                    Task { @MainActor in
                        guard let self, self.active == model else { return }
                        self.fraction = max(self.fraction, value)
                    }
                }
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

    func cancel() { job?.cancel() }
    func clearMessage() {
        message = nil
        finished = false
    }

    func remove(_ model: CohereModel) {
        guard job == nil else { return }
        clearMessage()
        job = Task {
            defer { job = nil; refresh() }
            do {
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
    @State private var removal: CohereModel?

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

            ForEach(CohereModel.allCases, id: \.self) { model in
                row(model)
            }

            if let message = downloads.message {
                Text(message).font(.footnote).foregroundStyle(.secondary)
            } else if downloads.finished {
                Text(engine == .localFree
                     ? L("설치를 마쳤어요. 위에서 사용할 모델을 고르세요.", "Installed. Choose the model above to use it.")
                     : L("설치를 마쳤어요.", "Installed."))
                    .font(.footnote).foregroundStyle(.secondary)
            }
        } header: {
            Text(L("iPhone 받아쓰기", "iPhone transcription"))
        } footer: {
            Text(engine == .localFree
                 ? L("Wi-Fi로 모델을 한 번 받으면 오프라인에서도 받아적어요. 2B는 녹음이 끝난 뒤에만 써요. 자막은 설치한 Nano로 보여 주고 Nano가 없으면 Apple을 써요. 화면이 잠기거나 기기가 뜨거워지면 자막이 잠시 멈출 수 있어요.",
                     "Download over Wi-Fi once to transcribe offline. 2B runs after recording. With 2B selected, captions use Nano if installed, otherwise Apple. Captions may pause when the screen locks or the phone gets hot.")
                 : L("모델을 받아두면 인터넷이 없거나 이번 달 클라우드 시간을 다 썼을 때 이 iPhone이 녹음을 받아 적어요. 앱을 열어둬야 해요. 클라우드를 다시 쓸 수 있게 되면 클라우드로 다시 받아 적어요.",
                     "With a model installed, this iPhone transcribes your recordings when you're offline or this month's cloud time is used up. Keep Arca open while it does. Once the cloud is available again, it redoes them."))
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
                            titleVisibility: .visible, presenting: removal) { model in
            Button(L("모델 지우기", "Remove model"), role: .destructive) { downloads.remove(model) }
        } message: { _ in
            Text(L("녹음과 받아쓰기 기록은 그대로 남아요.", "Your recordings and transcripts will stay on this device."))
        }
    }

    @ViewBuilder
    private func row(_ model: CohereModel) -> some View {
        let title = model == .nano ? "Cohere Nano" : "Cohere 2B"
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text(title)
                    Text(model == .nano ? L("자막과 녹음 후 전사 · 485MB", "Live and saved audio · 485 MB")
                                        : L("녹음 후 전사 · 2.19GB", "Saved audio · 2.19 GB"))
                        .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                if downloads.active == model {
                    Button(L("취소", "Cancel")) { downloads.cancel() }
                } else if downloads.installed.contains(model) {
                    Button(role: .destructive) { removal = model } label: {
                        Image(systemName: "trash").accessibilityLabel(L("\(title) 지우기", "Remove \(title)"))
                    }
                    .disabled(downloads.busy)
                } else if model.supported {
                    Button(L("받기", "Get")) { downloads.download(model) }
                        .accessibilityLabel(L("\(title) 받기", "Download \(title)"))
                        .disabled(downloads.busy)
                } else {
                    Text(L("지원 안 됨", "Unavailable")).font(.caption).foregroundStyle(.secondary)
                }
            }
            if downloads.active == model {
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
