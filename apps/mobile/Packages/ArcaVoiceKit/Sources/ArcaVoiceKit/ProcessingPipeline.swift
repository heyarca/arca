import Foundation
import ArcaVoiceCore
import Capture
import Transcribe
import Diarize
import Intelligence

/// The post-recording quality pass: per-channel high-quality transcription
/// (with diarization on the system channel), channel merge, then LLM notes.
public struct ProcessingPipeline: Sendable {
    /// Where the transcript in an `Output` actually came from.
    public enum TranscriptSource: String, Sendable {
        /// The final pass produced it — cloud, or the on-device file fallback.
        case finalPass
        /// Nothing could transcribe the audio, so the live on-device segments
        /// already sitting in the store were promoted instead. The caller must
        /// not overwrite its stored segments with these: they *are* them.
        case liveSegments
    }

    public struct Output: Sendable {
        public let transcript: AttributedTranscript
        public let notes: MeetingNotes?
        /// Set when the pass finished cleanly but produced no turns. The caller
        /// needs this to tell "nothing was said" from "the transcript is gone",
        /// because those two demand opposite handling: one is a fact about the
        /// recording, the other must never overwrite what's already stored.
        public let emptyReason: EmptyReason?
        /// Channels that threw while the pass still produced a usable transcript.
        /// Non-empty means the meeting is only partly transcribed — the caller
        /// surfaces this instead of presenting a half transcript as complete.
        public let channelErrors: [String]
        public let transcriptSource: TranscriptSource
        /// True when `speakerAttributor` named the speakers. For a
        /// `.liveSegments` transcript the turns are then one per stored
        /// segment, in `SessionResummarizer.orderedSegments` order, so the
        /// caller can write the names back onto the rows it already has.
        public let speakersAttributed: Bool
        /// Why `notes` is nil when a summarizer was configured. The transcript
        /// is complete and must be kept; only the notes are owed.
        public let summaryError: String?
        /// Why speakers stayed unnamed, for the trace log.
        public let attributionError: String?
        /// Lines dropped because the other channel already had them.
        public let droppedChannelCopies: Int
        /// Voices the microphone was split into; 0 when it was not split.
        public let micVoices: Int
        /// What came of the parts that were hard to hear. Nil when there were none.
        public let wordCheck: String?
        /// The cloud refused because this month's minutes are used up. Asking
        /// again uploads the audio again for the same answer.
        public let monthlyLimitReached: Bool

        public init(transcript: AttributedTranscript,
                    notes: MeetingNotes?,
                    emptyReason: EmptyReason? = nil,
                    channelErrors: [String] = [],
                    transcriptSource: TranscriptSource = .finalPass,
                    speakersAttributed: Bool = false,
                    summaryError: String? = nil,
                    attributionError: String? = nil,
                    droppedChannelCopies: Int = 0,
                    micVoices: Int = 0,
                    wordCheck: String? = nil,
                    monthlyLimitReached: Bool = false) {
            self.transcript = transcript
            self.notes = notes
            self.emptyReason = emptyReason
            self.channelErrors = channelErrors
            self.transcriptSource = transcriptSource
            self.speakersAttributed = speakersAttributed
            self.summaryError = summaryError
            self.attributionError = attributionError
            self.droppedChannelCopies = droppedChannelCopies
            self.micVoices = micVoices
            self.wordCheck = wordCheck
            self.monthlyLimitReached = monthlyLimitReached
        }
    }

    /// Why a successful pass came back with nothing.
    public enum EmptyReason: Sendable, Equatable {
        /// No file holds any audio — the capture itself is empty.
        case noAudioCaptured
        /// Transcription ran over real audio and found no speech.
        case noSpeechFound
    }

    /// One channel's result, so the merge step can tell a silent channel from a
    /// broken one instead of collapsing both into an empty array.
    private enum ChannelOutcome: Sendable {
        case turns(CaptureChannel, [SpeakerTurn], [SecondHearing])
        case noAudio(CaptureChannel)
        case failed(String, monthlyLimit: Bool)
    }

    private let finalTranscriber: any FinalTranscriber
    private let summarizer: (any Summarizer)?
    private let speakerAttributor: (any SpeakerAttributor)?
    private let speakerPass: MeetingSpeakerPass?
    private let wordChecker: (any WordChecker)?

    /// - Parameter speakerPass: drops lines both channels heard, splits the
    ///   microphone by voice and reads the conversation for lines the sound got
    ///   wrong. `speakerAttributor` works from the conversation alone, for
    ///   recordings where no two voices were found.
    /// - Parameter wordChecker: compares the microphone's transcript with what a
    ///   second engine heard where the first one wasn't sure.
    public init(finalTranscriber: any FinalTranscriber, summarizer: (any Summarizer)?,
                speakerAttributor: (any SpeakerAttributor)? = nil,
                speakerPass: MeetingSpeakerPass? = nil,
                wordChecker: (any WordChecker)? = nil) {
        self.finalTranscriber = finalTranscriber
        self.summarizer = summarizer
        self.speakerAttributor = speakerAttributor
        self.speakerPass = speakerPass
        self.wordChecker = wordChecker
    }

    /// - Parameter speakerParticipants: Explicit attribution candidates when
    ///   spelling hints do not represent attendance. Nil uses the vocabulary.
    /// - Parameter recordedAt: the day the deadlines in the talk count from.
    /// - Parameter liveFallback: the transcript already reconstructed from the
    ///   session's stored live segments, if it has any. Used only when nothing
    ///   could transcribe the audio — a cloud outage then costs the user note
    ///   quality, not the whole meeting.
    /// - Parameter liveFallbackHasNotes: an earlier attempt already wrote the
    ///   notes from that same live transcript. Every retry used to pay for
    ///   them again, for as long as the cloud stayed out of reach.
    /// - Parameter onTranscribed: called with the words as soon as they exist,
    ///   before anyone works out who said them.
    /// - Parameter onLiveFallback: called when nothing could be transcribed and
    ///   the notes are about to be written from `liveFallback` instead.
    public func process(
        files: [CaptureChannel: URL],
        ownerName: String,
        hints: TranscriptHints = TranscriptHints(),
        speakerParticipants: [String]? = nil,
        userNotes: String? = nil,
        recordedAt: Date? = nil,
        liveFallback: AttributedTranscript? = nil,
        liveFallbackHasNotes: Bool = false,
        onTranscribed: (@Sendable (AttributedTranscript) async -> Void)? = nil,
        onLiveFallback: (@Sendable () async -> Void)? = nil
    ) async throws -> Output {
        // One dead channel (empty mic file, corrupt tap) must not sink the
        // whole pass — transcribe per channel, keep what succeeds, and only
        // fail if EVERY channel failed.
        // Attribution and voice labeling work line by line, so segments stay
        // separate until they have run — grouping first would glue two
        // people's lines together.
        let groupSegments = speakerAttributor == nil && speakerPass == nil
        let voices = speakerPass?.headStart(micFile: files[.microphone])
        defer { voices?.cancel() }
        let outcomes = await withTaskGroup(of: ChannelOutcome.self) { group in
            for (channel, url) in files {
                let transcriber = finalTranscriber
                group.addTask {
                    // A header-only file means the channel never captured, and
                    // so does a bigger one that opens to zero samples.
                    do {
                        let size = try FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int ?? 0
                        guard size > 4096, !AudioFinalizer.isEmpty(url) else { return .noAudio(channel) }
                        let transcript = try await TranscriptionProgress.$recording.withValue(url) {
                            try await transcriber.transcribe(fileURL: url, channel: channel, hints: hints)
                        }
                        return .turns(channel, Self.turns(from: transcript, channel: channel,
                                                          grouped: groupSegments), transcript.secondHearings)
                    } catch {
                        return .failed(error.localizedDescription,
                                       monthlyLimit: (error as? OpenAITranscriptionError)?.isMonthlyLimit == true)
                    }
                }
            }
            var all: [ChannelOutcome] = []
            for await outcome in group { all.append(outcome) }
            return all
        }

        // A channel that FAILED is not the same as one that was simply silent,
        // and neither is the same as one that never captured. Collapsing them
        // swallowed a genuine mic failure behind a dead-quiet system tap.
        var channelTurns: [CaptureChannel: [SpeakerTurn]] = [:]
        var channelErrors: [String] = []
        var hearings: [SecondHearing] = []
        var monthlyLimitReached = false
        var transcribedChannels = 0
        for outcome in outcomes {
            switch outcome {
            case .turns(let channel, let turns, let second):
                transcribedChannels += 1
                channelTurns[channel] = turns
                // A call's other side arrives clean. The room is what's hard.
                if channel == .microphone { hearings = second }
            case .noAudio:
                break
            case .failed(let message, let monthlyLimit):
                channelErrors.append(message)
                if monthlyLimit { monthlyLimitReached = true }
            }
        }

        // Test for produced *turns*, not for dictionary entries. A channel that
        // transcribed to nothing still occupies a key, so checking the dictionary
        // made a total failure look like a success with an empty transcript —
        // which is how a recording's text got thrown away downstream.
        let producedTurns = channelTurns.values.contains { !$0.isEmpty }

        // Failing shut here is what used to leave a session with no transcript
        // AND no notes: the throw happened before summarization, so a cloud
        // outage erased the meeting from the user's point of view even though
        // the live pass had already written text into the store. If there is
        // any transcript to work with — even the degraded live one — the pass
        // continues and summarizes it.
        var source = TranscriptSource.finalPass
        var merged: AttributedTranscript
        if producedTurns {
            merged = TranscriptMerger.merge(ownerName: ownerName, channelTurns: channelTurns)
        } else if let liveFallback, !liveFallback.turns.isEmpty {
            merged = liveFallback
            source = .liveSegments
            if liveFallbackHasNotes {
                return Output(transcript: merged, notes: nil, channelErrors: channelErrors,
                              transcriptSource: source, monthlyLimitReached: monthlyLimitReached)
            }
            await onLiveFallback?()
        } else if let firstError = channelErrors.first {
            throw PipelineError.allChannelsFailed(firstError, monthlyLimitReached: monthlyLimitReached)
        } else {
            // Nothing was said and there is no live transcript to fall back on.
            // Report *why* rather than handing back a blank success, so the
            // caller can keep whatever it already stored.
            return Output(transcript: TranscriptMerger.merge(ownerName: ownerName,
                                                             channelTurns: channelTurns),
                          notes: nil,
                          emptyReason: transcribedChannels == 0 ? .noAudioCaptured : .noSpeechFound,
                          channelErrors: channelErrors)
        }

        try Task.checkCancellation()
        // Only a complete final pass can be resumed as summary-only. A partial
        // pass must retry failed channels even if another channel has text.
        if source == .finalPass, channelErrors.isEmpty, let onTranscribed {
            var early = merged
            if !groupSegments { early.turns = Self.grouped(early.turns) }
            await onTranscribed(early)
        }

        // Only now the voices. Telling them apart takes minutes on a long
        // recording, and the words used to wait for it: nothing to read until
        // it ended, and nothing kept if the app was closed before that.
        var droppedCopies = 0
        var micVoices = 0
        var attributionError: String?
        if source == .finalPass, let speakerPass {
            let all = channelTurns.values.flatMap { $0 }.sorted { $0.start < $1.start }
            let result = await speakerPass.run(all, micFile: files[.microphone], ownerName: ownerName,
                                               participants: speakerParticipants ?? hints.vocabulary,
                                               head: voices)
            try Task.checkCancellation()
            droppedCopies = result.droppedCopies
            micVoices = result.micVoices
            attributionError = result.diarizationError ?? result.readingError
            var kept: [CaptureChannel: [SpeakerTurn]] = [:]
            for turn in result.kept { kept[turn.channel, default: []].append(turn) }
            merged = micVoices >= 2
                ? Self.mergeVoiced(kept, voiced: result.voicedChannels, ownerName: ownerName)
                : TranscriptMerger.merge(ownerName: ownerName, channelTurns: kept)
        }

        var attributed = false
        if let speakerAttributor, micVoices < 2, Self.needsAttribution(merged) {
            do {
                let names = try await speakerAttributor.speakers(
                    for: merged, context: SpeakerContext(ownerName: ownerName,
                                                         participants: speakerParticipants ?? hints.vocabulary))
                if names.count == merged.turns.count {
                    // Names now say who spoke; dropping the voice ids lets
                    // one person's lines group even where diarization split them.
                    for index in merged.turns.indices {
                        merged.turns[index].speakerKey = names[index]
                        merged.turns[index].voice = nil
                    }
                    merged.speakerNames = [:]
                    attributed = true
                } else {
                    attributionError = "\(names.count) names for \(merged.turns.count) lines"
                }
            } catch {
                // Not worth losing the meeting over: the transcript stands as
                // it is, filed under the channel labels it already had.
                attributionError = "\(error)"
            }
        }
        if source == .finalPass && !groupSegments {
            merged.turns = Self.grouped(merged.turns)
        }

        // Last, because the voices are found by the times of the first words.
        var wordCheck: String?
        if source == .finalPass, let wordChecker, !hearings.isEmpty {
            wordCheck = await check(&merged, against: hearings, with: wordChecker,
                                    terms: Array(Set((speakerParticipants ?? []) + hints.vocabulary + hints.keyterms)).sorted(),
                                    mayAdd: droppedCopies == 0)
            try Task.checkCancellation()
        }

        // A summary that fails must not take the transcript down with it: the
        // words are what was paid for and what the user came for. It used to
        // throw from here, the finished cloud transcript was dropped, and the
        // retry paid to transcribe the whole meeting again.
        var notes: MeetingNotes?
        var summaryError: String?
        if let summarizer, !merged.turns.isEmpty {
            let style: NoteStyle = (userNotes?.isEmpty == false) ? .enhancedNotes : .meetingSummary
            merged.recordedAt = recordedAt ?? merged.recordedAt
            do {
                notes = try await summarizer.summarize(merged, userNotes: userNotes, style: style)
                if var checked = notes {
                    checked.actionItems = ActionEvidence.check(checked.actionItems, transcript: merged,
                                                               ownerName: ownerName)
                    notes = checked
                }
            } catch {
                summaryError = error.localizedDescription
            }
        }
        return Output(transcript: merged, notes: notes,
                      channelErrors: channelErrors, transcriptSource: source,
                      speakersAttributed: attributed, summaryError: summaryError,
                      attributionError: attributionError,
                      droppedChannelCopies: droppedCopies, micVoices: micVoices, wordCheck: wordCheck,
                      monthlyLimitReached: monthlyLimitReached)
    }

    /// Corrects the microphone's words. Without an answer they stay as they are.
    /// - Returns: what came of it, for the trace log.
    private func check(_ transcript: inout AttributedTranscript, against hearings: [SecondHearing],
                       with checker: any WordChecker, terms: [String], mayAdd: Bool) async -> String {
        let mic = transcript.turns.filter { $0.channel == .microphone }
        let minutes = Int((hearings.reduce(0) { $0 + $1.end - $1.start } / 60).rounded())
        // The notes wait for it. The slowest of 160 practice stretches took 50
        // seconds, and an hour that is hard to hear has thirty.
        let limit = 90 * (1 + minutes / 30)
        do {
            let check = try await withDeadline(seconds: limit) {
                try await checker.check(mic, against: hearings, terms: terms, mayAdd: mayAdd)
            }
            guard !check.turns.isEmpty else { return "\(minutes) min heard twice, no usable answer" }
            transcript.turns = Self.grouped((transcript.turns.filter { $0.channel != .microphone } + check.turns)
                .enumerated().sorted { ($0.element.start, $0.offset) < ($1.element.start, $1.offset) }.map(\.element))
            return "\(minutes) min heard twice, \(check.changed) lines changed, \(check.added) added, \(check.dropped) dropped"
                + (check.failures.first.map { ", \(check.failures.count) stretches failed: \($0)" } ?? "")
        } catch {
            return "\(minutes) min heard twice, not compared: \(error)"
        }
    }

    /// Like `TranscriptMerger.merge`, for channels already split by voice:
    /// their turns keep the names `SpeakerLabeler` gave them instead of the
    /// mic being filed under the owner and the system channel under "Other".
    static func mergeVoiced(_ channelTurns: [CaptureChannel: [SpeakerTurn]],
                            voiced: Set<CaptureChannel>,
                            ownerName: String) -> AttributedTranscript {
        var remote = channelTurns
        let named = voiced.flatMap { remote.removeValue(forKey: $0) ?? [] }
        var merged = TranscriptMerger.merge(ownerName: ownerName, channelTurns: remote)
        merged.turns = (merged.turns + named).sorted { $0.start < $1.start }
        for turn in named { merged.speakerNames[turn.speakerKey] = turn.speakerKey }
        return merged
    }

    /// Only transcripts still filed under channel labels: a live transcript
    /// that was already attributed (its stored rows carry names) is left alone.
    static func needsAttribution(_ transcript: AttributedTranscript) -> Bool {
        guard transcript.turns.count >= 2 else { return false }
        let channelLabels: Set<String> = ["owner", "Me", "Other"]
        return transcript.turns.allSatisfy {
            channelLabels.contains($0.speakerKey) || $0.speakerKey.contains(":")
        }
    }

    /// One turn per non-empty segment, or consecutive same-speaker segments
    /// joined into readable turns when `grouped`.
    static func turns(from transcript: Transcript, channel: CaptureChannel,
                      grouped: Bool = true) -> [SpeakerTurn] {
        let turns = transcript.segments.flatMap { segment -> [SpeakerTurn] in
            let text = segment.text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { return [] }
            // The engine's speaker id rides in `voice`, not the key: ids are
            // per chunk, and as keys an unattributed hour-long call would
            // name one remote person "Speaker 1" through "Speaker 12".
            let key = "\(channel.rawValue):S1"
            // Whisper sometimes returns half a minute of back-and-forth as one
            // segment, and attribution can only name whole lines — so for it,
            // lines are sentences.
            let words = grouped ? [] : SpokenWord.fit(segment.words, to: text,
                                                      within: segment.start...max(segment.start, segment.end))
            if !words.isEmpty {
                return sentences(words).map {
                    SpeakerTurn(speakerKey: key, text: $0.map(\.text).joined(separator: " "),
                                start: $0[0].start, end: max($0[0].start, $0[$0.count - 1].end), channel: channel,
                                voice: segment.speakerLabel, words: $0)
                }
            }
            let pieces = grouped ? [(text, segment.start, segment.end)]
                : sentences(text, start: segment.start, end: segment.end)
            return pieces.map { SpeakerTurn(speakerKey: key, text: $0.0, start: $0.1, end: $0.2, channel: channel,
                                            voice: segment.speakerLabel) }
        }
        return grouped ? Self.grouped(turns) : turns
    }

    private static let sentenceEnds: Set<Character> = [".", "?", "!", "。", "？", "！"]

    /// Splits after the words that end a sentence.
    static func sentences(_ words: [SpokenWord]) -> [[SpokenWord]] {
        var parts: [[SpokenWord]] = [[]]
        for word in words {
            parts[parts.count - 1].append(word)
            if let last = word.text.last, sentenceEnds.contains(last) { parts.append([]) }
        }
        return parts.filter { !$0.isEmpty }
    }

    /// Listens to the voices of a part that was written down while the
    /// recording runs. Its lines are the ones the speaker pass will ask about.
    public static func hearVoices(of part: HeardParts.Part, in files: [URL], directory: URL,
                                  with diarizer: any VoiceDiarizer) async {
        let transcript = Transcript(channel: .microphone, segments: part.segments, languageCode: part.languageCode)
        await MeetingSpeakerPass.hear(turns(from: transcript, channel: .microphone, grouped: false),
                                      in: files, directory: directory, with: diarizer)
    }

    /// Splits at sentence ends, sharing out the time by length.
    static func sentences(_ text: String, start: TimeInterval, end: TimeInterval)
        -> [(String, TimeInterval, TimeInterval)] {
        var parts: [String] = []
        var current = ""
        let characters = Array(text)
        for (index, character) in characters.enumerated() {
            current.append(character)
            let atBoundary = sentenceEnds.contains(character)
                && (index + 1 == characters.count || characters[index + 1].isWhitespace)
            if atBoundary {
                let piece = current.trimmingCharacters(in: .whitespaces)
                if !piece.isEmpty { parts.append(piece) }
                current = ""
            }
        }
        let tail = current.trimmingCharacters(in: .whitespaces)
        if !tail.isEmpty { parts.append(tail) }
        guard parts.count > 1 else { return [(text, start, end)] }
        let total = Double(parts.reduce(0) { $0 + $1.count })
        var cursor = start
        return parts.map { part in
            let length = (end - start) * Double(part.count) / total
            defer { cursor += length }
            return (part, cursor, cursor + length)
        }
    }

    /// A stored transcript cut back into sentence-sized turns, so a block the
    /// old pass grouped under one name can be split between voices again.
    public static func sentenceTurns(_ turns: [SpeakerTurn]) -> [SpeakerTurn] {
        turns.flatMap { turn in
            sentences(turn.text, start: turn.start, end: turn.end).map {
                var piece = turn
                piece.text = $0.0
                piece.start = $0.1
                piece.end = $0.2
                return piece
            }
        }
    }

    /// Joins consecutive turns by the same speaker on the same channel that are
    /// less than two seconds apart. Different voices stay apart even under one
    /// key — the merge files every mic line under the owner.
    public static func grouped(_ turns: [SpeakerTurn]) -> [SpeakerTurn] {
        var result: [SpeakerTurn] = []
        for turn in turns {
            if var last = result.last, last.speakerKey == turn.speakerKey,
               last.channel == turn.channel, last.voice == turn.voice, turn.start - last.end < 2.0 {
                last.text += " " + turn.text
                last.end = max(last.end, turn.end)
                last.words = []
                result[result.count - 1] = last
            } else {
                result.append(turn)
            }
        }
        return result
    }
}

public enum PipelineError: Error, LocalizedError {
    case allChannelsFailed(String, monthlyLimitReached: Bool = false)

    public var errorDescription: String? {
        switch self {
        case .allChannelsFailed(let detail, _): return "Transcription failed on every channel: \(detail)"
        }
    }
}
