import ArcaVoiceKit
import SwiftData

@MainActor
enum SessionAudioDownloadCommit {
    static func install(_ download: AudioDownloadTransaction, for session: RecordingSession,
                        save: () throws -> Void) throws {
        try download.install { names in
            let existingPaths = Set(session.audioAssets.map(\.relativePath))
            let added = names.compactMap { name -> AudioAsset? in
                let path = "\(session.directoryName)/\(name)"
                guard !existingPaths.contains(path) else { return nil }
                let channel: CaptureChannel = name.lowercased().contains("system") ? .systemAudio : .microphone
                return AudioAsset(channel: channel, relativePath: path, duration: session.duration)
            }
            guard !added.isEmpty else { return }
            let previousAuthority = session.locallyAuthoredForSharing
            if previousAuthority == nil { session.locallyAuthoredForSharing = false }
            session.audioAssets.append(contentsOf: added)
            do {
                try save()
            } catch {
                session.locallyAuthoredForSharing = previousAuthority
                session.audioAssets.removeAll { asset in added.contains { $0 === asset } }
                for asset in added { asset.modelContext?.delete(asset) }
                throw error
            }
        }
    }
}
