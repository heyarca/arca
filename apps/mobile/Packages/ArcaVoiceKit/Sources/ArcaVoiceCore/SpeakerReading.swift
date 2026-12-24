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

    public init(voice: String, start: TimeInterval, end: TimeInterval, text: String, likeness: [String: Float] = [:]) {
        self.voice = voice
        self.start = start
        self.end = end
        self.text = text
        self.likeness = likeness
    }
}

public struct SpeakerReading: Sendable, Equatable {
    /// One voice per line, in line order.
    public var voices: [String]
    /// What the talk shows the people behind the voices are called.
    public var names: [String: String]

    public init(voices: [String], names: [String: String] = [:]) {
        self.voices = voices
        self.names = names
    }
}

/// Reads a whole conversation and corrects the voices its sound got wrong:
/// short answers, people talking at once, two people who sound alike.
public protocol SpeakerReader: Sendable {
    func read(_ lines: [VoicedLine], participants: [String]) async throws -> SpeakerReading
}
