import ArcaVoiceCore
import Foundation
import Synchronization

/// Lets a model installed on this device read the saved audio while the cloud
/// can't. Before, the title and notes came from the captions made while
/// recording.
///
/// It only stands in: the recording still owes its cloud pass, and every retry
/// asks the cloud again. The device reads each recording once.
public final class CloudStandIn: Sendable {
    public enum Cloud: Equatable, Sendable {
        /// Ask it first, and step in when it fails.
        case ask
        /// Go first. On iOS an upload that can't get through waits for up to
        /// an hour instead of failing.
        case outOfReach(URLError.Code)
        /// It has said no for this month. Asking again only sends the audio again.
        case usedUp
    }

    public let cloud: Cloud
    private let device: any FinalTranscriber
    private let directory: URL
    private let log: (@Sendable (String) -> Void)?
    private let failure = Mutex<(any Error)?>(nil)

    /// Nil once this device has read the recording. A retry is for the cloud.
    /// - Parameter directory: the recording's own folder.
    public init?(device: any FinalTranscriber, cloud: Cloud, directory: URL,
                 log: (@Sendable (String) -> Void)? = nil) {
        guard !Self.hasRun(in: directory) else { return nil }
        self.device = device
        self.cloud = cloud
        self.directory = directory
        self.log = log
    }

    /// Why the cloud couldn't, when the words are this device's. Nil otherwise.
    public var cloudError: (any Error)? { failure.withLock { $0 } }

    // Beside the audio, like the choice of model, so it survives a relaunch.
    private static func marker(in directory: URL) -> URL {
        directory.appendingPathComponent(".on-device-pass")
    }

    /// Whether this device has read the recording and the cloud hasn't since.
    public static func hasRun(in directory: URL) -> Bool {
        FileManager.default.fileExists(atPath: marker(in: directory).path)
    }

    /// The words on file are this device's, and the cloud owes its own.
    public static func mark(in directory: URL) {
        try? Data().write(to: marker(in: directory))
    }

    /// To call when the cloud's own words have replaced the device's.
    public static func clear(in directory: URL) {
        try? FileManager.default.removeItem(at: marker(in: directory))
    }

    public func covering(_ transcriber: any FinalTranscriber) -> any FinalTranscriber {
        Pass(standIn: self, base: transcriber)
    }

    private struct Pass: FinalTranscriber {
        let standIn: CloudStandIn
        let base: any FinalTranscriber

        func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
            switch standIn.cloud {
            case .ask:
                do {
                    return try await base.transcribe(fileURL: fileURL, channel: channel, hints: hints)
                } catch {
                    if error is CancellationError || Task.isCancelled { throw CancellationError() }
                    guard let words = try await standIn.read(fileURL, channel, hints, instead: error) else { throw error }
                    return words
                }
            case .outOfReach(let code):
                if let words = try await standIn.read(fileURL, channel, hints, instead: URLError(code)) { return words }
                return try await base.transcribe(fileURL: fileURL, channel: channel, hints: hints)
            case .usedUp:
                let refusal = OpenAITranscriptionError.api(status: 402, message: "This month's minutes are used up.")
                guard let words = try await standIn.read(fileURL, channel, hints, instead: refusal) else { throw refusal }
                return words
            }
        }
    }

    /// The device's words. Nil when it heard none, or can't work now because
    /// the app isn't in front or the phone is hot or short of memory. What
    /// happens then is what happened before there was a stand-in.
    private func read(_ file: URL, _ channel: CaptureChannel, _ hints: TranscriptHints,
                      instead error: any Error) async throws -> Transcript? {
        // Marked first and unmarked if it couldn't, so a model that takes the
        // app down with it isn't tried again at every launch.
        Self.mark(in: directory)
        do {
            let transcript = try await device.transcribe(fileURL: file, channel: channel, hints: hints)
            try Task.checkCancellation()
            log?("transcribe: this device read \(transcript.segments.count) segment(s) instead of the cloud — \(error.localizedDescription)")
            guard !transcript.segments.isEmpty else { return nil }
            failure.withLock {
                $0 = error
                Self.mark(in: directory)
            }
            return transcript
        } catch let deviceError {
            // Another channel's words stand, and with them the mark.
            failure.withLock { if $0 == nil { Self.clear(in: directory) } }
            if deviceError is CancellationError || Task.isCancelled { throw CancellationError() }
            log?("transcribe: this device couldn't stand in for the cloud — \(deviceError)")
            return nil
        }
    }
}
