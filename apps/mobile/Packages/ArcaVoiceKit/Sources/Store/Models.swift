import Foundation
import SwiftData
import ArcaVoiceCore

public enum SessionState: String, Codable, Sendable {
    case recording
    case processing
    case ready
    case failed
}

public enum SessionSource: String, Codable, Sendable {
    case macMeeting
    case voiceMemo
    case watchMemo
    case screenshot
    case shared
    case imported
    case dayLog
}

@Model
public final class RecordingSession {
    public var title: String
    public var createdAt: Date
    public var stateRaw: String
    public var sourceRaw: String
    public var duration: TimeInterval
    /// Folder name under the app's sessions directory holding this session's audio.
    public var directoryName: String
    public var processingError: String?
    /// True while the high-quality cloud pass still owes this recording a
    /// transcript — no key yet, the upload failed, the app quit mid-pass.
    /// Retry state lives here instead of being sniffed out of the wording of
    /// `processingError`, so rewording a message can never quietly strip a
    /// recording of its retry. A pass that ran to completion clears this even
    /// when it found nothing, so a genuinely silent recording is left alone
    /// rather than re-uploaded forever.
    public var qualityPassPending: Bool = false
    public var meetingApp: String?
    /// Who was expected in the room, captured before recording started.
    /// Stored as a JSON blob like the note's decisions and action items — a
    /// separate `@Model` would buy relational queries nobody makes and cost a
    /// migration.
    public var participantsJSON: Data?
    /// Set at local capture creation, never by a replica import. Nil only for migrated rows.
    public var locallyAuthoredForSharing: Bool?
    /// Set when "on this device" was the choice as the recording began. Saved
    /// in the same transaction as the audio references. Never sent on SessionWire.
    public var onDeviceTranscriptionRaw: String?
    /// Authenticated library host that recorded this replica. Local metadata only.
    public var meetingLibraryOriginHost: String?
    /// Last local mutation — relay merge is last-writer-wins.
    public var updatedAt: Date = Date.now
    /// The names the notes have followed since the recording was loaded, for
    /// `notesChanged(since:)`. Not stored.
    @Transient var notesRenames: [(old: String, new: String)] = []

    @Relationship(deleteRule: .cascade) public var audioAssets: [AudioAsset]
    @Relationship(deleteRule: .cascade) public var segments: [StoredSegment]
    @Relationship(deleteRule: .cascade) public var note: SessionNote?

    public var state: SessionState {
        get { SessionState(rawValue: stateRaw) ?? .failed }
        set { stateRaw = newValue.rawValue }
    }

    public var source: SessionSource {
        get { SessionSource(rawValue: sourceRaw) ?? .voiceMemo }
        set { sourceRaw = newValue.rawValue }
    }

    public var participants: [MeetingParticipant] {
        get {
            participantsJSON
                .flatMap { try? JSONDecoder().decode([MeetingParticipant].self, from: $0) } ?? []
        }
        set { participantsJSON = newValue.isEmpty ? nil : try? JSONEncoder().encode(newValue) }
    }

    public init(title: String, source: SessionSource, directoryName: String = UUID().uuidString, createdAt: Date = .now) {
        self.title = title
        self.createdAt = createdAt
        self.stateRaw = SessionState.recording.rawValue
        self.sourceRaw = source.rawValue
        self.duration = 0
        self.directoryName = directoryName
        self.processingError = nil
        self.meetingApp = nil
        self.locallyAuthoredForSharing = false
        self.audioAssets = []
        self.segments = []
        self.note = nil
        self.updatedAt = createdAt
    }

    /// Mark the record as locally mutated (call after any meaningful change).
    public func touch() { updatedAt = .now }
}

// MARK: - Transcript export

extension RecordingSession {
    /// The label the transcript UI shows for a segment — kept in sync with
    /// `SessionDetailView.displayName(for:)` so an export reads like the screen.
    private func exportSpeakerName(for segment: StoredSegment) -> String {
        segment.relaySpeakerName ?? segment.speakerKey ?? (segment.channelRaw == "microphone" ? "Me" : "Other")
    }

    private static func timecode(_ seconds: TimeInterval) -> String {
        let total = Int(max(0, seconds).rounded())
        return String(format: "%02d:%02d:%02d", total / 3600, (total % 3600) / 60, total % 60)
    }

    private var exportSegments: [StoredSegment] {
        segments.sorted { $0.start < $1.start }
    }

    /// Filename stem for an exported transcript, safe on every filesystem.
    public var transcriptFileStem: String {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-_"))
        var slug = ""
        var lastWasDash = false
        for scalar in title.unicodeScalars {
            if allowed.contains(scalar) {
                slug.unicodeScalars.append(scalar)
                lastWasDash = false
            } else if !lastWasDash {
                slug.append("-")
                lastWasDash = true
            }
        }
        slug = slug.trimmingCharacters(in: CharacterSet(charactersIn: "-"))
        if slug.isEmpty { slug = "session" }
        return "\(slug.prefix(60))-transcript"
    }

    /// Markdown rendering of the transcript — the recommended export format.
    public func transcriptMarkdown() -> String {
        let lines = exportSegments.map { segment in
            "**\(exportSpeakerName(for: segment))** _(\(Self.timecode(segment.start)))_: \(segment.text)"
        }
        return """
        # \(title)

        _\(createdAt.formatted(date: .abbreviated, time: .shortened))_

        \(lines.joined(separator: "\n\n"))
        """
    }

    /// Same content as `transcriptMarkdown()` with no markup.
    public func transcriptPlainText() -> String {
        let lines = exportSegments.map { segment in
            "\(exportSpeakerName(for: segment)) (\(Self.timecode(segment.start))): \(segment.text)"
        }
        return """
        \(title)
        \(createdAt.formatted(date: .abbreviated, time: .shortened))

        \(lines.joined(separator: "\n"))
        """
    }
}

@Model
public final class AudioAsset {
    public var channelRaw: String
    /// Path relative to the app's audio directory; audio stays local (too big for CloudKit).
    public var relativePath: String
    public var duration: TimeInterval

    public var channel: CaptureChannel {
        get { CaptureChannel(rawValue: channelRaw) ?? .mixed }
        set { channelRaw = newValue.rawValue }
    }

    public init(channel: CaptureChannel, relativePath: String, duration: TimeInterval) {
        self.channelRaw = channel.rawValue
        self.relativePath = relativePath
        self.duration = duration
    }
}

@Model
public final class StoredSegment {
    public var text: String
    public var start: TimeInterval
    public var end: TimeInterval
    public var channelRaw: String
    public var speakerKey: String?
    /// A paired device's label, independent of the local voice profile.
    public var relaySpeakerName: String?
    /// false while only the live pass has run; true once the final pass replaced it.
    public var isFinal: Bool

    @Relationship public var speaker: SpeakerRecord?

    public init(text: String, start: TimeInterval, end: TimeInterval,
                channel: CaptureChannel, speakerKey: String? = nil, isFinal: Bool = false) {
        self.text = text
        self.start = start
        self.end = end
        self.channelRaw = channel.rawValue
        self.speakerKey = speakerKey
        self.isFinal = isFinal
    }
}

@Model
public final class SpeakerRecord {
    public var name: String
    public var colorHex: String
    public var email: String?
    /// Serialized [SpeakerEmbedding] — the voice-print that lets ARCA recognize
    /// this person in future meetings.
    public var embeddingData: Data?

    public init(name: String, colorHex: String, email: String? = nil, embeddingData: Data? = nil) {
        self.name = name
        self.colorHex = colorHex
        self.email = email
        self.embeddingData = embeddingData
    }
}

@Model
public final class SessionNote {
    /// The user's rough notes typed during recording, with timestamp anchors.
    public var roughMarkdown: String
    public var enhancedMarkdown: String?
    public var summaryMarkdown: String?
    public var relayTopicsJSON: Data?
    public var relayTopics: [SessionWire.TopicWire] {
        get { relayTopicsJSON.flatMap { try? JSONDecoder().decode([SessionWire.TopicWire].self, from: $0) } ?? [] }
        set { relayTopicsJSON = newValue.isEmpty ? nil : try? JSONEncoder().encode(newValue) }
    }
    public var decisionsJSON: Data?
    public var actionItemsJSON: Data?
    /// Set once `autoRememberMeetingIfEnabled` has extracted memories for this
    /// note. A partial-channel failure or a live-transcript fallback leaves
    /// `processingError` set, which queues the session for a final-pass retry
    /// on the next launch — without this guard, that retry re-extracts
    /// memories from the same summary every time it reprocesses.
    public var memoryExtractedAt: Date?
    /// Set once the summary email has gone out for this note. Unlike the
    /// Obsidian export (idempotent via an anchor comment) or the Notion sync
    /// (updates an existing row), sending an email has no natural idempotency —
    /// without this, a session that keeps retrying its final pass (a
    /// permanently failing channel, say) re-sends the same summary email on
    /// every app launch.
    public var summaryEmailedAt: Date?
    /// "Approve and send": set the moment the user taps, before anything goes
    /// out, and relayed to the other devices. A published claim survives retries.
    /// Separate from `summaryEmailedAt`,
    /// which is the Mac's own copy to the owner.
    public var sharedAt: Date?
    public var sharedNeedsReconciliation: Bool = false
    /// Local claim provenance. This field is deliberately absent from SessionWire.
    public var locallyClaimedForSharingAt: Date?
    /// Who actually got it, comma-separated. nil with `sharedAt` set means the
    /// app stopped mid-send; we don't guess and resend.
    public var sharedTo: String?
    public var sharedSlackChannel: String?
    /// Composio ids per target ("gmail:a@b=<id>; slack:#c=<ts>"), for support.
    public var sharedReceipts: String?

    public init(roughMarkdown: String = "") {
        self.roughMarkdown = roughMarkdown
    }
}
