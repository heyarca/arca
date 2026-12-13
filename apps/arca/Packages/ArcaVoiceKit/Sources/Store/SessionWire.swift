import Foundation
import SwiftData
import ArcaVoiceCore

/// Wire format for relaying a session (transcript + notes) between devices.
/// Audio stays on the device that recorded it — the transcript is the durable
/// artifact. Keyed by `RecordingSession.directoryName` (a UUID string).
public struct SessionWire: Codable, Sendable {
    public struct SegmentWire: Codable, Sendable {
        public var text: String
        public var start: TimeInterval
        public var end: TimeInterval
        public var channelRaw: String
        public var speakerKey: String?
        public var speakerName: String?
        /// Whether the high-quality pass produced this line, as opposed to the
        /// on-device pass during recording. Absent in payloads written before
        /// live segments were relayed at all, and every one of those carried
        /// only final segments — so a missing value means `true`.
        public var isFinal: Bool?
    }

    public struct TopicWire: Codable, Sendable, Equatable {
        public var title: String
        public var body: String
    }

    public var uid: String
    public var title: String
    public var createdAt: Date
    public var updatedAt: Date
    public var stateRaw: String
    public var sourceRaw: String
    public var duration: TimeInterval
    public var meetingApp: String?
    public var segments: [SegmentWire]
    public var roughMarkdown: String?
    public var enhancedMarkdown: String?
    public var summaryMarkdown: String?
    public var topics: [TopicWire]?
    public var decisionsJSON: Data?
    public var actionItemsJSON: Data?
    /// The per-meeting "approved and sent" flag (see `SessionNote.sharedAt`).
    /// Absent in older payloads. The Mac app reads the same keys.
    public var sharedAt: Date?
    public var sharedTo: String?
    public var sharedSlackChannel: String?
    /// Per-target state and receipts (`MeetingShareLedger` JSON).
    public var sharedReceipts: String?
    public var sharedNeedsReconciliation: Bool?

    public static func parseShareTimestamp(_ raw: String) -> Date? {
        let parser = ISO8601DateFormatter()
        parser.formatOptions.insert(.withFractionalSeconds)
        if let date = parser.date(from: raw) { return date }
        parser.formatOptions.remove(.withFractionalSeconds)
        return parser.date(from: raw)
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        uid = try c.decode(String.self, forKey: .uid)
        title = try c.decode(String.self, forKey: .title)
        createdAt = try c.decode(Date.self, forKey: .createdAt)
        updatedAt = try c.decode(Date.self, forKey: .updatedAt)
        stateRaw = try c.decode(String.self, forKey: .stateRaw)
        sourceRaw = try c.decode(String.self, forKey: .sourceRaw)
        duration = try c.decode(TimeInterval.self, forKey: .duration)
        meetingApp = try c.decodeIfPresent(String.self, forKey: .meetingApp)
        segments = try c.decode([SegmentWire].self, forKey: .segments)
        roughMarkdown = try c.decodeIfPresent(String.self, forKey: .roughMarkdown)
        enhancedMarkdown = try c.decodeIfPresent(String.self, forKey: .enhancedMarkdown)
        summaryMarkdown = try c.decodeIfPresent(String.self, forKey: .summaryMarkdown)
        topics = try c.decodeIfPresent([TopicWire].self, forKey: .topics)
        decisionsJSON = try c.decodeIfPresent(Data.self, forKey: .decisionsJSON)
        actionItemsJSON = try c.decodeIfPresent(Data.self, forKey: .actionItemsJSON)

        var malformed = (try? c.decode(Bool.self, forKey: .sharedNeedsReconciliation)) == true
        func shareString(_ key: CodingKeys) -> String? {
            guard c.contains(key), (try? c.decodeNil(forKey: key)) != true else { return nil }
            if let value = try? c.decode(String.self, forKey: key) {
                return value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : value
            }
            malformed = true
            return nil
        }
        sharedTo = shareString(.sharedTo)
        sharedSlackChannel = shareString(.sharedSlackChannel)
        sharedReceipts = shareString(.sharedReceipts)
        if let number = try? c.decode(Double.self, forKey: .sharedAt) {
            if number.isFinite, abs(number) <= 8_640_000_000_000_000 {
                sharedAt = Date(timeIntervalSince1970: number.rounded() / 1000)
            } else { malformed = true }
        } else if let raw = shareString(.sharedAt) {
            sharedAt = Self.parseShareTimestamp(raw)
            malformed = malformed || sharedAt == nil
        }
        if sharedAt == nil, sharedTo != nil || sharedSlackChannel != nil || sharedReceipts != nil {
            malformed = true
        }
        sharedNeedsReconciliation = malformed ? true : nil
        if malformed, sharedAt == nil { sharedAt = Date(timeIntervalSince1970: 0) }
    }

    /// Recording and processing rows stay local, even if they have words.
    public static func forFinishedSession(_ session: RecordingSession) -> Self? {
        guard session.state == .ready, !session.segments.isEmpty || session.note != nil else { return nil }
        return Self(session)
    }

    public init(_ session: RecordingSession) {
        uid = session.directoryName
        title = session.title
        createdAt = session.createdAt
        updatedAt = session.updatedAt
        stateRaw = session.stateRaw
        sourceRaw = session.sourceRaw
        duration = session.duration
        meetingApp = session.meetingApp
        // Live segments travel too. Filtering to `isFinal` meant a recording
        // whose cloud pass hadn't landed crossed the relay as a session with an
        // empty transcript — so the phone's perfectly good on-device transcript
        // never reached the Mac, and worse, the empty payload then overwrote
        // whatever the Mac already had.
        segments = session.segments
            .sorted { ($0.start, $0.end, $0.channelRaw, $0.text, $0.speakerKey ?? "") < ($1.start, $1.end, $1.channelRaw, $1.text, $1.speakerKey ?? "") }
            .map {
                SegmentWire(text: $0.text, start: $0.start, end: $0.end,
                            channelRaw: $0.channelRaw, speakerKey: $0.speakerKey,
                            speakerName: $0.relaySpeakerName ?? $0.speaker?.name, isFinal: $0.isFinal)
            }
        roughMarkdown = session.note?.roughMarkdown
        enhancedMarkdown = session.note?.enhancedMarkdown
        summaryMarkdown = session.note?.summaryMarkdown
        topics = session.note.flatMap { $0.relayTopicsJSON == nil ? nil : $0.relayTopics }
        decisionsJSON = session.note?.decisionsJSON
        actionItemsJSON = session.note?.actionItemsJSON
        sharedAt = session.note?.sharedAt ?? session.note?.summaryEmailedAt
        sharedNeedsReconciliation = session.note?.sharedNeedsReconciliation == true ? true : nil
        sharedTo = session.note?.sharedTo
        sharedSlackChannel = session.note?.sharedSlackChannel
        sharedReceipts = session.note?.sharedReceipts
    }

    /// Applies wire content onto a local record. Audio is never relayed — only
    /// the transcript and notes travel.
    ///
    /// "Newer wins" decides scalar fields, but it must not decide the transcript
    /// on its own: a newer payload that happens to carry nothing is not a
    /// statement that the conversation was empty. Deleting local lines for it
    /// meant one device's failed pass could erase another device's good
    /// transcript over the network, which is the same mistake the local final
    /// pass used to make — and far harder to notice, because the words vanish on
    /// a machine that never ran anything.
    public func apply(to session: RecordingSession, context: ModelContext, libraryRelay: Bool = false) {
        session.title = title
        session.createdAt = createdAt
        session.updatedAt = updatedAt
        session.stateRaw = stateRaw
        session.sourceRaw = sourceRaw
        session.duration = duration
        session.meetingApp = meetingApp

        applySegments(to: session, context: context, libraryRelay: libraryRelay)

        let note = session.note ?? SessionNote()
        note.roughMarkdown = roughMarkdown ?? note.roughMarkdown
        note.enhancedMarkdown = enhancedMarkdown ?? note.enhancedMarkdown
        note.summaryMarkdown = summaryMarkdown ?? note.summaryMarkdown
        if let topics { note.relayTopics = topics }
        note.decisionsJSON = decisionsJSON ?? note.decisionsJSON
        note.actionItemsJSON = actionItemsJSON ?? note.actionItemsJSON
        session.note = note
        adoptShare(into: session)
    }

    /// "Sent" only ever spreads, whichever side is newer: a device that
    /// approved must never be overruled by one that hasn't heard yet.
    /// Returns whether anything changed.
    @discardableResult
    public func adoptShare(into session: RecordingSession) -> Bool {
        guard sharedAt != nil else { return false }
        let note = session.note ?? SessionNote()
        guard MeetingShareLedger.adopt(sharedAt: sharedAt, sharedTo: sharedTo,
                                       sharedSlackChannel: sharedSlackChannel,
                                       sharedReceipts: sharedReceipts,
                                       needsReconciliation: sharedNeedsReconciliation == true,
                                       into: note) else { return false }
        session.note = note
        return true
    }

    /// Merges the remote transcript in, refusing the two trades that lose words.
    private func applySegments(to session: RecordingSession, context: ModelContext, libraryRelay: Bool) {
        // Nothing offered: keep what's here. An empty payload is silence about
        // the transcript, not evidence there wasn't one.
        guard !segments.isEmpty else { return }

        // Both sides have something, and ours came from the high-quality pass
        // while theirs didn't: keep ours. Otherwise a phone that only managed an
        // on-device transcript would downgrade a Mac that already has the
        // diarized one, just by being touched more recently.
        let incomingIsFinal = segments.contains { $0.isFinal ?? true }
        let localIsFinal = session.segments.contains(where: \.isFinal)
        if localIsFinal, !incomingIsFinal { return }

        if libraryRelay {
            applyLibrarySegments(to: session, context: context)
            return
        }
        var speakers = Dictionary((try? context.fetch(FetchDescriptor<SpeakerRecord>()))?.map { ($0.name, $0) } ?? [],
                                  uniquingKeysWith: { first, _ in first })
        for old in session.segments { context.delete(old) }
        session.segments = segments.map { segment in
            let stored = StoredSegment(text: segment.text, start: segment.start, end: segment.end,
                          channel: CaptureChannel(rawValue: segment.channelRaw) ?? .microphone,
                          speakerKey: segment.speakerKey,
                          // Carried, not assumed. Marking a relayed live
                          // transcript as final would tell the receiving device
                          // the pass was done and stop it from ever improving it.
                          isFinal: segment.isFinal ?? true)
            if let name = segment.speakerName, !name.isEmpty {
                let speaker = speakers[name] ?? SpeakerRecord(name: name, colorHex: "#888888")
                speakers[name] = speaker
                stored.speaker = speaker
            }
            return stored
        }
    }

    private struct TurnContent: Hashable {
        let text: String
        let start: TimeInterval
        let end: TimeInterval
        let channel: String
    }

    private func applyLibrarySegments(to session: RecordingSession, context: ModelContext) {
        var available = Dictionary(grouping: session.segments.reversed()) {
            TurnContent(text: $0.text, start: $0.start, end: $0.end, channel: $0.channelRaw)
        }
        session.segments = segments.map { turn in
            let channel = CaptureChannel(rawValue: turn.channelRaw) ?? .microphone
            let key = TurnContent(text: turn.text, start: turn.start, end: turn.end, channel: channel.rawValue)
            let stored = available[key]?.popLast()
                ?? StoredSegment(text: turn.text, start: turn.start, end: turn.end, channel: channel)
            stored.speakerKey = turn.speakerKey
            stored.relaySpeakerName = turn.speakerName
            stored.isFinal = turn.isFinal ?? true
            return stored
        }
        for remaining in available.values { for segment in remaining { context.delete(segment) } }
    }
}
