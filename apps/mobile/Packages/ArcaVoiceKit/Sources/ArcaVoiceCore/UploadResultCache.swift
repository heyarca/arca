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
    /// Longer than a month: a recording that ran into the monthly limit half
    /// way through goes on where it stopped when the minutes come back.
    static let maxAge: TimeInterval = 35 * 86_400
    /// For an answer that doesn't say which recording it belongs to, and so
    /// can't go with it.
    static let maxAgeWithoutRecording: TimeInterval = 7 * 86_400

    public struct Key: Equatable, Sendable {
        private static let version = "v2"
        private let account: String
        private let request: String
        /// The recording the words belong to, so they can go when it does.
        /// Nil for answers from before this was kept.
        fileprivate let recording: String?

        public init(accountId: String, requestIdentity: Data, recording: String? = nil) {
            account = Self.digest(Data("arca-upload-account:\(accountId)".utf8))
            request = Self.digest(requestIdentity)
            self.recording = recording.map(Self.recordingDigest)
        }

        init?(taskDescription: String?) {
            guard let taskDescription else { return nil }
            let parts = taskDescription.split(separator: ":", omittingEmptySubsequences: false)
            guard (3...4).contains(parts.count), parts[0] == Self.version,
                  parts.dropFirst().allSatisfy(Self.isDigest) else { return nil }
            account = String(parts[1])
            request = String(parts[2])
            recording = parts.count == 4 ? String(parts[3]) : nil
        }

        var taskDescription: String { ([Self.version] + digests).joined(separator: ":") }
        fileprivate var fileName: String { digests.joined(separator: "-") + ".json" }
        /// Every copy of the same answer: kept for another recording of the same
        /// sound, or before the recording was part of the name.
        fileprivate var anyFileName: String { "\(account)-\(request)" }
        private var digests: [String] { [account, request] + (recording.map { [$0] } ?? []) }

        fileprivate static func recordingDigest(_ name: String) -> String {
            digest(Data("arca-upload-recording:\(name)".utf8))
        }

        func belongs(to name: String) -> Bool { recording == Self.recordingDigest(name) }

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
    /// Recordings deleted since launch. The answer to an upload that was under
    /// way comes after that, and belongs to nobody.
    private let deleted = Mutex<Set<String>>([])

    init(directory: URL) {
        // Never look in the unscoped cache. A hit there has no proven owner.
        root = directory.appendingPathComponent("v2", isDirectory: true)
    }

    func fileURL(for key: Key) -> URL { root.appendingPathComponent(key.fileName) }

    public func load(_ key: Key) -> Data? {
        load(key.fileName) ?? names { $0.hasPrefix(key.anyFileName) }.lazy.compactMap(load).first
    }

    private func names(where matches: (String) -> Bool) -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? []).filter(matches)
    }

    private func load(_ fileName: String) -> Data? {
        let url = root.appendingPathComponent(fileName)
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: url.path),
              let modified = attributes[.modificationDate] as? Date,
              Date.now.timeIntervalSince(modified) < Self.maxAge(of: fileName) else { return nil }
        return try? Data(contentsOf: url)
    }

    private static func maxAge(of fileName: String) -> TimeInterval {
        fileName.split(separator: "-").count == 3 ? maxAge : maxAgeWithoutRecording
    }

    public func store(_ data: Data, for key: Key) {
        guard !data.isEmpty else { return }
        #if os(iOS)
        let options: Data.WritingOptions = [.atomic, .completeFileProtectionUntilFirstUserAuthentication]
        #else
        let options: Data.WritingOptions = [.atomic]
        #endif
        // Under the lock, so the recording can't be deleted in the middle.
        let stored = deleted.withLock { deleted in
            if let recording = key.recording, deleted.contains(recording) { return false }
            try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            return (try? data.write(to: fileURL(for: key), options: options)) != nil
        }
        if stored { pruneIfDue() }
    }

    func storeRecoveredResponse(_ data: Data, taskDescription: String?, response: URLResponse?, error: Error?) {
        guard error == nil, let key = Key(taskDescription: taskDescription),
              let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else { return }
        store(data, for: key)
    }

    public func remove(_ key: Key) {
        remove(names { $0.hasPrefix(key.anyFileName) })
    }

    /// Drops every answer that belongs to a recording whose pass is finished.
    /// - Parameter recording: the name of its folder.
    public func removeAll(recording: String) {
        let ending = "-\(Key.recordingDigest(recording)).json"
        remove(names { $0.hasSuffix(ending) })
    }

    /// The same for a recording that is being deleted. Answers that are still
    /// on their way to it are not kept either.
    public func forget(recording: String) {
        deleted.withLock { _ = $0.insert(Key.recordingDigest(recording)) }
        removeAll(recording: recording)
    }

    private func remove(_ names: [String]) {
        for name in names { try? FileManager.default.removeItem(at: root.appendingPathComponent(name)) }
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
            if Date.now.timeIntervalSince(modified) > Self.maxAge(of: file.lastPathComponent) {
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
    /// What the server said to a chunk.
    public enum Answer: Equatable, Sendable {
        /// A chunk's words. They are kept, so the next attempt starts further along.
        case words
        /// The month's minutes are used up. `asked` is when the chunk was sent.
        case monthlyLimit(asked: Date)
    }

    private static let progressObserver = Mutex<(@Sendable (URL, Int, Int) -> Void)?>(nil)
    private static let heardObserver = Mutex<(@Sendable (URL, Double) -> Void)?>(nil)
    private static let answerObserver = Mutex<(@Sendable (URL, Answer) -> Void)?>(nil)
    /// `(audio file, chunks done, chunks total)`, from any thread.
    public static var sink: (@Sendable (URL, Int, Int) -> Void)? {
        get { progressObserver.withLock { $0 } }
        set { progressObserver.withLock { $0 = newValue } }
    }
    /// `(audio file, part of it listened to on this device)`, from any thread.
    public static var listening: (@Sendable (URL, Double) -> Void)? {
        get { heardObserver.withLock { $0 } }
        set { heardObserver.withLock { $0 = newValue } }
    }
    /// `(audio file, answer)`, from any thread. Only what the server said just
    /// now: `sink` counts chunks from the cache as done, too.
    public static var answers: (@Sendable (URL, Answer) -> Void)? {
        get { answerObserver.withLock { $0 } }
        set { answerObserver.withLock { $0 = newValue } }
    }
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

    /// How much of the recording this device has listened to, 0 to 1. Also a
    /// sign of life.
    public static func heard(_ part: Double) {
        alive()
        if let recording { listening?(recording, min(1, max(0, part))) }
    }

    public static func answered(_ answer: Answer) {
        if let recording { answers?(recording, answer) }
    }
}
