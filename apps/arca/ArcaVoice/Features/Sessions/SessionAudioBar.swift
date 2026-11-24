import SwiftUI
import AVFoundation
import ArcaVoiceKit
import Accelerate

extension SessionAudioSource {
    init(session: RecordingSession) {
        directory = session.directoryName
        assets = session.audioAssets.map {
            Asset(channel: $0.channel, url: SessionPaths.resolve(relativePath: $0.relativePath))
        }.sorted { ($0.url.path, $0.channel.rawValue) < ($1.url.path, $1.channel.rawValue) }
    }
}

/// File discovery and player lifetime belong to the detail, not the scrolling player row.
struct SessionAudioLoading: ViewModifier {
    let source: SessionAudioSource
    let playback: SessionPlayback

    private struct Request: Equatable {
        let source: SessionAudioSource
        let revision: UUID?
    }

    func body(content: Content) -> some View {
        let request = Request(source: source, revision: SyncCenter.shared.localAudioRevision(for: source.directory))
        content.task(id: request) {
            guard !Task.isCancelled else { return }
            playback.updateSource(request.source)
            let files = await SessionWaveformCache.shared.localFiles(for: request.source.assets)
            guard !Task.isCancelled else { return }
            playback.updateLocalFiles(files, for: request.source)
        }
        .onDisappear { playback.stop() }
    }
}

/// Playback controls and manual cross-device transfer for a session's recording.
struct SessionAudioBar: View {
    let session: RecordingSession
    let source: SessionAudioSource
    let playback: SessionPlayback

    @State private var waveformPeaks: [Float]?

    private var files: [SessionAudioFile]? { playback.files(for: source) }

    private var previewWaveform: (peaks: [Float], currentTime: Double)? {
        #if DEBUG && os(macOS)
        if let preview = SessionAudioPreview.waveforms[session.directoryName] {
            return (preview.peaks, preview.currentTime)
        }
        #endif
        return nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            playerRow
            if let files, previewWaveform == nil {
                if files.isEmpty {
                    RecordingAudioTransferCard(session: session, hasLocalAudio: false)
                } else {
                    RecordingSendButton(session: session)
                    RecordingAudioTransferCard(session: session, hasLocalAudio: true)
                }
            }
        }
        .task(id: files) {
            waveformPeaks = nil
            guard let files, !files.isEmpty else { return }
            let peaks = await SessionWaveformCache.shared.peaks(for: files)
            guard !Task.isCancelled else { return }
            waveformPeaks = peaks
        }
    }

    private var playerSpacing: CGFloat {
        #if os(macOS)
        14
        #else
        12
        #endif
    }

    private var playerRow: some View {
        let preview = previewWaveform
        let duration = playback.duration ?? session.duration
        let currentTime = preview?.currentTime ?? playback.currentTime
        let progress = preview != nil && duration > 0 ? currentTime / duration : playback.progress
        let timeLabel = Duration.seconds(currentTime).formatted(.time(pattern: .minuteSecond))
            + " / " + Duration.seconds(duration).formatted(.time(pattern: .minuteSecond))
        return HStack(spacing: playerSpacing) {
            ArcaPrimaryRoundButton(
                symbol: playback.isPlaying ? "pause.fill" : "play.fill",
                label: playback.isPlaying ? L("일시 정지", "Pause") : L("재생", "Play")
            ) {
                playback.toggle(source: source)
            }

            if let peaks = preview?.peaks ?? waveformPeaks {
                SessionWaveformSeekBar(
                    peaks: peaks,
                    progress: progress,
                    duration: duration,
                    seek: { playback.seek(toFraction: $0, source: source) }
                )
            } else {
                Slider(
                    value: Binding(
                        get: { playback.progress },
                        set: { playback.seek(toFraction: $0, source: source) }),
                    in: 0...1)
                    .tint(ArcaTheme.ink)
                    .accessibilityLabel(L("재생 위치", "Playback position"))
            }

            Text(timeLabel)
                .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                .monospacedDigit()
                .foregroundStyle(ArcaTheme.mute)
                .fixedSize()
                .accessibilityIdentifier("session-playback-time")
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
        .disabled(preview == nil && files?.isEmpty != false)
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

/// Decodes on its own executor, not on the main actor. Cache entries include file
/// metadata so replacing or downloading an asset invalidates an earlier result.
private actor SessionWaveformCache {
    static let shared = SessionWaveformCache()
    private struct Entry {
        let files: [SessionAudioFile]
        let peaks: [Float]?
    }
    private var entries: [Entry] = []

    func localFiles(for assets: [SessionAudioSource.Asset]) -> [SessionAudioFile] {
        assets.map(SessionAudioFile.init).filter { $0.byteCount != nil }
    }

    func peaks(for files: [SessionAudioFile]) -> [Float]? {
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

    private func decode(files: [SessionAudioFile]) throws -> [Float]? {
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
