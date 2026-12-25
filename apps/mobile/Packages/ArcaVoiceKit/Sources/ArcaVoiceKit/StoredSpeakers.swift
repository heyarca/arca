import Foundation
import ArcaVoiceCore
import Diarize
import Intelligence
import Store

/// Works out who said what in a transcript that is already stored: because the
/// app went away before the final pass got that far, or because the user asks.
///
/// Both ways take minutes, and the rows can be read and edited in the meantime.
/// So nothing is written over rows that changed since the work began.
@MainActor
public enum StoredSpeakers {
    public struct Split: Equatable, Sendable {
        public var droppedCopies: Int
        public var micVoices: Int
        public var ownerMatched: Bool
        /// Why the conversation wasn't read for wrong voices, if it wasn't.
        public var readingError: String?
    }

    public enum SplitError: Error, Equatable {
        case voices(String)
        /// Somebody renamed a speaker, or another pass wrote its transcript.
        case changedMeanwhile
    }

    /// Whether nobody has put a name on any of these rows: no pass, no user,
    /// no other device. A final pass stores its words like this first.
    /// - Parameter given: names that don't count, because they are put back.
    public static func areUnnamed(_ rows: [StoredSegment], apartFrom given: [GivenName] = []) -> Bool {
        let names = Set(given.map(\.name))
        return !rows.isEmpty && rows.allSatisfy {
            isUnnamed($0) || $0.relaySpeakerName == nil && names.contains($0.speakerKey ?? "")
        }
    }

    static func isUnnamed(_ row: StoredSegment) -> Bool { row.speakerKey == nil && row.relaySpeakerName == nil }

    /// What a row says when only its channel is known.
    static let channelLabels: Set<String> = ["owner", "Me", "Other"]

    /// Splits the microphone by voice, and drops lines both channels heard.
    /// - Parameter oneVoiceIsOwner: what a single voice on the microphone
    ///   means. The owner, when the user asked for the voices. Nothing yet,
    ///   when the conversation can still tell more.
    /// - Parameter given: the names somebody typed, also while this runs. They
    ///   are put back on the new voices.
    public static func splitVoices(of record: RecordingSession, micFile: URL, ownerName: String,
                                   with pass: MeetingSpeakerPass, oneVoiceIsOwner: Bool,
                                   given: () -> [GivenName] = { [] }) async throws -> Split {
        let stored = SessionResummarizer.orderedSegments(record)
        let before = stored.map { Row($0) }
        let result = await pass.run(sentences(of: stored), micFile: micFile, ownerName: ownerName,
                                    participants: record.participants.map(\.name))
        try Task.checkCancellation()
        if let error = result.diarizationError { throw SplitError.voices(error) }
        let names = given()
        guard unchanged(record, since: before, apartFrom: names) else { throw SplitError.changedMeanwhile }
        let oneVoice = oneVoiceIsOwner ? ownerName : ""
        replaceRows(of: record, with: result.kept.map { turn in
            var turn = turn
            if turn.channel == .microphone, result.micVoices < 2 { turn.speakerKey = oneVoice }
            return turn
        })
        give(names, to: record)
        return Split(droppedCopies: result.droppedCopies, micVoices: result.micVoices,
                     ownerMatched: result.ownerMatched, readingError: result.readingError)
    }

    /// Works out the speakers from the conversation, for rows nobody has named.
    /// Returns whether it did.
    @discardableResult
    public static func attribute(_ record: RecordingSession, ownerName: String,
                                 with attributor: any SpeakerAttributor,
                                 given: () -> [GivenName] = { [] }) async throws -> Bool {
        let stored = SessionResummarizer.orderedSegments(record)
        guard areUnnamed(stored, apartFrom: given()) else { return false }
        let before = stored.map { Row($0) }
        // A final pass stores blocks, and two people can share one. With only
        // rows from while recording, they are lines already and stay as they are.
        let holdsBlocks = stored.contains(where: \.isFinal)
        var turns = holdsBlocks ? sentences(of: stored) : stored.map { turn($0) }
        guard turns.count >= 2 else { return false }
        for index in turns.indices {
            turns[index].speakerKey = turns[index].channel == .microphone ? "Me" : "Other"
        }
        let names = try await attributor.speakers(
            for: AttributedTranscript(turns: turns),
            context: SpeakerContext(ownerName: ownerName, participants: record.participants.map(\.name)))
        try Task.checkCancellation()
        let typed = given()
        guard names.count == turns.count, unchanged(record, since: before, apartFrom: typed) else { return false }
        if holdsBlocks {
            for (index, name) in names.enumerated() { turns[index].speakerKey = name }
            replaceRows(of: record, with: turns)
        } else {
            for (row, name) in zip(stored, names) { row.speakerKey = name }
        }
        give(typed, to: record)
        return true
    }

    /// The label a channel gets when nothing told its voices apart.
    public static func nameByChannel(_ record: RecordingSession, ownerName: String) {
        for row in record.segments where row.speakerKey == nil && row.relaySpeakerName == nil {
            row.speakerKey = row.channelRaw == CaptureChannel.microphone.rawValue ? ownerName : "Other"
        }
    }

    private struct Row: Equatable {
        let text: String
        let start: TimeInterval
        var speakerKey: String?
        let relaySpeakerName: String?

        init(_ segment: StoredSegment) {
            text = segment.text
            start = segment.start
            speakerKey = segment.speakerKey
            relaySpeakerName = segment.relaySpeakerName
        }
    }

    /// A name typed in the meantime is no change: it is put back afterwards.
    private static func unchanged(_ record: RecordingSession, since before: [Row],
                                  apartFrom given: [GivenName]) -> Bool {
        let names = Set(given.map(\.name))
        let now = SessionResummarizer.orderedSegments(record).map { Row($0) }
        guard now.count == before.count else { return false }
        for (row, old) in zip(now, before) where row != old {
            var named = old
            named.speakerKey = row.speakerKey
            guard row == named, names.contains(row.speakerKey ?? "") else { return false }
        }
        return true
    }

    private static func turn(_ segment: StoredSegment) -> SpeakerTurn {
        SpeakerTurn(speakerKey: segment.speakerKey ?? "", text: segment.text,
                    start: segment.start, end: segment.end,
                    channel: CaptureChannel(rawValue: segment.channelRaw) ?? .microphone)
    }

    private static func sentences(of segments: [StoredSegment]) -> [SpeakerTurn] {
        ProcessingPipeline.sentenceTurns(segments.map { turn($0) })
    }

    private static func replaceRows(of record: RecordingSession, with turns: [SpeakerTurn]) {
        // One channel can have its final words while the other still has the
        // ones from while recording.
        let final = Set(record.segments.filter(\.isFinal).map { turn($0).channel })
        record.segments.removeAll()
        for turn in ProcessingPipeline.grouped(turns) {
            record.segments.append(StoredSegment(
                text: turn.text, start: turn.start, end: turn.end, channel: turn.channel,
                speakerKey: turn.speakerKey.isEmpty ? nil : turn.speakerKey,
                isFinal: final.contains(turn.channel)))
        }
    }
}
