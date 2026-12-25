import Foundation

/// One line of a conversation with the voice it was given by its sound.
public struct VoicedLine: Sendable, Equatable {
    public var voice: String
    public var start: TimeInterval
    public var end: TimeInterval
    public var text: String
    /// How much the line sounds like each voice of the recording, itself left
    /// out. Empty where there was too little to compare.
    public var likeness: [String: Float]
    /// What the recognizer called whoever said it, as "part/name": it names
    /// people anew in every part. Nil where it gave no name.
    public var secondLabel: String?

    public init(voice: String, start: TimeInterval, end: TimeInterval, text: String, likeness: [String: Float] = [:],
                secondLabel: String? = nil) {
        self.voice = voice
        self.start = start
        self.end = end
        self.text = text
        self.likeness = likeness
        self.secondLabel = secondLabel
    }
}

public struct SpeakerReading: Sendable, Equatable {
    /// One voice per line, in line order.
    public var voices: [String]
    /// What the talk shows the people behind the voices are called.
    public var names: [String: String]
    /// Voices that turned out to be somebody who has another one, and which.
    public var joined: [String: String]

    public init(voices: [String], names: [String: String] = [:], joined: [String: String] = [:]) {
        self.voices = voices
        self.names = names
        self.joined = joined
    }
}

/// Reads a whole conversation and corrects the voices its sound got wrong:
/// short answers, people talking at once, two people who sound alike.
public protocol SpeakerReader: Sendable {
    func read(_ lines: [VoicedLine], participants: [String]) async throws -> SpeakerReading
}
