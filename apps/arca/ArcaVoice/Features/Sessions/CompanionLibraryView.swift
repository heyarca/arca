#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct CompanionLibraryView: View {
    @State private var services = AppServices.shared
    @Binding var selectedSession: RecordingSession?
    @Binding var showRecorder: Bool

    private var coordinator: RecordingCoordinator { services.coordinator }

    var body: some View {
        // 다크 3분할 안에 NavigationSplitView를 중첩하면 사이드바가 겹쳐
        // 깨져 보인다 — 평평한 2컬럼으로 렌더링한다.
        HStack(spacing: 0) {
            SessionListView(selection: $selectedSession)
                .scrollContentBackground(.hidden)
                .frame(width: 300)
            Divider()
            Group {
                // A recording in progress no longer locks the pane: pick another
                // note and its transcript opens, with a pill to jump back to the
                // live recorder. The recorder shows when nothing else is chosen.
                if showRecorder || (coordinator.phase != .idle && selectedSession == nil) {
                    RecordView { saved in
                        showRecorder = false
                        selectedSession = saved
                    }
                } else if let selectedSession {
                    SessionDetailView(session: selectedSession)
                        .overlay(alignment: .top) {
                            if coordinator.phase != .idle {
                                Button {
                                    self.selectedSession = nil
                                    showRecorder = true
                                } label: {
                                    HStack(spacing: 8) {
                                        Circle().fill(ArcaTheme.recording).frame(width: 8, height: 8)
                                        Text(L("녹음 중이에요 · 녹음 화면 보기", "Recording · Back to live view"))
                                            .font(.caption.weight(.semibold))
                                    }
                                    .padding(.horizontal, 12).padding(.vertical, 7)
                                    .background(.black.opacity(0.75), in: Capsule())
                                    .overlay(Capsule().strokeBorder(ArcaTheme.recording.opacity(0.5)))
                                }
                                .buttonStyle(.arcaPress)
                                .padding(.top, 10)
                            }
                        }
                } else {
                    ContentUnavailableView(
                        L("녹음을 고르거나 새로 녹음하세요", "Pick a recording or start a new one"),
                        systemImage: "waveform.badge.mic",
                        description: Text(L("⌘N을 누르면 바로 녹음해요.",
                                            "Press ⌘N to start recording."))
                    )
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        // 세션을 클릭하면 녹음 대기 화면이 아니라 그 세션의 전사가 보여야 한다.
        .onChange(of: selectedSession) { _, newValue in
            if newValue != nil { showRecorder = false }
        }
    }
}
#endif
