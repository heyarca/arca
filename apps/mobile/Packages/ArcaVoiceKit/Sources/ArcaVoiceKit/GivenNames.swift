import ArcaVoiceCore
import Foundation
import Store
import SwiftData

/// A name somebody gave a voice, or single lines of it. A better transcript
/// replaces the lines and counts the voices anew, so the name is found again
/// by when its words were said.
public struct GivenName: Codable, Equatable, Sendable {
    public struct Span: Codable, Equatable, Sendable {
        public var channel: String
        public var start: TimeInterval
        public var end: TimeInterval

        public init(_ line: StoredSegment) {
            channel = line.channelRaw
            start = line.start
            end = line.end
        }

        fileprivate func shared(with other: Span) -> TimeInterval {
            channel == other.channel ? max(0, min(end, other.end) - max(start, other.start)) : 0
        }
    }

    public enum Reach: String, Codable, Sendable {
        /// Everything one voice said.
        case voice
        /// Everybody on one channel: nobody had told their voices apart yet.
        case channel
        /// Whoever said these lines, whatever else that turns out to be.
        case sample
        /// These lines and no others.
        case lines
    }

    public var name: String
    public var spans: [Span]
    public var reach: Reach

    public init(_ name: String, to spans: [Span], reach: Reach) {
        self.name = name
        self.spans = spans
        self.reach = reach
    }

    /// How many seconds of a line lie where this name was given.
    fileprivate func seconds(of line: Span) -> TimeInterval { spans.reduce(0) { $0 + $1.shared(with: line) } }

    fileprivate func covers(_ line: Span) -> Bool { seconds(of: line) >= 0.5 * (line.end - line.start) }

    fileprivate func isMostly(in other: GivenName) -> Bool {
        spans.reduce(0) { $0 + other.seconds(of: $1) } >= 0.5 * spans.reduce(0) { $0 + max(0, $1.end - $1.start) }
    }
}

private extension [GivenName] {
    /// The later name for a voice is the right one.
    mutating func dropCorrected(by given: GivenName) {
        removeAll { $0.reach != .lines && $0.isMostly(in: given) }
    }
}

/// What a page showed of a voice when it asked for the name. The lines may be
/// replaced before the answer comes, so it goes by their times.
public struct ShownVoice: Sendable {
    public var all: [GivenName.Span]
    public var sample: [GivenName.Span]

    public init(all: [StoredSegment], sample: [StoredSegment]) {
        self.all = all.map(GivenName.Span.init)
        self.sample = sample.map(GivenName.Span.init)
    }
}

extension StoredSpeakers {
    /// Gives a voice its name, or only the lines the page showed, and keeps the
    /// name for a transcript that replaces this one.
    /// - Parameter directory: the recording's folder.
    public static func rename(_ old: String, to name: String, in record: RecordingSession,
                              shown: ShownVoice? = nil, onlySample: Bool = false, keptIn directory: URL) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, name != old else { return }
        var owed = OwedPass.load(from: directory)
        // A name is no work on the notes. A better version can still replace them.
        let notesAreOurs = owed.notes != nil && !owed.wereEdited(record.note)
        let labelled = record.segments.filter { record.speakerLabel(for: $0) == old }
        let isVoice = labelled.contains(where: isVoice)
        let everything = shown?.all ?? labelled.map(GivenName.Span.init)
        let given = if onlySample, let shown {
            GivenName(name, to: shown.sample, reach: .lines)
        } else if !isVoice, let shown, !shown.sample.isEmpty {
            GivenName(name, to: shown.sample, reach: .sample)
        } else {
            GivenName(name, to: everything, reach: isVoice ? .voice : .channel)
        }
        let isStillThere = shown == nil || labelled.contains { everything.contains(.init($0)) }
        if given.reach != .lines, isStillThere {
            record.rename(speaker: old, to: name)
        } else {
            let marks = record.speakerMarks
            give([given], to: record)
            if given.reach != .lines { record.renameNotes(since: marks) }
        }
        var names = owed.names ?? []
        if given.reach != .lines {
            names.dropCorrected(by: given)
            for index in names.indices where names[index].reach == .lines && names[index].name == old {
                names[index].name = name
            }
        }
        owed.names = names + [given]
        if notesAreOurs, let note = record.note { owed.notes = OwedPass.digest(of: note) }
        owed.save(to: directory)
    }

    /// Keeps names that are nowhere but on the lines: given on another device, or
    /// typed in a version that wrote them nowhere else. Called before the lines
    /// are replaced, and before a model puts its guesses on them.
    /// - Parameter directory: the recording's folder.
    public static func keepNames(on record: RecordingSession, ownerName: String, keptIn directory: URL) {
        var owed = OwedPass.load(from: directory)
        // That version also remembered every typed name as a person. Looked up
        // once per recording: later, such a name can be a model's guess.
        let isFirstLook = owed.names == nil && record.qualityPassPending
        let people = isFirstLook
            ? ((try? record.modelContext?.fetch(FetchDescriptor<SpeakerRecord>())) ?? []).map { $0.name.lowercased() } : []
        var names = owed.names ?? []
        for (name, lines) in Dictionary(grouping: record.segments, by: record.speakerLabel(for:)).sorted(by: { $0.key < $1.key })
        where SpeakerLabel.isName(name) && !channelLabels.contains(name) {
            // The Mac labels every line once somebody has named one there. What
            // this device had called a voice comes back equal to its key.
            let isFromElsewhere = lines.contains { $0.relaySpeakerName != nil && $0.relaySpeakerName != $0.speakerKey }
            guard isFromElsewhere || name != ownerName && people.contains(name.lowercased()) else { continue }
            let spans = lines.map(GivenName.Span.init)
            guard !spans.allSatisfy({ span in names.contains { $0.name == name && $0.covers(span) } }) else { continue }
            let channels = Set(spans.map(\.channel))
            let hasVoices = record.segments.contains {
                channels.contains($0.channelRaw) && record.speakerLabel(for: $0) != name && isVoice($0)
            }
            let given = GivenName(name, to: spans, reach: hasVoices ? .voice : .channel)
            names.dropCorrected(by: given)
            names.append(given)
        }
        guard isFirstLook || names != owed.names ?? [] else { return }
        owed.names = names
        owed.save(to: directory)
    }

    /// Whether this line's voice has been told apart from the others.
    private static func isVoice(_ line: StoredSegment) -> Bool {
        !isUnnamed(line) && !channelLabels.contains(line.speakerKey ?? "")
    }

    /// Puts the names back on lines that have replaced the ones they were given
    /// to. A name with no clear place there stays off: a voice without a name is
    /// easier to see than one with somebody else's.
    public static func give(_ names: [GivenName], to record: RecordingSession) {
        var found: [String: (name: String, seconds: TimeInterval)] = [:]
        for given in names where given.reach != .lines {
            guard let (voice, seconds) = place(of: given, in: record) else { continue }
            // Two voices then, one voice now.
            if let known = found[voice], known.seconds > seconds { continue }
            found[voice] = (given.name, seconds)
        }
        // Looked up before anything is written: two names can change places.
        let voices = Dictionary(grouping: record.segments, by: record.speakerLabel(for:))
        for (voice, given) in found where voice != given.name { record.assign(voices[voice] ?? [], to: given.name) }
        for given in names where given.reach == .lines {
            record.assign(lines(of: given, in: record), to: given.name)
        }
    }

    /// The voice that says now what was said under this name.
    private static func place(of given: GivenName, in record: RecordingSession) -> (String, TimeInterval)? {
        var voices: [String: (under: TimeInterval, all: TimeInterval)] = [:]
        for line in record.segments {
            let label = record.speakerLabel(for: line), known = voices[label] ?? (0, 0)
            voices[label] = (known.under + given.seconds(of: .init(line)), known.all + max(0, line.end - line.start))
        }
        let all = voices.values.reduce(0) { $0 + $1.under }
        let seconds = voices.values.map(\.under).sorted(by: >)
        guard let most = seconds.first, most > 0,
              // The name for a whole channel lay on everybody who was on it.
              most >= (given.reach == .channel ? 0.9 : 0.6) * all, seconds.dropFirst().first ?? 0 <= 0.25 * all,
              let voice = voices.first(where: { $0.value.under == most }),
              given.reach == .sample || most >= 0.3 * voice.value.all else { return nil }
        return (voice.key, most)
    }

    private static func lines(of given: GivenName, in record: RecordingSession) -> [StoredSegment] {
        let same = record.segments.filter { given.spans.contains(.init($0)) }
        if same.count >= given.spans.count { return same }
        let covered = record.segments.filter {
            $0.end > $0.start && given.covers(.init($0))
        }
        // A "yes" that somebody else said in the middle of it stays theirs.
        return Dictionary(grouping: covered, by: record.speakerLabel(for:)).values
            .max { $0.reduce(0) { $0 + $1.end - $1.start } < $1.reduce(0) { $0 + $1.end - $1.start } } ?? []
    }
}
