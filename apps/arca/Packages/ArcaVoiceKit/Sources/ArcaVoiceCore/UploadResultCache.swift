import CryptoKit
import Foundation

/// Durable copies of transcription responses, one per uploaded chunk.
///
/// A final pass used to be all-or-nothing and in memory: seven five-minute
/// chunks uploaded, transcribed, corrected, and only then saved. A phone that
/// went into a pocket (suspended, then killed) lost every finished chunk, and
/// the next attempt started again from chunk 0. One tester's phone sent the
/// same chunks to ARCA Cloud up to 19 times over five days, every one answered
/// 200, and none of those meetings ever got a transcript.
///
/// Keyed by what was asked (engine, model, language, and the chunk's sample
/// fingerprint), so a retry, or a pass started after a relaunch, picks up
/// exactly where the last one got to. `BackgroundUploader` also writes here
/// when an upload finishes after the pass that asked for it is gone, so work
/// `nsurlsessiond` completed while ARCA was killed is kept rather than dropped.
public enum UploadResultCache {
    /// Old entries go; a week covers any realistic retry window.
    static let maxAge: TimeInterval = 7 * 86_400

    static var directory: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return base.appendingPathComponent("ArcaUploadCache", isDirectory: true)
    }

    /// Overridable so tests never touch the real cache.
    nonisolated(unsafe) public static var directoryOverride: URL?

    private static var root: URL { directoryOverride ?? directory }

    static func fileURL(for key: String) -> URL {
        let digest = SHA256.hash(data: Data(key.utf8)).map { String(format: "%02x", $0) }.joined()
        return root.appendingPathComponent(digest + ".json")
    }

    public static func load(_ key: String) -> Data? {
        let url = fileURL(for: key)
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: url.path),
              let modified = attributes[.modificationDate] as? Date,
              Date.now.timeIntervalSince(modified) < maxAge else { return nil }
        return try? Data(contentsOf: url)
    }

    public static func store(_ data: Data, for key: String) {
        guard !data.isEmpty else { return }
        do {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            #if os(iOS)
            // A background relaunch can land while the phone is still locked.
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

    public static func remove(_ key: String) {
        try? FileManager.default.removeItem(at: fileURL(for: key))
    }

    /// At most once per process: a directory listing per stored chunk would be
    /// wasted work on a two-hour meeting.
    nonisolated(unsafe) private static var pruned = false

    private static func pruneIfDue() {
        guard !pruned else { return }
        pruned = true
        let files = (try? FileManager.default.contentsOfDirectory(
            at: root, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        for file in files {
            let modified = (try? file.resourceValues(forKeys: [.contentModificationDateKey]))?
                .contentModificationDate ?? .distantPast
            if Date.now.timeIntervalSince(modified) > maxAge {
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

    public static func report(file: URL, done: Int, total: Int) {
        sink?(file, done, total)
    }
}
