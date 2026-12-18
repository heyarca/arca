import Foundation
import ArcaVoiceKit

/// The owner's enrolled voice print, so "Me" goes to their voice alone.
///
/// Stored per account in the defaults, not the relay: it is a fingerprint of
/// the user's voice and never leaves the device.
enum OwnerVoice {
    private static let printKey = "ownerVoicePrint"
    private static let secondsKey = "ownerVoiceSeconds"
    /// Enough speech for a stable print; shorter samples are refused.
    static let minimumSeconds: TimeInterval = 10

    static var print: [Float]? {
        guard let data = UserDefaults.standard.data(forKey: AccountDefaults.key(printKey)),
              let vector = try? JSONDecoder().decode([Float].self, from: data), !vector.isEmpty
        else { return nil }
        return vector
    }

    static var enrolledSeconds: TimeInterval {
        UserDefaults.standard.double(forKey: AccountDefaults.key(secondsKey))
    }

    static var isEnrolled: Bool { print != nil }

    static func save(_ vector: [Float], seconds: TimeInterval) {
        guard let data = try? JSONEncoder().encode(vector) else { return }
        UserDefaults.standard.set(data, forKey: AccountDefaults.key(printKey))
        UserDefaults.standard.set(seconds, forKey: AccountDefaults.key(secondsKey))
    }

    static func clear() {
        UserDefaults.standard.removeObject(forKey: AccountDefaults.key(printKey))
        UserDefaults.standard.removeObject(forKey: AccountDefaults.key(secondsKey))
    }

    /// Enrolls from a dedicated sample (the 30-second reading).
    static func enroll(sample url: URL, duration: TimeInterval) async throws {
        guard duration >= minimumSeconds, let diarizer = EngineFactory.voiceDiarizer else {
            throw VoicePrintError.noSpeech
        }
        let vector = try await diarizer.voicePrint(fileURL: url, spans: [0..<duration])
        save(vector, seconds: duration)
    }

    /// Enrolls from past recordings: mic lines the user can only have said
    /// themselves — a mic channel with one voice on it while the system
    /// channel carried the other side (a call with headphones or alone).
    /// Returns the seconds of speech collected.
    @MainActor
    static func enrollFromPastRecordings(_ sessions: [RecordingSession]) async throws -> TimeInterval {
        guard let diarizer = EngineFactory.voiceDiarizer else { throw VoicePrintError.noSpeech }
        var vectors: [[Float]] = []
        var weights: [Double] = []
        var total: TimeInterval = 0
        for session in sessions.sorted(by: { $0.createdAt > $1.createdAt }) where total < 60 {
            guard let mic = session.audioAssets.first(where: { $0.channel == .microphone }) else { continue }
            let url = SessionPaths.resolve(relativePath: mic.relativePath)
            guard FileManager.default.fileExists(atPath: url.path) else { continue }
            let spans = ownerSpans(session)
            guard spans.reduce(0, { $0 + $1.upperBound - $1.lowerBound }) >= 5 else { continue }
            // Only a mic channel with a single voice is certainly the owner.
            guard let split = try? await diarizer.diarize(fileURL: url),
                  Set(split.segments.map(\.voice)).count == 1 else { continue }
            guard let vector = try? await diarizer.voicePrint(fileURL: url, spans: spans) else { continue }
            let seconds = spans.reduce(0) { $0 + $1.upperBound - $1.lowerBound }
            vectors.append(vector)
            weights.append(seconds)
            total += seconds
        }
        guard total >= minimumSeconds else { throw VoicePrintError.noSpeech }
        save(VoicePrint.weightedMean(vectors, weights: weights), seconds: total)
        return total
    }

    /// Mic lines of a call recording, which on a call are the owner's.
    @MainActor
    private static func ownerSpans(_ session: RecordingSession) -> [Range<TimeInterval>] {
        let hasRemote = session.segments.contains { $0.channelRaw == CaptureChannel.systemAudio.rawValue }
        guard hasRemote else { return [] }
        return session.segments
            .filter { $0.channelRaw == CaptureChannel.microphone.rawValue && $0.end - $0.start >= 1.5 }
            .prefix(40)
            .map { $0.start..<$0.end }
    }
}
