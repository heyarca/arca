import CryptoKit
import Foundation
import ArcaVoiceCore
import Store

/// What the next attempt at a recording's final pass has to know about the
/// ones before it. A small file beside the audio, so it goes with the
/// recording. When nothing is owed any more, only the names somebody gave are
/// kept: the voices can still be told apart again.
public struct OwedPass: Codable, Equatable, Sendable {
    /// The names and terms sent with the first upload. They are part of what
    /// a finished chunk is kept under: with other ones, every chunk would be
    /// uploaded, and paid for, again.
    public var hints: TranscriptHints?
    /// `digest(of:)` for the notes as the app wrote them.
    public var notes: String?
    /// The stored words are this device's own, because it had no access to the
    /// cloud the user picked. They are for the meantime.
    public var awaitsCloud: Bool?
    /// The names somebody gave the voices.
    public var names: [GivenName]?

    public init(hints: TranscriptHints? = nil, notes: String? = nil, awaitsCloud: Bool? = nil,
                names: [GivenName]? = nil) {
        self.hints = hints
        self.notes = notes
        self.awaitsCloud = awaitsCloud
        self.names = names
    }

    private static func file(in directory: URL) -> URL {
        directory.appendingPathComponent(".final-pass.json")
    }

    public static func load(from directory: URL) -> OwedPass {
        (try? JSONDecoder().decode(OwedPass.self, from: Data(contentsOf: file(in: directory)))) ?? OwedPass()
    }

    public func save(to directory: URL) {
        #if os(iOS)
        let options: Data.WritingOptions = [.atomic, .completeFileProtectionUntilFirstUserAuthentication]
        #else
        let options: Data.WritingOptions = [.atomic]
        #endif
        try? JSONEncoder().encode(self).write(to: Self.file(in: directory), options: options)
    }

    /// Nothing is owed any more.
    public static func settle(in directory: URL) {
        guard let names = load(from: directory).names, !names.isEmpty else {
            try? FileManager.default.removeItem(at: file(in: directory))
            return
        }
        OwedPass(names: names).save(to: directory)
    }

    /// Whether somebody changed the notes since the app wrote them, here or on
    /// another device. No if nothing was kept to compare with.
    public func wereEdited(_ note: SessionNote?) -> Bool {
        guard let notes, let note else { return false }
        return Self.digest(of: note) != notes
    }

    /// Everything in a note that a person can change. A to-do's links and the
    /// evidence behind it are the app's own.
    public static func digest(of note: SessionNote) -> String {
        struct Content: Encodable {
            let summary: String
            let decisions: [String]
            let actionItems: [MeetingNotes.ActionItem]
        }
        let items = note.actionItemsJSON
            .flatMap { try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: $0) } ?? []
        let content = Content(
            summary: note.summaryMarkdown ?? "",
            decisions: MeetingNoteMarkdown.decodeDecisions(from: note.decisionsJSON),
            actionItems: items.map {
                MeetingNotes.ActionItem(text: $0.text, assigneeName: $0.assigneeName, due: $0.due,
                                        dueText: $0.dueText, dueDay: $0.dueDay, dueCleared: $0.dueCleared)
            })
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        let data = (try? encoder.encode(content)) ?? Data()
        return SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
}
