import CryptoKit
import Foundation
import Synchronization

/// Durable copies of transcription responses, one per uploaded chunk.
///
/// A final pass used to be all-or-nothing and in memory: seven five-minute
/// chunks uploaded, transcribed, corrected, and only then saved. A phone that
/// went into a pocket (suspended, then killed) lost every finished chunk, and
/// the next attempt started again from chunk 0. One tester's phone sent the
/// same chunks to ARCA Cloud up to 19 times over five days, every one answered
/// 200, and none of those meetings ever got a transcript.
///
/// Scope and request are fixed before dispatch and contain only digests.
/// An iOS background completion can store a result for the original account
/// even when that account is no longer active.
public final class UploadResultCache: Sendable {
    static let maxAge: TimeInterval = 7 * 86_400

    public struct Key: Equatable, Sendable {
        private static let version = "v2"
        private let account: String
        private let request: String

        public init(accountId: String, requestIdentity: Data) {
            account = Self.digest(Data("arca-upload-account:\(accountId)".utf8))
            request = Self.digest(requestIdentity)
        }

        init?(taskDescription: String?) {
            guard let taskDescription else { return nil }
            let parts = taskDescription.split(separator: ":", omittingEmptySubsequences: false)
            guard parts.count == 3, parts[0] == Self.version,
                  Self.isDigest(parts[1]), Self.isDigest(parts[2]) else { return nil }
            account = String(parts[1])
            request = String(parts[2])
        }

        var taskDescription: String { "\(Self.version):\(account):\(request)" }
        fileprivate var fileName: String { "\(account)-\(request).json" }

        private static func digest(_ data: Data) -> String {
            SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
        }

        private static func isDigest(_ text: Substring) -> Bool {
            text.utf8.count == 64 && text.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
        }
    }

    public static let shared = UploadResultCache(directory: FileManager.default
        .urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("ArcaUploadCache", isDirectory: true))

    private let root: URL
    private let pruned = Mutex(false)

    init(directory: URL) {
        // Never look in the unscoped cache. A hit there has no proven owner.
        root = directory.appendingPathComponent("v2", isDirectory: true)
    }

    func fileURL(for key: Key) -> URL { root.appendingPathComponent(key.fileName) }

    public func load(_ key: Key) -> Data? {
        let url = fileURL(for: key)
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: url.path),
              let modified = attributes[.modificationDate] as? Date,
              Date.now.timeIntervalSince(modified) < Self.maxAge else { return nil }
        return try? Data(contentsOf: url)
    }

    public func store(_ data: Data, for key: Key) {
        guard !data.isEmpty else { return }
        do {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            #if os(iOS)
            let options: Data.WritingOptions = [.atomic, .completeFileProtectionUntilFirstUserAuthentication]
            #else
            let options: Data.WritingOptions = [.atomic]
            #endif
            try data.write(to: fileURL(for: key), options: options)
        } catch {
            return
        }
        pruneIfDue()
    }

    func storeRecoveredResponse(_ data: Data, taskDescription: String?, response: URLResponse?, error: Error?) {
        guard error == nil, let key = Key(taskDescription: taskDescription),
              let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
        store(data, for: key)
    }

    public func remove(_ key: Key) {
        try? FileManager.default.removeItem(at: fileURL(for: key))
    }

    private func pruneIfDue() {
        let shouldPrune = pruned.withLock { didPrune in
            guard !didPrune else { return false }
            didPrune = true
            return true
        }
        guard shouldPrune else { return }
        let files = (try? FileManager.default.contentsOfDirectory(
            at: root, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        for file in files {
            let modified = (try? file.resourceValues(forKeys: [.contentModificationDateKey]))?
                .contentModificationDate ?? .distantPast
            if Date.now.timeIntervalSince(modified) > Self.maxAge {
                try? FileManager.default.removeItem(at: file)
            }
        }
    }
}

/// Chunk progress of a running transcription, for the "받아 적는 중 (3/7)" line.
///
/// A sink rather than a parameter because the transcriber sits several
/// wrappers deep (fallback, correction) and none of them should have to know.
public enum TranscriptionProgress {
    /// `(audio file, chunks done, chunks total)`, from any thread.
    nonisolated(unsafe) public static var sink: (@Sendable (URL, Int, Int) -> Void)?
    /// The recording being transcribed, for the stages that only see a piece
    /// of it: a chunk's file, or the text.
    @TaskLocal public static var recording: URL?

    public static func report(file: URL, done: Int, total: Int) {
        sink?(file, done, total)
    }

    /// "Still working", from a stage with nothing to count. Without it a slow
    /// stage looks the same as one that hangs.
    public static func alive() {
        if let recording { sink?(recording, 0, 0) }
    }
}
