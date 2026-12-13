#if os(iOS)
import ArcaVoiceKit
import AVFoundation
import SwiftUI

/// Device copies are usable here without being included in share, export,
/// transcript generation, or the phone's editable recording state.
struct PrivateMeetingCopiesView: View {
    let session: RecordingSession
    @State private var inbox = PrivateMeetingInbox.shared
    @State private var player: AVAudioPlayer?
    @State private var playing: URL?
    @State private var playbackFailed = false

    var body: some View {
        let _ = inbox.updated
        if let root = PrivateMeetingInbox.root(for: session, sessions: SessionPaths.sessionsRoot) {
            let audio = PrivateMeetingCopy.installed(root: root, kind: .audioSync)
            let draft = PrivateMeetingCopy.installed(root: root, kind: .draftSync)
            if audio != nil || draft != nil {
                VStack(alignment: .leading, spacing: 10) {
                    Text(L("Mac에서 받은 비공개 사본", "Private copies from Mac")).font(.headline)
                    if let draft, let text = try? String(contentsOf: draft.file(0), encoding: .utf8) {
                        DisclosureGroup(L("Mac 회의 초안", "Mac meeting draft")) {
                            Text(verbatim: text).frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    if let audio {
                        ForEach(Array(audio.assets.enumerated()), id: \.offset) { index, file in
                            let url = audio.file(index)
                            Button { play(url) } label: {
                                Label(playing == url ? L("정지", "Stop") : title(file.format, index),
                                      systemImage: playing == url ? "stop.fill" : "play.fill")
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    if playbackFailed {
                        Text(L("녹음을 재생할 수 없어요.", "Could not play the recording.")).font(.footnote)
                    }
                }
                .padding(.vertical, 10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .onDisappear { stop() }
            }
        }
    }

    private func title(_ format: PrivateMeetingCopy.Format, _ index: Int) -> String {
        switch format {
        case .mic: L("마이크 트랙 \(index + 1)", "Microphone track \(index + 1)")
        case .system: L("시스템 오디오 트랙 \(index + 1)", "System audio track \(index + 1)")
        case .wav, .txt: L("녹음 재생", "Play recording")
        }
    }

    private func stop() {
        player?.stop()
        player = nil
        playing = nil
    }

    private func play(_ url: URL) {
        let wasPlaying = playing == url && player?.isPlaying == true
        stop()
        playbackFailed = false
        guard !wasPlaying else { return }
        guard !AudioSessionArbiter.isRecordingClaimed else { playbackFailed = true; return }
        do {
            try AVAudioSession.sharedInstance().setCategory(.playback, mode: .spokenAudio)
            try AVAudioSession.sharedInstance().setActive(true)
            let loaded = try AVAudioPlayer(contentsOf: url)
            guard loaded.play() else { playbackFailed = true; return }
            player = loaded
            playing = url
        } catch { playbackFailed = true }
    }
}
#endif
