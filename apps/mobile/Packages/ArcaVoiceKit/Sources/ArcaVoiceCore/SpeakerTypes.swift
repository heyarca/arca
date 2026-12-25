import Foundation

/// One speaker-attributed span after diarization + channel merge.
public struct SpeakerTurn: Sendable {
    public var speakerKey: String
    public var text: String
    public var start: TimeInterval
    public var end: TimeInterval
    public var channel: CaptureChannel
    /// The engine's acoustic speaker id ("2/speaker_0" — chunk 2's first
    /// voice), when it diarized. Survives the merge, which files every mic
    /// line under the owner, so attribution can still tell voices apart.
    public var voice: String?
    /// The words of `text` one by one, when their times are known. A line two
    /// people share is split between them by these.
    public var words: [SpokenWord]

    public init(speakerKey: String, text: String, start: TimeInterval,
                end: TimeInterval, channel: CaptureChannel, voice: String? = nil, words: [SpokenWord] = []) {
        self.speakerKey = speakerKey
        self.text = text
        self.start = start
        self.end = end
        self.channel = channel
        self.voice = voice
        self.words = words
    }
}

/// A voice-print vector for cross-meeting speaker identification.
public struct SpeakerEmbedding: Sendable, Codable {
    public var vector: [Float]
    public var sourceDuration: TimeInterval

    public init(vector: [Float], sourceDuration: TimeInterval) {
        self.vector = vector
        self.sourceDuration = sourceDuration
    }
}

public struct KnownSpeaker: Sendable, Identifiable {
    public var id: UUID
    public var name: String
    public var embeddings: [SpeakerEmbedding]

    public init(id: UUID = UUID(), name: String, embeddings: [SpeakerEmbedding] = []) {
        self.id = id
        self.name = name
        self.embeddings = embeddings
    }
}

public struct SpeakerMatch: Sendable {
    public var speakerID: UUID
    public var similarity: Double

    public init(speakerID: UUID, similarity: Double) {
        self.speakerID = speakerID
        self.similarity = similarity
    }
}

/// Final merged product: every turn attributed, ordered by time.
public struct AttributedTranscript: Sendable {
    public var turns: [SpeakerTurn]
    /// speakerKey → display name (resolved via voice-print or user edit).
    public var speakerNames: [String: String]
    /// The day it was said. "By Friday" counts from there, however late the
    /// notes are written.
    public var recordedAt: Date?

    public init(turns: [SpeakerTurn], speakerNames: [String: String] = [:], recordedAt: Date? = nil) {
        self.turns = turns
        self.speakerNames = speakerNames
        self.recordedAt = recordedAt
    }
}
