import AVFoundation
import ArcaVoiceKit
import Observation

struct SessionAudioSource: Equatable {
    struct Asset: Hashable, Sendable {
        let channel: CaptureChannel
        let url: URL

        func contains(_ channel: CaptureChannel) -> Bool { self.channel == channel || self.channel == .mixed }
    }

    let directory: String
    let assets: [Asset]
}

struct SessionAudioFile: Hashable, Sendable {
    let asset: SessionAudioSource.Asset
    let byteCount: Int?
    let modified: Date?
    let duration: TimeInterval

    var url: URL { asset.url }

    init(_ asset: SessionAudioSource.Asset) {
        self.asset = asset
        let attributes = try? FileManager.default.attributesOfItem(atPath: asset.url.path)
        guard attributes?[.type] as? FileAttributeType == .typeRegular,
              let size = (attributes?[.size] as? NSNumber)?.intValue, size > 0 else {
            byteCount = nil
            modified = nil
            duration = 0
            return
        }
        byteCount = size
        modified = attributes?[.modificationDate] as? Date
        if let file = try? AVAudioFile(forReading: asset.url), file.processingFormat.sampleRate > 0 {
            duration = Double(file.length) / file.processingFormat.sampleRate
        } else {
            duration = 0
        }
    }
}

/// Both split recording channels use the same playback position in seconds.
@MainActor
@Observable
final class SessionPlayback: NSObject, AVAudioPlayerDelegate {
    private(set) var isPlaying = false
    private(set) var currentTime: TimeInterval = 0
    private(set) var duration: TimeInterval?

    private var source: SessionAudioSource?
    private(set) var localFiles: [SessionAudioFile]?
    @ObservationIgnored private var players: [(asset: SessionAudioSource.Asset, audio: AVAudioPlayer)] = []
    @ObservationIgnored private var clock: AVAudioPlayer?
    @ObservationIgnored private var ticker: Task<Void, Never>?

    var progress: Double { duration.map { min(1, currentTime / $0) } ?? 0 }

    func updateSource(_ source: SessionAudioSource) {
        guard self.source != source else { return }
        stop()
        self.source = source
        localFiles = nil
    }

    func updateLocalFiles(_ files: [SessionAudioFile], for source: SessionAudioSource) {
        guard self.source == source, localFiles != files else { return }
        stop()
        localFiles = files
    }

    func files(for source: SessionAudioSource) -> [SessionAudioFile]? {
        self.source == source ? localFiles : nil
    }

    func toggle(source: SessionAudioSource) {
        guard load(source: source), let clock else { return }
        if isPlaying {
            currentTime = clock.currentTime
            pause()
        } else {
            #if os(iOS)
            // Do not reconfigure the audio session out from under a live capture.
            if !AudioSessionArbiter.isRecordingClaimed {
                try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .spokenAudio)
                try? AVAudioSession.sharedInstance().setActive(true)
            }
            #endif
            positionPlayers(at: currentTime < clock.duration ? currentTime : 0)
            playFromCurrentPosition()
        }
    }

    func canSeek(to seconds: TimeInterval, channel: CaptureChannel, source: SessionAudioSource) -> Bool {
        seconds.isFinite && seconds >= 0 && files(for: source)?.contains {
            $0.asset.contains(channel) && seconds < $0.duration
        } == true
    }

    func seek(to seconds: TimeInterval, channel: CaptureChannel, source: SessionAudioSource) {
        // Don't seek into silence when the speaking channel was purged, not yet
        // downloaded, or truncated. Recheck the actual player after opening it.
        guard canSeek(to: seconds, channel: channel, source: source),
              load(source: source),
              players.contains(where: { $0.asset.contains(channel) && seconds < $0.audio.duration })
        else { return }
        seek(toSeconds: seconds)
    }

    func seek(toFraction fraction: Double, source: SessionAudioSource) {
        guard fraction.isFinite, load(source: source), let duration else { return }
        seek(toSeconds: min(1, max(0, fraction)) * duration)
    }

    private func seek(toSeconds seconds: TimeInterval) {
        let resume = isPlaying
        if resume { pause() }
        positionPlayers(at: seconds)
        if resume { playFromCurrentPosition() }
    }

    private func positionPlayers(at seconds: TimeInterval) {
        for (_, audio) in players { audio.currentTime = min(seconds, audio.duration) }
        currentTime = seconds
    }

    private func playFromCurrentPosition() {
        guard let clock else { return }
        let active = players.map(\.audio).filter { currentTime < $0.duration }
        active.forEach { $0.prepareToPlay() }
        // A shorter channel may have ended; loop over the channels that cover
        // this position and restart them together on the same device clock.
        let startAt = clock.deviceCurrentTime + 0.05
        isPlaying = active.map { $0.play(atTime: startAt) }.contains(true)
        if isPlaying { tick() }
    }

    private func pause() {
        players.forEach { $0.audio.pause() }
        isPlaying = false
        ticker?.cancel()
    }

    func stop() {
        ticker?.cancel()
        players.forEach { $0.audio.stop() }
        players = []
        clock = nil
        isPlaying = false
        currentTime = 0
        duration = nil
    }

    private func load(source: SessionAudioSource) -> Bool {
        guard let files = files(for: source), !files.isEmpty else { return false }
        if !players.isEmpty { return true }
        players = files.compactMap { file in
            guard let audio = try? AVAudioPlayer(contentsOf: file.url),
                  audio.duration.isFinite, audio.duration > 0 else { return nil }
            audio.delegate = self
            return (file.asset, audio)
        }
        // A shorter or missing channel can't drive the combined clock.
        clock = players.map(\.audio).max { $0.duration < $1.duration }
        duration = clock?.duration
        return clock != nil
    }

    private func tick() {
        ticker?.cancel()
        ticker = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(250))
                guard !Task.isCancelled, let self, let clock = self.clock else { return }
                self.currentTime = clock.currentTime
            }
        }
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        let id = ObjectIdentifier(player)
        Task { @MainActor in
            guard isPlaying, players.contains(where: { ObjectIdentifier($0.audio) == id }),
                  players.allSatisfy({ !$0.audio.isPlaying }) else { return }
            isPlaying = false
            currentTime = 0
            ticker?.cancel()
        }
    }
}
