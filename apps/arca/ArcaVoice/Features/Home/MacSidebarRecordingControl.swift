#if os(macOS)
import SwiftUI
import ArcaVoiceKit

struct MacSidebarRecordingControl: View {
    let startedAt: Date?
    let isCapturing: Bool
    let isStopping: Bool
    var compact = false
    let onOpen: () -> Void
    let onStop: () -> Void

    private var timerText: Text {
        if isStopping { return Text(L("마무리하는 중이에요", "Finishing up")) }
        if isCapturing, let startedAt { return Text(startedAt, style: .timer) }
        return Text(L("일시 중지", "Paused"))
    }

    var body: some View {
        if compact {
            Button(action: onOpen) {
                Image(systemName: "waveform")
                    .font(.system(size: 18, weight: .medium))
                    .frame(width: 44, height: 44)
                    .foregroundStyle(.white)
                    .background(ArcaTheme.ember, in: Circle())
            }
            .buttonStyle(.plain)
            .arcaInteractiveCursor()
            .keyboardShortcut("n", modifiers: .command)
            .help(L("녹음 중 · 열기", "Recording · Open"))
            .accessibilityLabel(L("녹음 화면 열기", "Open recording"))
            .accessibilityValue(timerText)
            .contextMenu {
                Button(L("녹음 끝내기", "Stop recording"), action: onStop)
                    .disabled(isStopping)
            }
        } else {
            HStack(spacing: 0) {
                Button(action: onOpen) {
                    HStack(spacing: 9) {
                        Circle().fill(.white).frame(width: 8, height: 8)
                        timerText.monospacedDigit()
                            .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .frame(height: 20)
                    }
                    .padding(.leading, 16).padding(.trailing, 9)
                    .frame(maxWidth: .infinity, minHeight: 44, maxHeight: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .keyboardShortcut("n", modifiers: .command)
                .help(L("녹음 중 · 열기", "Recording · Open"))
                .accessibilityLabel(L("녹음 화면 열기", "Open recording"))
                .accessibilityValue(timerText)

                Button(action: onStop) {
                    RoundedRectangle(cornerRadius: 2)
                        .fill(.white).frame(width: 9, height: 9)
                        .frame(width: 28, height: 28)
                        .background(.white.opacity(0.24), in: Circle())
                        .padding(.trailing, 8)
                        .frame(height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .disabled(isStopping)
                .help(L("녹음 끝내기", "Stop recording"))
                .accessibilityLabel(L("녹음 끝내기", "Stop recording"))
            }
            .frame(height: 44)
            .foregroundStyle(.white)
            .background(ArcaTheme.ember, in: Capsule())
        }
    }
}
#endif
