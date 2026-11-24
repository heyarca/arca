import ArcaVoiceCore
import Foundation

/// Audio becomes visible only after every file and its metadata are ready.
public struct AudioDownloadTransaction: Sendable {
    public enum Failure: LocalizedError {
        case localStorage
        case rollback

        public var errorDescription: String? {
            switch self {
            case .localStorage:
                return L("이 기기에 오디오를 저장하지 못했어요.", "Couldn't save the audio on this device.")
            case .rollback:
                return L("오디오 파일을 이전 상태로 모두 되돌리지 못했어요.", "The audio files could not be fully restored.")
            }
        }
    }

    private let directory: URL
    private let staging: URL
    private let names: [String]
    private let staged: Set<String>

    static func validate(names: [String]) throws {
        guard names.allSatisfy(isFilename),
              Set(names.map { $0.lowercased() }).count == names.count else {
            throw GitHubSyncError.missingFile
        }
    }

    private static func isFilename(_ name: String) -> Bool {
        !name.isEmpty && name.utf8.count <= 255 && !name.hasPrefix(".") && name.utf8.allSatisfy { byte in
            switch byte {
            case 45, 46, 48...57, 65...90, 95, 97...122: true
            default: false
            }
        }
    }

    public static func stage(names: [String], into directory: URL,
                             pull: @Sendable (String) async throws -> Data?) async throws -> Self {
        let files = FileManager.default
        guard !names.isEmpty else { throw GitHubSyncError.notFound }
        try validate(names: names)
        let root = directory.deletingLastPathComponent()
        let staging = root.appendingPathComponent(".relay-download-\(UUID().uuidString)", isDirectory: true)
        try checkDirectory(root)
        try checkDirectory(directory)
        var staged: Set<String> = []
        do {
            for name in names {
                try Task.checkCancellation()
                if try (byteCount(directory.appendingPathComponent(name)) ?? 0) > 0 { continue }
                guard let data = try await pull(name), !data.isEmpty else { throw GitHubSyncError.missingFile }
                try Task.checkCancellation()
                do {
                    if staged.isEmpty { try files.createDirectory(at: staging, withIntermediateDirectories: true) }
                    try data.write(to: staging.appendingPathComponent(name), options: .atomic)
                } catch {
                    throw Failure.localStorage
                }
                staged.insert(name)
            }
            return Self(directory: directory, staging: staging, names: names, staged: staged)
        } catch {
            try? files.removeItem(at: staging)
            throw error
        }
    }

    /// Commits on the caller's executor. No suspension between authorization,
    /// file install, and metadata save. A failed save undoes new file installs.
    public func install(commit: ([String]) throws -> Void) throws {
        let files = FileManager.default
        var installed: [URL] = []
        var backups: [(destination: URL, backup: URL)] = []
        var createdDirectory = false
        var keepStaging = false
        defer { if !keepStaging { discard() } }
        try Task.checkCancellation()
        do {
            try Self.checkDirectory(directory.deletingLastPathComponent())
            try Self.checkDirectory(directory)
            if try Self.attributes(directory) == nil {
                try files.createDirectory(at: directory, withIntermediateDirectories: false)
                createdDirectory = true
            }
            for name in names {
                let destination = directory.appendingPathComponent(name)
                let presentBytes = try Self.byteCount(destination)
                if let presentBytes, presentBytes > 0 { continue }
                guard staged.contains(name) else { throw Failure.localStorage }
                if presentBytes == 0 {
                    let backup = staging.appendingPathComponent(".empty-\(UUID().uuidString)")
                    try files.moveItem(at: destination, to: backup)
                    backups.append((destination, backup))
                    guard try Self.byteCount(backup) == 0 else { throw Failure.localStorage }
                }
                try files.moveItem(at: staging.appendingPathComponent(name), to: destination)
                installed.append(destination)
            }
            try commit(names)
        } catch {
            var cleanupFailed = false
            for url in installed {
                do { try files.removeItem(at: url) } catch { cleanupFailed = true }
            }
            for (destination, backup) in backups {
                do { try files.moveItem(at: backup, to: destination) }
                catch { keepStaging = true; cleanupFailed = true }
            }
            if createdDirectory, (try? files.contentsOfDirectory(atPath: directory.path).isEmpty) == true {
                do { try files.removeItem(at: directory) } catch { cleanupFailed = true }
            }
            throw cleanupFailed ? Failure.rollback : Failure.localStorage
        }
    }

    /// Used when the account or destination stops being current before install.
    public func discard() {
        try? FileManager.default.removeItem(at: staging)
    }

    private static func checkDirectory(_ url: URL) throws {
        if let attributes = try attributes(url), attributes[.type] as? FileAttributeType != .typeDirectory {
            throw Failure.localStorage
        }
    }

    private static func byteCount(_ url: URL) throws -> Int64? {
        guard let attributes = try attributes(url) else { return nil }
        guard attributes[.type] as? FileAttributeType == .typeRegular,
              let bytes = attributes[.size] as? NSNumber else { throw Failure.localStorage }
        return bytes.int64Value
    }

    private static func attributes(_ url: URL) throws -> [FileAttributeKey: Any]? {
        do { return try FileManager.default.attributesOfItem(atPath: url.path) }
        catch let error as CocoaError where error.code == .fileNoSuchFile || error.code == .fileReadNoSuchFile { return nil }
        catch { throw Failure.localStorage }
    }
}
