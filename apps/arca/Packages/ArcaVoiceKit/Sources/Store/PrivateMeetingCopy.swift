import Foundation
import Synchronization

/// A device transfer installs one read-only copy beside the local session. It
/// never mutates the session, its audio asset list, or its editable notes.
public final class PrivateMeetingCopy {
    public enum Kind: String, CaseIterable, Sendable { case audioSync, draftSync }
    public enum Format: String, Codable, Sendable { case wav, mic = "mic.caf", system = "system.caf", txt }
    public struct Asset: Codable, Sendable {
        public let format: Format
        public let size: Int

        public init(format: Format, size: Int) {
            self.format = format
            self.size = size
        }
    }
    public struct Installed: Sendable {
        public let revision: String
        public let assets: [Asset]
        public let directory: URL

        public func file(_ index: Int) -> URL {
            PrivateMeetingCopy.file(directory, index, assets[index].format)
        }
    }
    private struct Manifest: Codable {
        let revision: String
        let assets: [Asset]
    }
    public enum CopyError: Error { case invalid, occupied }
    public static let chunkBytes = 96 * 1024
    private static let audioLimit = 256 * 1024 * 1024
    private static let draftLimit = 512 * 1024
    private static let fileLimit = 24
    private static let manifestFile = "manifest.json"
    public static let rootName = ".private-meeting-copies"
    private static let stagingPrefix = ".pending-"
    private static let liveStaging = Mutex<Set<String>>([])

    private let staging: URL
    private let destination: URL
    private let manifest: Manifest
    private var nextFile = 0
    private var offset = 0

    public static func valid(revision: String, kind: Kind, assets: [Asset]) -> Bool {
        guard revision.utf8.count == 64,
              revision.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }),
              !assets.isEmpty, assets.count <= fileLimit else { return false }
        switch kind {
        case .draftSync:
            return assets.count == 1 && assets[0].format == .txt && (1...draftLimit).contains(assets[0].size)
        case .audioSync:
            return assets.allSatisfy { (1...audioLimit).contains($0.size) && $0.format != .txt }
                && assets.reduce(0) { $0 + $1.size } <= audioLimit
        }
    }

    public init(root: URL, kind: Kind, revision: String, assets: [Asset]) throws {
        guard Self.valid(revision: revision, kind: kind, assets: assets) else { throw CopyError.invalid }
        let files = FileManager.default
        let root = root.standardizedFileURL
        try files.createDirectory(at: root, withIntermediateDirectories: true, attributes: Self.protection)
        guard try Self.isDirectory(root) else { throw CopyError.invalid }
        destination = root.appendingPathComponent(kind.rawValue, isDirectory: true)
        guard !files.fileExists(atPath: destination.path) else { throw CopyError.occupied }
        staging = try Self.liveStaging.withLock { live in
            try Self.reapAbandoned(in: root, keeping: live)
            var pending = root.appendingPathComponent(Self.stagingPrefix + UUID().uuidString, isDirectory: true)
            try files.createDirectory(at: pending, withIntermediateDirectories: false, attributes: Self.protection)
            do {
                var values = URLResourceValues()
                values.isExcludedFromBackup = true
                try pending.setResourceValues(values)
            } catch {
                try? files.removeItem(at: pending)
                throw error
            }
            live.insert(pending.path)
            return pending
        }
        manifest = Manifest(revision: revision, assets: assets)
    }

    deinit {
        Self.liveStaging.withLock { live in
            try? FileManager.default.removeItem(at: staging)
            live.remove(staging.path)
        }
    }

    /// Clean process-terminated staging even when its offer is no longer listed.
    public static func reapAbandoned(inSessionsAt sessions: URL) throws {
        let files = FileManager.default
        let sessions = sessions.standardizedFileURL
        guard files.fileExists(atPath: sessions.path) else { return }
        guard try isDirectory(sessions) else { throw CopyError.invalid }
        try liveStaging.withLock { live in
            for session in try files.contentsOfDirectory(at: sessions, includingPropertiesForKeys: nil) {
                guard UUID(uuidString: session.lastPathComponent) != nil, try isDirectory(session) else { continue }
                try reapAbandoned(in: session.appendingPathComponent(rootName, isDirectory: true), keeping: live)
            }
        }
    }

    private static func reapAbandoned(in root: URL, keeping live: Set<String>) throws {
        let files = FileManager.default
        guard files.fileExists(atPath: root.path), try isDirectory(root) else { return }
        for candidate in try files.contentsOfDirectory(at: root, includingPropertiesForKeys: nil) {
            let name = candidate.lastPathComponent
            guard name.hasPrefix(stagingPrefix), UUID(uuidString: String(name.dropFirst(stagingPrefix.count))) != nil,
                  !live.contains(candidate.standardizedFileURL.path), try isDirectory(candidate) else { continue }
            try files.removeItem(at: candidate)
        }
    }

    private static func isDirectory(_ url: URL) throws -> Bool {
        let values = try url.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
        return values.isDirectory == true && values.isSymbolicLink == false
    }

    public func append(_ bytes: Data, file index: Int, offset requested: Int) throws {
        guard index == nextFile, index < manifest.assets.count, requested == offset else { throw CopyError.invalid }
        let asset = manifest.assets[index]
        guard bytes.count == min(Self.chunkBytes, asset.size - offset) else { throw CopyError.invalid }
        let target = Self.file(staging, index, asset.format)
        if offset == 0 && !FileManager.default.createFile(atPath: target.path, contents: nil, attributes: Self.protection) {
            throw CopyError.invalid
        }
        let writer = try FileHandle(forWritingTo: target)
        defer { try? writer.close() }
        try writer.seek(toOffset: UInt64(offset))
        try writer.write(contentsOf: bytes)
        offset += bytes.count
        if offset == asset.size {
            try writer.synchronize()
            nextFile += 1
            offset = 0
        }
    }

    public func install() throws {
        guard nextFile == manifest.assets.count else { throw CopyError.invalid }
        let manifestURL = staging.appendingPathComponent(Self.manifestFile)
        guard FileManager.default.createFile(atPath: manifestURL.path, contents: try JSONEncoder().encode(manifest), attributes: Self.protection) else {
            throw CopyError.invalid
        }
        // Same-filesystem move. Foundation fails if an existing destination
        // contains the user's earlier copy; it is never replaced in place.
        try FileManager.default.moveItem(at: staging, to: destination)
    }

    public static func installed(root: URL, kind: Kind) -> Installed? {
        let dir = root.appendingPathComponent(kind.rawValue, isDirectory: true)
        guard (try? isDirectory(root)) == true, (try? isDirectory(dir)) == true,
              let raw = try? Data(contentsOf: dir.appendingPathComponent(manifestFile)), raw.count <= 4096,
              let manifest = try? JSONDecoder().decode(Manifest.self, from: raw),
              valid(revision: manifest.revision, kind: kind, assets: manifest.assets) else { return nil }
        for (index, asset) in manifest.assets.enumerated() {
            guard let values = try? file(dir, index, asset.format).resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey]),
                  values.isRegularFile == true, values.isSymbolicLink == false, values.fileSize == asset.size else { return nil }
        }
        return Installed(revision: manifest.revision, assets: manifest.assets, directory: dir)
    }

    private static func file(_ dir: URL, _ index: Int, _ format: Format) -> URL {
        dir.appendingPathComponent("\(index).\(format.rawValue)")
    }

    private static var protection: [FileAttributeKey: Any] {
        #if os(iOS)
        [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
        #else
        [:]
        #endif
    }
}
