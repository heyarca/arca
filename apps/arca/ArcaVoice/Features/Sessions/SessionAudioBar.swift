import SwiftUI
import AVFoundation
import ArcaVoiceKit
import Accelerate

/// Playback + cross-device transfer for a session's recording. Channel-split
/// sessions (mic + system audio) play both files in lockstep so the meeting
/// sounds whole again.
struct SessionAudioBar: View {
    let session: RecordingSession

    @State private var playback = SessionPlayback()
    @State private var relay = AudioRelay.shared

    @State private var hasCheckedLocalFiles = false
    @State private var waveformPeaks: [Float]?
    @State private var waveformSourceFiles: [SessionWaveformFile] = []

    private struct WaveformRequest: Equatable {
        let urls: [URL]
        let activity: AudioRelay.Activity
    }

    private var waveformRequest: WaveformRequest {
        WaveformRequest(
            urls: session.audioAssets.map { SessionPaths.resolve(relativePath: $0.relativePath) },
            activity: relay.state(for: session.directoryName)
        )
    }

    private var localFiles: [URL] {
        waveformSourceFiles.map(\.url)
    }

    var body: some View {
        craftedBody
    }

    private var craftedBody: some View {
        VStack(alignment: .leading, spacing: 10) {
            #if os(macOS)
            playerRow
                .contextMenu {
                    if !localFiles.isEmpty { sendRow }
                }
            #else
            playerRow
            #endif
            if hasCheckedLocalFiles {
                if session.audioAssets.isEmpty, session.duration > 0 {
                    ArcaInfoCard { purgedRow }
                } else if localFiles.isEmpty {
                    ArcaInfoCard { downloadRow }
                } else {
                    #if os(iOS)
                    sendRow.padding(.horizontal, 8)
                    #endif
                }
            }
            statusRow.padding(.horizontal, 8)
        }
        .task(id: waveformRequest) {
            #if DEBUG && os(macOS)
            if let preview = SessionAudioPreview.waveforms[session.directoryName] {
                waveformSourceFiles = [SessionWaveformFile(URL(fileURLWithPath: "/dev/null"))]
                hasCheckedLocalFiles = true
                waveformPeaks = preview.peaks
                playback.preparePreview(currentTime: preview.currentTime, duration: session.duration)
                return
            }
            #endif
            waveformPeaks = nil
            let files = await SessionWaveformCache.shared.localFiles(at: waveformRequest.urls)
            guard !Task.isCancelled else { return }
            if waveformSourceFiles != files { playback.stop() }
            waveformSourceFiles = files
            hasCheckedLocalFiles = true
            let peaks = await SessionWaveformCache.shared.peaks(for: files)
            guard !Task.isCancelled else { return }
            waveformPeaks = peaks
        }
        .onDisappear { playback.stop() }
    }

    private var playerSpacing: CGFloat {
        #if os(macOS)
        14
        #else
        12
        #endif
    }

    private var playerRow: some View {
        HStack(spacing: playerSpacing) {
            ArcaPrimaryRoundButton(
                symbol: playback.isPlaying ? "pause.fill" : "play.fill",
                label: playback.isPlaying ? L("일시 정지", "Pause") : L("재생", "Play")
            ) {
                playback.toggle(files: localFiles)
            }

            if let waveformPeaks, !localFiles.isEmpty {
                SessionWaveformSeekBar(
                    peaks: waveformPeaks,
                    progress: playback.progress,
                    duration: playback.isLoaded ? playback.duration : session.duration,
                    seek: { playback.seek(to: $0, files: localFiles) }
                )
            } else {
                Slider(
                    value: Binding(
                        get: { playback.progress },
                        set: { playback.seek(to: $0, files: localFiles) }),
                    in: 0...1)
                    .tint(ArcaTheme.ink)
                    .accessibilityLabel(L("재생 위치", "Playback position"))
            }

            Text(Duration.seconds(playback.currentTime).formatted(.time(pattern: .minuteSecond))
                 + " / " + Duration.seconds(playback.isLoaded ? playback.duration : session.duration)
                    .formatted(.time(pattern: .minuteSecond)))
                .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                .monospacedDigit()
                .foregroundStyle(ArcaTheme.mute)
                .fixedSize()
        }
        .padding(.leading, 8)
        #if os(macOS)
        .padding(.trailing, 18)
        #else
        .padding(.trailing, 16)
        #endif
        .frame(height: 52)
        #if os(macOS)
        .arcaGlass(radius: 26, desktop: true)
        #else
        .arcaGlass(radius: 26)
        #endif
        .disabled(localFiles.isEmpty)
    }

    private var sendRow: some View {
        Button {
            Task { await relay.upload(session: session) }
        } label: {
            Label(L("다른 기기로 오디오 보내기", "Send audio to your other devices"),
                  systemImage: "arrow.up.to.line.compact")
                .font(.caption)
        }
        .buttonStyle(.borderless)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
        .disabled(isWorking)
    }

    #if os(macOS)
    /// The janitor removed this recording's audio after its retention period.
    private var purgedRow: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "internaldrive").foregroundStyle(ArcaTheme.dim)
            VStack(alignment: .leading, spacing: 2) {
                Text(L("보관 기간이 지나서 오디오를 지웠어요", "Audio was deleted after the retention period"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                Text(L("받아쓰기와 회의록은 남아 있어요. 보관 기간은 설정 › 저장 공간에서 바꿀 수 있어요.",
                       "The transcript and notes are still here. You can change the retention period in Settings › Storage."))
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
    }

    private var downloadRow: some View {
        HStack(spacing: 10) {
            Image(systemName: "waveform.slash")
                .foregroundStyle(ArcaTheme.dim)
            VStack(alignment: .leading, spacing: 2) {
                Text(L("녹음이 다른 기기에 있어요", "This recording is on another device"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                Text(L("가져오면 여기서 다시 들을 수 있어요.",
                       "Download it to listen here."))
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 8)
            Button {
                Task { await relay.download(session: session) }
            } label: {
                if isWorking {
                    ProgressView().controlSize(.small)
                } else {
                    Text(L("가져오기", "Download"))
                }
            }
            .buttonStyle(MacActionDialogButtonStyle())
            .fixedSize()
            .disabled(isWorking)
        }
    }

    private var statusRow: some View {
        MacAudioRelayStatus(activity: relay.state(for: session.directoryName))
    }
    #else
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
    #endif

    private var isWorking: Bool {
        if case .working = relay.state(for: session.directoryName) { return true }
        return false
    }
}

#if DEBUG && os(macOS)
/// Screenshot-only waveform state keyed by session directory; no audio is read or played.
@MainActor
enum SessionAudioPreview {
    struct Waveform {
        var peaks: [Float]
        var currentTime: Double
    }

    static var waveforms: [String: Waveform] = [:]
}

#endif
#if os(macOS)
struct MacAudioRelayStatus: View {
    let activity: AudioRelay.Activity

    var body: some View {
        switch activity {
        case .idle:
            EmptyView()
        case .working(let message):
            Label(message, systemImage: "arrow.triangle.2.circlepath")
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
        case .done(let message):
            Label(message, systemImage: "checkmark.circle.fill")
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(SettingsStatusColor.success)
        case .failed(let message):
            Label(message, systemImage: "exclamationmark.triangle.fill")
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
        }
    }
}

#endif
private struct SessionWaveformSeekBar: View {
    let peaks: [Float]
    let progress: Double
    let duration: Double
    let seek: (Double) -> Void

    @GestureState private var isHorizontalDrag: Bool?

    var body: some View {
        GeometryReader { geometry in
            Canvas { context, size in
                let barWidth: CGFloat = 3
                #if os(macOS)
                let gap: CGFloat = 3.4
                let radius: CGFloat = 1.5
                let unplayed = Color.adaptive(light: 0xC3C6CE, dark: 0x4A4D55)
                #else
                let gap: CGFloat = 2.5
                let radius: CGFloat = 1
                let unplayed = ArcaTheme.mute.opacity(0.4)
                #endif
                let count = min(peaks.count, max(1, Int((size.width + gap) / (barWidth + gap))))
                let totalWidth = CGFloat(count) * barWidth + CGFloat(count - 1) * gap
                let leading = (size.width - totalWidth) / 2
                for index in 0..<count {
                    let start = index * peaks.count / count
                    let end = (index + 1) * peaks.count / count
                    let peak = peaks[start..<end].max() ?? 0
                    let height = 4 + CGFloat(peak) * 18
                    let rect = CGRect(
                        x: leading + CGFloat(index) * (barWidth + gap),
                        y: (size.height - height) / 2,
                        width: barWidth,
                        height: height
                    )
                    context.fill(
                        Path(roundedRect: rect, cornerRadius: radius),
                        with: .color(Double(index) / Double(count) < progress
                            ? ArcaTheme.ink : unplayed)
                    )
                }
            }
            .contentShape(Rectangle())
            .simultaneousGesture(
                DragGesture(minimumDistance: 10)
                    .updating($isHorizontalDrag) { value, isHorizontal, _ in
                        if isHorizontal == nil {
                            isHorizontal = abs(value.translation.width) > abs(value.translation.height)
                        }
                    }
                    .onChanged { value in
                        guard isHorizontalDrag != false,
                              abs(value.translation.width) > abs(value.translation.height),
                              geometry.size.width > 0 else { return }
                        seek(min(1, max(0, value.location.x / geometry.size.width)))
                    }
            )
            .simultaneousGesture(
                SpatialTapGesture().onEnded { value in
                    guard geometry.size.width > 0 else { return }
                    seek(min(1, max(0, value.location.x / geometry.size.width)))
                }
            )
        }
        .frame(minWidth: 44, minHeight: 44)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L("재생 위치", "Playback position"))
        .accessibilityValue(
            Duration.seconds(progress * duration).formatted(.time(pattern: .minuteSecond))
                + " / " + Duration.seconds(duration).formatted(.time(pattern: .minuteSecond))
        )
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: seek(min(1, progress + 0.05))
            case .decrement: seek(max(0, progress - 0.05))
            @unknown default: break
            }
        }
    }
}

private struct SessionWaveformFile: Hashable, Sendable {
    let url: URL
    let byteCount: Int?
    let modified: Date?

    init(_ url: URL) {
        self.url = url
        let attributes = try? FileManager.default.attributesOfItem(atPath: url.path)
        byteCount = (attributes?[.size] as? NSNumber)?.intValue
        modified = attributes?[.modificationDate] as? Date
    }
}

/// Decodes on its own executor, not on the main actor. Cache entries include file
/// metadata so replacing or downloading an asset invalidates an earlier result.
private actor SessionWaveformCache {
    static let shared = SessionWaveformCache()
    private struct Entry {
        let files: [SessionWaveformFile]
        let peaks: [Float]?
    }
    private var entries: [Entry] = []

    func localFiles(at urls: [URL]) -> [SessionWaveformFile] {
        urls.map(SessionWaveformFile.init).filter { $0.byteCount != nil }
    }

    func peaks(for files: [SessionWaveformFile]) -> [Float]? {
        guard !files.isEmpty else { return nil }
        if let entry = entries.first(where: { $0.files == files }) {
            return entry.peaks
        }
        let peaks: [Float]?
        do {
            peaks = try decode(files: files)
        } catch is CancellationError {
            return nil
        } catch {
            peaks = nil
        }
        entries.append(Entry(files: files, peaks: peaks))
        if entries.count > 24 { entries.removeFirst() }
        return peaks
    }

    private func decode(files: [SessionWaveformFile]) throws -> [Float]? {
        let audioFiles = try files.map {
            try AVAudioFile(forReading: $0.url, commonFormat: .pcmFormatFloat32, interleaved: false)
        }
        let duration = audioFiles.map {
            Double($0.length) / $0.processingFormat.sampleRate
        }.max() ?? 0
        guard duration.isFinite, duration > 0 else { return nil }
        var peaks = [Float](repeating: 0, count: 96)
        for file in audioFiles {
            guard let buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 8192) else {
                return nil
            }
            let framesPerBin = duration * file.processingFormat.sampleRate / Double(peaks.count)
            var offset: AVAudioFramePosition = 0
            while offset < file.length {
                try Task.checkCancellation()
                try file.read(into: buffer)
                guard buffer.frameLength > 0, let channels = buffer.floatChannelData else { return nil }
                let frameCount = Int(buffer.frameLength)
                var frame = 0
                while frame < frameCount {
                    let bin = min(peaks.count - 1, Int(Double(offset + AVAudioFramePosition(frame)) / framesPerBin))
                    let boundary = AVAudioFramePosition(ceil(Double(bin + 1) * framesPerBin))
                    let end = min(frameCount, max(frame + 1, Int(boundary - offset)))
                    for channel in 0..<Int(buffer.format.channelCount) {
                        var peak: Float = 0
                        vDSP_maxmgv(channels[channel].advanced(by: frame), 1, &peak, vDSP_Length(end - frame))
                        if peak.isFinite { peaks[bin] = max(peaks[bin], peak) }
                    }
                    frame = end
                }
                offset += AVAudioFramePosition(buffer.frameLength)
            }
        }
        if let maximum = peaks.max(), maximum > 0 {
            peaks = peaks.map { $0 / maximum }
        }
        return peaks
    }
}

#if os(iOS) && DEBUG
/// Synthetic PCM for DEBUG screenshots; no player, microphone or audio session.
enum SessionAudioWaveformFixture {
    enum Failure: Error {
        case fixtureAllocation
    }

    /// A four-step amplitude envelope for DEBUG recording seeds.
    static func writeFixture(to url: URL, duration: Int = 1, level: Float = 1) throws {
        guard duration > 0,
              let format = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 1),
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 48_000),
              let samples = buffer.floatChannelData?[0] else { throw Failure.fixtureAllocation }
        buffer.frameLength = 48_000
        let amplitudes: [Float] = [0, 0.25, 0.5, 1]
        let file = try AVAudioFile(forWriting: url, settings: format.settings)
        for second in 0..<duration {
            for frame in 0..<48_000 {
                let step = Int((Double(second) + Double(frame) / 48_000) / Double(duration) * 4)
                samples[frame] = amplitudes[min(3, step)] * level * (frame.isMultiple(of: 2) ? 1 : -1)
            }
            try file.write(from: buffer)
        }
    }
}
#endif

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
    #if DEBUG && os(macOS)

    func preparePreview(currentTime: Double, duration: Double) {
        self.currentTime = currentTime
        self.duration = duration
    }
    #endif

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
