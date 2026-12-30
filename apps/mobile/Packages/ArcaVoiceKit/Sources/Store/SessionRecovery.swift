import Foundation

/// Pure decisions about which stored sessions need rescuing.
///
/// Split out of the app layer so the rules that decide whether a recording is
/// stranded are testable without SwiftData, a Keychain, or a running app — every
/// one of them exists because a session went permanently invisible in the field.
public enum SessionRecovery {
    /// Matches the stable leads of the stored silent-recording messages in both languages.
    /// The rest of the guidance has changed before, and old rows keep their original text.
    public static func isStoredSilentRecordingError(_ message: String) -> Bool {
        message.hasPrefix("녹음에 소리가 ") || message.hasPrefix("No sound reached this recording")
    }

    /// Whether the high-quality pass should be run (or re-run) for a session.
    ///
    /// The old rule matched only on the `processingError` text, which meant a
    /// session killed *during* the pass was unreachable forever: the app died
    /// before it could write down why, so the row sat in `.processing` with a nil
    /// error and no retry ever looked at it again. State, not the error string,
    /// is the reliable signal — the audio is still on disk either way.
    public static func needsFinalPass(state: SessionState,
                                      processingError: String?,
                                      hasAudio: Bool) -> Bool {
        guard hasAudio else { return false }
        if state == .processing || state == .failed { return true }
        guard let processingError else { return false }
        return processingError.contains("High-quality pass failed")
            || processingError.contains("고품질 패스")
    }

    /// A `.recording` row is only truthful while that recording is actually
    /// running in this process. Anything else is the residue of a kill and has to
    /// be moved into the processing queue, or it stays invisible forever.
    public static func isStrandedRecording(state: SessionState,
                                           directoryName: String,
                                           activeDirectoryName: String?) -> Bool {
        state == .recording && directoryName != activeDirectoryName
    }

    /// How much of a recording the live transcript has to reach before it can
    /// stand in for a failed final pass.
    public static let liveCoverageFloor = 0.6

    /// Whether the live on-device transcript already in the store covers enough
    /// of the recording to be used instead of decoding the file and running the
    /// same on-device model over it a second time.
    public static func liveTranscriptCovers(duration: TimeInterval,
                                            lastSegmentEnd: TimeInterval,
                                            hasText: Bool) -> Bool {
        guard hasText else { return false }
        // Unknown duration (a recovered session whose container has no moov box)
        // can't be measured against, so any text counts.
        guard duration > 1 else { return true }
        return lastSegmentEnd >= duration * liveCoverageFloor
    }

    /// Whether another automatic pass can make a recording any better.
    ///
    /// One that has notes was written up from its live transcript, and only the
    /// cloud can improve on that. While the cloud can't be used, a pass would
    /// end where the last one did.
    public static func isWorthRetrying(hasNotes: Bool, owesOnlyNotes: Bool,
                                       usesCloud: Bool, cloudIsUsable: Bool) -> Bool {
        !hasNotes || owesOnlyNotes || !usesCloud || cloudIsUsable
    }

    /// What tells silence from sound without decoding a file.
    public struct CapturedFile {
        public var bytes: Int
        /// The file's own length, not the recording's: ten minutes of speech
        /// from an hour on the clock would pass for silence.
        public var seconds: TimeInterval
        /// Its largest packet in bytes, nil if it can't be opened. Asked only
        /// when the size leaves a doubt.
        public var largestPacket: () -> Int?

        public init(bytes: Int, seconds: TimeInterval, largestPacket: @escaping () -> Int? = { nil }) {
            self.bytes = bytes
            self.seconds = seconds
            self.largestPacket = largestPacket
        }
    }

    /// Whether every file is exact digital zeros.
    ///
    /// AAC spends ~2–3 kbps on pure silence against the 32 kbps the writer
    /// targets per channel, so most files settle it by their size. One below
    /// 8 kbps can still hold some minutes of speech between long stretches of
    /// zeros. Then its largest packet tells: 4 bytes for zeros, about 300 as
    /// soon as there is any sound.
    public static func isDigitallySilent(_ files: [CapturedFile]) -> Bool {
        let captured = files.filter { $0.bytes > 0 }
        return !captured.isEmpty && captured.allSatisfy {
            $0.seconds > 2 && Double($0.bytes) * 8 / $0.seconds < 8_000 && ($0.largestPacket() ?? 0) <= 32
        }
    }

    /// Session directories sitting on disk with no row pointing at them —
    /// what a kill before the first save leaves behind.
    public static func orphanDirectories(onDisk: [String],
                                         known: some Sequence<String>) -> [String] {
        let index = Set(known)
        return onDisk.filter { !index.contains($0) }.sorted()
    }
}
