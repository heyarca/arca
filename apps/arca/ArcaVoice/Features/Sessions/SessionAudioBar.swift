import SwiftUI
import AVFoundation
import ArcaVoiceKit

/// Playback + cross-device transfer for a session's recording. Channel-split
/// sessions (mic + system audio) play both files in lockstep so the meeting
/// sounds whole again.
struct SessionAudioBar: View {
    let session: RecordingSession

    @State private var playback = SessionPlayback()
    @State private var relay = AudioRelay.shared

    private var localFiles: [URL] {
        session.audioAssets
            .map { SessionPaths.resolve(relativePath: $0.relativePath) }
            .filter { FileManager.default.fileExists(atPath: $0.path) }
    }

    var body: some View {
        #if os(macOS)
        macBody
        #else
        iosBody
        #endif
    }

    #if os(macOS)
    private var macBody: some View {
        VStack(alignment: .leading, spacing: 10) {
            if session.audioAssets.isEmpty, session.duration > 0 {
                purgedRow
            } else if localFiles.isEmpty {
                downloadRow
            } else {
                macPlayerRow
                sendRow
            }
            statusRow
        }
        .padding(14)
        .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 12))
        .onDisappear { playback.stop() }
    }

    private var macPlayerRow: some View {
        HStack(spacing: 12) {
            Button {
                playback.toggle(files: localFiles)
            } label: {
                Image(systemName: playback.isPlaying ? "pause.circle.fill" : "play.circle.fill")
                    .font(.system(size: 34))
                    .foregroundStyle(.tint)
            }
            .buttonStyle(.arcaPress)

            VStack(spacing: 3) {
                Slider(
                    value: Binding(
                        get: { playback.progress },
                        set: { playback.seek(to: $0, files: localFiles) }),
                    in: 0...1)
                HStack {
                    Text(Duration.seconds(playback.currentTime).formatted(.time(pattern: .minuteSecond)))
                    Spacer()
                    Text(Duration.seconds(playback.duration).formatted(.time(pattern: .minuteSecond)))
                }
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
            }
        }
    }

    #endif

    #if os(iOS)
    private var iosBody: some View {
        VStack(alignment: .leading, spacing: 10) {
            if session.audioAssets.isEmpty, session.duration > 0 {
                ArcaInfoCard { purgedRow }
            } else if localFiles.isEmpty {
                ArcaInfoCard { downloadRow }
            } else {
                playerRow
                sendRow.padding(.horizontal, 8)
            }
            statusRow.padding(.horizontal, 8)
        }
        .onDisappear { playback.stop() }
    }

    private var playerRow: some View {
        HStack(spacing: 12) {
            ArcaPrimaryRoundButton(
                symbol: playback.isPlaying ? "pause.fill" : "play.fill",
                label: playback.isPlaying ? L("일시 정지", "Pause") : L("재생", "Play")
            ) {
                playback.toggle(files: localFiles)
            }

            Slider(
                value: Binding(
                    get: { playback.progress },
                    set: { playback.seek(to: $0, files: localFiles) }),
                in: 0...1)
                .tint(ArcaTheme.ink)
                .accessibilityLabel(L("재생 위치", "Playback position"))

            Text(Duration.seconds(playback.currentTime).formatted(.time(pattern: .minuteSecond))
                 + " / " + Duration.seconds(playback.isLoaded ? playback.duration : session.duration)
                    .formatted(.time(pattern: .minuteSecond)))
                .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                .monospacedDigit()
                .foregroundStyle(ArcaTheme.mute)
                .fixedSize()
        }
        .padding(.leading, 8)
        .padding(.trailing, 16)
        .frame(height: 52)
        .arcaGlass(radius: 26)
    }

    #endif

    private var sendRow: some View {
        Button {
            Task { await relay.upload(session: session) }
        } label: {
            Label(L("다른 기기로 오디오 보내기", "Send audio to your other devices"),
                  systemImage: "arrow.up.to.line.compact")
                .font(.caption)
        }
        .buttonStyle(.borderless)
        .disabled(isWorking)
    }

    /// The janitor removed this recording's audio after its retention period.
    private var purgedRow: some View {
        HStack(spacing: 10) {
            Image(systemName: "internaldrive").foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(L("보관 기간이 지나서 오디오를 지웠어요", "Audio was deleted after the retention period"))
                    .font(.subheadline.weight(.medium))
                Text(L("받아쓰기와 회의록은 남아 있어요. 보관 기간은 설정 › 저장 공간에서 바꿀 수 있어요.",
                       "The transcript and notes are still here. You can change the retention period in Settings › Storage."))
                    .font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
        }
    }

    private var downloadRow: some View {
        HStack(spacing: 10) {
            Image(systemName: "waveform.slash")
                .foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(L("녹음이 다른 기기에 있어요", "This recording is on another device"))
                    .font(.subheadline.weight(.medium))
                Text(L("가져오면 여기서 다시 들을 수 있어요.",
                       "Download it to listen here."))
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Button {
                Task { await relay.download(session: session) }
            } label: {
                if isWorking {
                    ProgressView().controlSize(.small)
                } else {
                    Text(L("가져오기", "Download"))
                        .font(.caption.weight(.semibold))
                }
            }
            .buttonStyle(.bordered)
            .disabled(isWorking)
        }
    }

    @ViewBuilder private var statusRow: some View {
        switch relay.state(for: session.directoryName) {
        case .idle:
            EmptyView()
        case .working(let message):
            Label(message, systemImage: "arrow.triangle.2.circlepath")
                .font(.caption).foregroundStyle(.secondary)
        case .done(let message):
            Label(message, systemImage: "checkmark.circle.fill")
                .font(.caption).foregroundStyle(.green)
        case .failed(let message):
            Label(message, systemImage: "exclamationmark.triangle.fill")
                .font(.caption).foregroundStyle(.orange)
        }
    }

    private var isWorking: Bool {
        if case .working = relay.state(for: session.directoryName) { return true }
        return false
    }
}

/// Plays 1..n audio files of one session in sync (mic + system channels).
@MainActor
@Observable
final class SessionPlayback: NSObject, AVAudioPlayerDelegate {
    private(set) var isPlaying = false
    private(set) var currentTime: Double = 0
    private(set) var duration: Double = 1

    @ObservationIgnored private var players: [AVAudioPlayer] = []
    @ObservationIgnored private var ticker: Task<Void, Never>?

    var progress: Double { duration > 0 ? min(1, currentTime / duration) : 0 }
    var isLoaded: Bool { !players.isEmpty }

    func toggle(files: [URL]) {
        if players.isEmpty {
            load(files: files)
        }
        guard let lead = players.first else { return }
        if isPlaying {
            players.forEach { $0.pause() }
            isPlaying = false
            ticker?.cancel()
        } else {
            #if os(iOS)
            // Playing back an old session must not reconfigure the audio session
            // out from under a recording that is happening right now — that
            // silently kills the live tap. `.playAndRecord` already routes
            // playback to the speaker, so playback works either way.
            if !AudioSessionArbiter.isRecordingClaimed {
                try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .spokenAudio)
                try? AVAudioSession.sharedInstance().setActive(true)
            }
            #endif
            // Shared start time keeps split channels phase-locked.
            let startAt = lead.deviceCurrentTime + 0.05
            players.forEach { $0.play(atTime: startAt) }
            isPlaying = true
            tick()
        }
    }

    func seek(to fraction: Double, files: [URL]) {
        if players.isEmpty { load(files: files) }
        guard duration > 0 else { return }
        let target = fraction * duration
        players.forEach { $0.currentTime = target }
        currentTime = target
    }

    func stop() {
        players.forEach { $0.stop() }
        players = []
        isPlaying = false
        ticker?.cancel()
    }

    private func load(files: [URL]) {
        players = files.compactMap { try? AVAudioPlayer(contentsOf: $0) }
        for player in players {
            player.delegate = self
            player.prepareToPlay()
        }
        duration = players.map(\.duration).max() ?? 1
    }

    private func tick() {
        ticker?.cancel()
        ticker = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                guard let self, let lead = self.players.first else { return }
                self.currentTime = lead.currentTime
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor in
            guard players.allSatisfy({ !$0.isPlaying }) else { return }
            isPlaying = false
            currentTime = 0
            ticker?.cancel()
        }
    }
}
