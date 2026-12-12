import SwiftUI
import WatchKit

struct FaceRecordView: View {
    @State private var recorder = WatchRecorder.shared
    @State private var talk = WatchLiveTalk.shared
    @Environment(\.isLuminanceReduced) private var luminanceReduced

    private var mood: PetMood {
        if recorder.isRecording || talk.isActive { return .listening }
        return .idle
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 8) {
                ArcaPet(size: 82, mood: mood, level: talk.speakingLevel, animated: !luminanceReduced)
                    .accessibilityHidden(true)

                if let startedAt = recorder.startedAt {
                    Text(startedAt, style: .timer)
                        .font(.watchBrand(20, relativeTo: .title3))
                        .monospacedDigit()
                        .accessibilityLabel(L("녹음 시간", "Recording time"))
                }

                Button {
                    Task { await recorder.toggle() }
                } label: {
                    Label(recorder.isRecording ? L("녹음 중지", "Stop recording") : L("녹음 시작", "Start recording"),
                          systemImage: recorder.isRecording ? "stop.fill" : "mic.fill")
                        .font(.watchBrand(16, relativeTo: .body))
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .handGestureShortcut(.primaryAction)
                .disabled(talk.isActive || recorder.isStarting)

                if let message = recorder.errorMessage {
                    Text(message)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }

                VStack(spacing: 6) {
                    menu(.recent, label: L("최근 녹음", "Recent recordings"), icon: "waveform")
                    menu(.today, label: L("오늘 할 일", "Today"), icon: "checklist")
                    menu(.settings, label: L("설정", "Settings"), icon: "gearshape")
                }
            }
            .padding(.horizontal, 6)
        }
    }

    private func menu(_ page: WatchPage, label: String, icon: String) -> some View {
        NavigationLink(value: page) {
            Label(label, systemImage: icon)
                .font(.watchBrand(15, relativeTo: .body))
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(.bordered)
        .tint(.primary)
    }
}
