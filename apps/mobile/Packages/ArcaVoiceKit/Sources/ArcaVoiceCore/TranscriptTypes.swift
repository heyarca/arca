import Foundation

/// A streaming transcription result. `isVolatile` segments may still change;
/// finalized segments replace them. The UI animates volatile → finalized.
public struct LiveSegment: Sendable, Identifiable {
    public let id: UUID
    public let channel: CaptureChannel
    public var text: String
    public var start: TimeInterval
    public var end: TimeInterval
    public var isVolatile: Bool
    /// The recognizer's own 0–1 confidence, when it reports one. Used to pick
    /// the spoken language when two are tried at once.
    public var confidence: Double?

    public init(id: UUID = UUID(), channel: CaptureChannel, text: String,
                start: TimeInterval, end: TimeInterval, isVolatile: Bool,
                confidence: Double? = nil) {
        self.id = id
        self.confidence = confidence
        self.channel = channel
        self.text = text
        self.start = start
        self.end = end
        self.isVolatile = isVolatile
    }
}

/// A finished, high-quality transcript for one audio file (one channel).
public struct Transcript: Sendable {
    public struct Segment: Sendable, Codable, Equatable {
        public var text: String
        public var start: TimeInterval
        public var end: TimeInterval
        public var confidence: Double?
        /// Diarization label local to this transcript (e.g. "S1"), if the engine provided one.
        public var speakerLabel: String?
        /// When each word was said, if the engine told. A correction may have
        /// changed `text` since: read them through `SpokenWord.fit`.
        public var words: [SpokenWord]

        public init(text: String, start: TimeInterval, end: TimeInterval,
                    confidence: Double? = nil, speakerLabel: String? = nil, words: [SpokenWord] = []) {
            self.text = text
            self.start = start
            self.end = end
            self.confidence = confidence
            self.speakerLabel = speakerLabel
            self.words = words
        }
    }

    public var channel: CaptureChannel
    public var segments: [Segment]
    public var languageCode: String?
    /// How many of its words the engine itself wasn't sure of, 0 to 1. Nil when
    /// it doesn't say.
    public var doubt: Double?
    /// The stretches that were hard to hear, as another engine heard them.
    public var secondHearings: [SecondHearing]

    public init(channel: CaptureChannel, segments: [Segment], languageCode: String? = nil,
                doubt: Double? = nil, secondHearings: [SecondHearing] = []) {
        self.channel = channel
        self.segments = segments
        self.languageCode = languageCode
        self.doubt = doubt
        self.secondHearings = secondHearings
    }
}

/// One stretch of a recording in the words of a second engine.
public struct SecondHearing: Sendable, Codable, Equatable {
    public var start: TimeInterval
    public var end: TimeInterval
    /// In recording time.
    public var segments: [Transcript.Segment]

    public init(start: TimeInterval, end: TimeInterval, segments: [Transcript.Segment]) {
        self.start = start
        self.end = end
        self.segments = segments
    }
}

/// Context passed to the final-pass engine to boost accuracy.
public struct TranscriptHints: Sendable, Codable, Equatable {
    /// Vocabulary likely to appear: attendee names, product terms, company jargon.
    public var vocabulary: [String]
    public var languageCodes: [String]
    /// The user's memory glossary (people, organizations, products). Spelling
    /// help for the recognizer and the correction pass — unlike `vocabulary`,
    /// never treated as the people in the room.
    public var keyterms: [String]

    public init(vocabulary: [String] = [], languageCodes: [String] = ["ko", "en"],
                keyterms: [String] = []) {
        self.vocabulary = vocabulary
        self.languageCodes = languageCodes
        self.keyterms = keyterms
    }
}
