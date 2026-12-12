import SwiftUI

struct WatchSettingsView: View {
    @State private var recorder = WatchRecorder.shared
    @State private var talk = WatchLiveTalk.shared
    @AppStorage("liveVoiceReplies") private var voiceReplies = true
    @AppStorage("watchHaptics") private var haptics = true

    var body: some View {
        Form {
            Toggle(L("진동", "Haptics"), isOn: $haptics)
            Section(L("대화", "Talk")) {
                Button(talk.isActive ? L("대화 끝내기", "End conversation") : L("Arca와 대화", "Talk to Arca")) {
                    Task { await talk.toggle() }
                }
                .disabled(recorder.isRecording || recorder.isStarting)
                if case .failed(let message) = talk.phase {
                    Text(message).font(.caption2).foregroundStyle(.secondary)
                } else if !talk.caption.isEmpty {
                    Text(talk.caption).font(.caption2)
                }
                Toggle(L("음성 답변", "Voice replies"), isOn: $voiceReplies)
            }
            NavigationLink {
                DeepMeasureView()
            } label: {
                Label(L("집중 측정", "Focus measurement"), systemImage: "heart")
            }
        }
        .navigationTitle(L("설정", "Settings"))
    }
}
