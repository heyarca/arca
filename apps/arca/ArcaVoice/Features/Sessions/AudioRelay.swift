import Foundation
import SwiftData
import ArcaVoiceKit

/// On-demand audio transfer through the arca-brain repo. Audio normally stays
/// on the device that recorded it; when the user asks, the owning device
/// uploads `audio/<uid>/<channel>.m4a` and any other device can download it
/// and re-listen. Manual and per-session — never automatic bulk sync.
@MainActor
@Observable
final class AudioRelay {
    static let shared = AudioRelay()

    enum Activity: Equatable {
        case idle
        case working(String)
        case done(String)
        case failed(String)
    }

    /// Per-session activity, keyed by `RecordingSession.directoryName`.
    private(set) var activity: [String: Activity] = [:]

    /// GitHub's contents API rejects files over 100MB; leave headroom.
    private static let maxBytes = 90 * 1024 * 1024

    func state(for uid: String) -> Activity { activity[uid] ?? .idle }

    /// Push every locally-present audio file of this session to the brain.
    func upload(session: RecordingSession) async {
        let uid = session.directoryName
        guard let relay = GitHubRelay() else {
            activity[uid] = .failed(Self.relayNotConfigured)
            return
        }
        let assets = session.audioAssets.filter {
            FileManager.default.fileExists(atPath: SessionPaths.resolve(relativePath: $0.relativePath).path)
        }
        guard !assets.isEmpty else {
            activity[uid] = .failed("No local audio on this device")
            return
        }

        for (index, asset) in assets.enumerated() {
            let url = SessionPaths.resolve(relativePath: asset.relativePath)
            activity[uid] = .working("Uploading \(index + 1)/\(assets.count)…")
            do {
                let data = try Data(contentsOf: url)
                guard data.count <= Self.maxBytes else {
                    activity[uid] = .failed("\(url.lastPathComponent) is over the 90MB relay limit")
                    return
                }
                let path = "audio/\(uid)/\(url.lastPathComponent)"
                let existing = try? await relay.listDirectory(path: "audio/\(uid)")
                let sha = existing?.first(where: { $0.name == url.lastPathComponent })?.sha
                try await relay.pushRaw(data, path: path, sha: sha,
                                        message: "audio for \(session.title)")
            } catch {
                activity[uid] = .failed(error.localizedDescription)
                return
            }
        }
        activity[uid] = .done("Audio is in the brain — other devices can download it")
    }

    /// Fetch this session's audio from the brain onto this device.
    func download(session: RecordingSession) async {
        let uid = session.directoryName
        guard let relay = GitHubRelay() else {
            activity[uid] = .failed(Self.relayNotConfigured)
            return
        }
        let remoteDirectory = "audio/\(uid)"
        await download(
            session: session, directory: SessionPaths.directory(for: uid),
            list: { try await relay.listDirectory(path: remoteDirectory).map(\.name) },
            pull: { name in try await relay.pullRaw(path: "\(remoteDirectory)/\(name)") },
            save: {
                guard let context = session.modelContext else { throw MissingSessionContext() }
                try context.save()
            })
    }

    func download(
        session: RecordingSession,
        directory: URL,
        list: () async throws -> [String],
        pull: (String) async throws -> Data?,
        save: () throws -> Void
    ) async {
        let uid = session.directoryName
        let files = FileManager.default
        let staging = directory.appendingPathComponent(".relay-download-\(UUID().uuidString)", isDirectory: true)
        var stagedNames: [String] = []
        var installedFiles: [URL] = []
        var emptyFileBackups: [(destination: URL, backup: URL)] = []
        var addedAssets: [AudioAsset] = []
        var keepStaging = false
        defer {
            if !keepStaging && files.fileExists(atPath: staging.path) { try? files.removeItem(at: staging) }
        }

        func regularFileByteCount(_ url: URL) throws -> Int64? {
            guard files.fileExists(atPath: url.path) else { return nil }
            let attributes = try files.attributesOfItem(atPath: url.path)
            guard attributes[.type] as? FileAttributeType == .typeRegular else { return nil }
            return (attributes[.size] as? NSNumber)?.int64Value
        }

        func hasLocalAudio(_ name: String) throws -> Bool {
            try (regularFileByteCount(directory.appendingPathComponent(name)) ?? 0) > 0
        }

        activity[uid] = .working(L("브레인을 확인하는 중이에요", "Checking the brain…"))
        do {
            let listing = try await list()
            guard !listing.isEmpty else {
                activity[uid] = .failed(L("설정된 GitHub 저장소에서 이 녹음의 오디오를 찾지 못했어요.",
                                          "Couldn't find this recording's audio in the configured GitHub repository."))
                return
            }

            // Stage one file at a time. A listed file can disappear before
            // its fetch, and publishing just one channel would hide Download.
            for (index, name) in listing.enumerated() {
                activity[uid] = .working(L("오디오 가져오는 중 \(index + 1)/\(listing.count)…",
                                            "Downloading \(index + 1)/\(listing.count)…"))
                if try hasLocalAudio(name) { continue }
                guard let data = try await pull(name), !data.isEmpty else { continue }
                if stagedNames.isEmpty {
                    try files.createDirectory(at: staging, withIntermediateDirectories: true)
                }
                try data.write(to: staging.appendingPathComponent(name))
                stagedNames.append(name)
            }

            let missing = try listing.filter { name in
                if stagedNames.contains(name) { return false }
                return try !hasLocalAudio(name)
            }.count
            guard missing == 0 else {
                activity[uid] = .failed(missing == listing.count
                    ? L("목록에 있는 오디오 파일을 하나도 가져오지 못했어요. 다시 시도해 주세요.",
                        "None of the listed audio files could be downloaded. Try again.")
                    : L("일부 파일을 가져오지 못해 새 오디오를 저장하지 않았어요. 다시 시도해 주세요.",
                        "Some audio files couldn't be downloaded. No new audio was saved. Try again."))
                return
            }

            for name in stagedNames {
                let destination = directory.appendingPathComponent(name)
                if try regularFileByteCount(destination) == 0 {
                    let backup = staging.appendingPathComponent(".empty-\(UUID().uuidString)")
                    try files.moveItem(at: destination, to: backup)
                    emptyFileBackups.append((destination, backup))
                    guard try regularFileByteCount(backup) == 0 else { throw CocoaError(.fileWriteFileExists) }
                }
                // Moving without replacement protects files created during the fetch.
                try files.moveItem(at: staging.appendingPathComponent(name), to: destination)
                installedFiles.append(destination)
            }

            let existingPaths = Set(session.audioAssets.map(\.relativePath))
            addedAssets = listing.compactMap { name in
                let relativePath = "\(uid)/\(name)"
                guard !existingPaths.contains(relativePath) else { return nil }
                let channel: CaptureChannel = name.lowercased().contains("system") ? .systemAudio : .microphone
                return AudioAsset(channel: channel, relativePath: relativePath, duration: session.duration)
            }
            if !addedAssets.isEmpty {
                session.audioAssets.append(contentsOf: addedAssets)
                try save()
            }
            activity[uid] = .done(stagedNames.isEmpty
                ? L("이 기기에 오디오가 있어요", "Audio is on this device")
                : L("오디오를 가져왔어요", "Audio downloaded"))
        } catch {
            if !addedAssets.isEmpty {
                session.audioAssets.removeAll { asset in addedAssets.contains { $0 === asset } }
                for asset in addedAssets { asset.modelContext?.delete(asset) }
            }
            var cleanupFailed = false
            for url in installedFiles {
                do { try files.removeItem(at: url) }
                catch { cleanupFailed = true }
            }
            for (destination, backup) in emptyFileBackups {
                do { try files.moveItem(at: backup, to: destination) }
                catch { keepStaging = true; cleanupFailed = true }
            }
            let cleanupMessage = cleanupFailed
                ? L(" 오디오 파일을 이전 상태로 모두 되돌리지 못했어요.", " The audio files could not be fully restored.")
                : ""
            activity[uid] = .failed(error.localizedDescription + cleanupMessage)
        }
    }

    private static var relayNotConfigured: String {
        L("이 Arca 계정에 GitHub 동기화가 설정되지 않았어요.", "GitHub sync isn't configured for this Arca account.")
    }

    private struct MissingSessionContext: LocalizedError {
        var errorDescription: String? {
            L("이 기기에 녹음 정보를 저장하지 못했어요.", "Couldn't save the recording on this device.")
        }
    }
}
