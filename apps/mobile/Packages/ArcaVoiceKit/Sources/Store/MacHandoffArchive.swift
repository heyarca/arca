#if os(macOS)
import ArcaVoiceCore
import Foundation
import SwiftData

/// A local, logical snapshot. Restored profiles are deliberately not registered
/// with AccountStore or opened by any background service.
public enum MacHandoffArchive {
    public struct Account: Codable, Sendable {
        public let id: String
        public let name: String
        public let email: String?

        public init(id: String, name: String, email: String? = nil) {
            self.id = id
            self.name = name
            self.email = email
        }
    }

    public enum Failure: LocalizedError {
        case invalidArchive, unsafePath, destinationExists, incompleteSnapshot, sourceUnavailable, archiveTooLarge

        public var errorDescription: String? {
            switch self {
            case .invalidArchive: "The archive is invalid or incomplete."
            case .unsafePath: "The archive or a referenced file has an unsafe path."
            case .destinationExists: "Choose a new folder name. Existing data was not replaced."
            case .incompleteSnapshot: "The local database could not be exported completely."
            case .sourceUnavailable: "Stop recording and wait for GitHub sync to pause before exporting."
            case .archiveTooLarge: "This archive exceeds the size supported by the handoff format. No data was replaced."
            }
        }
    }

    enum Limits {
        static let manifest: Int64 = 64 * 1_024 * 1_024
        static let records: Int64 = 128 * 1_024 * 1_024
        static let asset: Int64 = 4 * 1_024 * 1_024 * 1_024
        static let total: Int64 = 32 * 1_024 * 1_024 * 1_024
        static let itemCount = 50_000
        static let titleLength = 4_096
        static let textLength = 4 * 1_024 * 1_024
        static let accountFieldLength = 1_024
    }

    struct Manifest: Codable {
        let schema: Int
        let source: String
        let account: Account
        let createdAt: Date
        let entries: [Entry]
        let files: [Member]
        let dispositions: [Disposition]
    }

    struct Entry: Codable {
        enum Kind: String, Codable { case meeting, task, chat, memory, proposal }
        let id: UUID
        let kind: Kind
        let title: String
        let text: String
        let createdAt: Date
        let files: [UUID]
    }

    struct Disposition: Codable {
        enum Mode: String, Codable { case archive, exclude }
        let collection: String
        let mode: Mode
        let reason: String
    }

    struct Member: Codable {
        enum Kind: String, Codable { case records, audio, attachment, projects }
        let id: String
        let size: Int64
        let sha256: String
        let kind: Kind
        let name: String

        var sizeLimit: Int64 {
            switch kind {
            case .records: Limits.records
            case .projects: Limits.manifest
            case .audio, .attachment: Limits.asset
            }
        }
    }

    /// The destination must not exist. All members, including large media, are
    /// written and hashed before moving a private staging folder into place.
    public static func export(context: ModelContext, account: Account, sessions: URL,
                              attachmentVault: URL?, projects: ChatProjectsState?, to destination: URL) throws {
        try export(context: context, account: account, sessions: sessions, attachmentVault: attachmentVault,
                   projects: projects, to: destination, now: .now, makeID: UUID.init)
    }

    static func export(context: ModelContext, account: Account, sessions: URL,
                       attachmentVault: URL?, projects: ChatProjectsState?, to destination: URL,
                       now: Date, makeID: @escaping () -> UUID) throws {
        try withNewDirectory(destination) { staging in
            var writer = Writer(directory: staging, makeID: makeID)
            // Each model is fetched independently so even unattached rows survive.
            let recordings = try context.fetch(FetchDescriptor<RecordingSession>(sortBy: [SortDescriptor(\.title)]))
            let audio = try context.fetch(FetchDescriptor<AudioAsset>(sortBy: [SortDescriptor(\.relativePath)]))
            let segments = try context.fetch(FetchDescriptor<StoredSegment>(sortBy: [SortDescriptor(\.start)]))
            let speakers = try context.fetch(FetchDescriptor<SpeakerRecord>(sortBy: [SortDescriptor(\.name)]))
            let notes = try context.fetch(FetchDescriptor<SessionNote>(sortBy: [SortDescriptor(\.roughMarkdown)]))
            let tasks = try context.fetch(FetchDescriptor<TodoTask>(sortBy: [SortDescriptor(\.createdAt)]))
            let steps = try context.fetch(FetchDescriptor<TaskStep>(sortBy: [SortDescriptor(\.at)]))
            let chats = try context.fetch(FetchDescriptor<ChatLogEntry>(sortBy: [SortDescriptor(\.createdAt)]))
            let memories = try context.fetch(FetchDescriptor<MemoryFact>(sortBy: [SortDescriptor(\.createdAt)]))
            let replies = try context.fetch(FetchDescriptor<ReplyProposal>(sortBy: [SortDescriptor(\.createdAt)]))
            let actions = try context.fetch(FetchDescriptor<ActionProposal>(sortBy: [SortDescriptor(\.createdAt)]))

            let speakerRows = speakers.map { SpeakerRecordRow(id: makeID(), $0) }
            let speakerIDs = ids(speakers, speakerRows)
            let noteRows = notes.map { SessionNoteRow(id: makeID(), $0) }
            let noteIDs = ids(notes, noteRows)
            let segmentRows = try segments.map {
                try StoredSegmentRow(id: makeID(), $0, speakerID: $0.speaker.map { try id($0, in: speakerIDs) })
            }
            let segmentIDs = ids(segments, segmentRows)
            var audioFiles: [String: UUID] = [:]
            let audioRows = try audio.map { asset in
                let parts = try pathParts(asset.relativePath)
                let file: UUID?
                if let existing = audioFiles[asset.relativePath] { file = existing }
                else {
                    file = try writer.add(path: parts, under: sessions, kind: .audio, name: parts.last!)
                    audioFiles[asset.relativePath] = file
                }
                return AudioAssetRow(id: makeID(), asset, fileID: file,
                                     missingReason: file == nil ? "Local audio file not found." : nil)
            }
            let audioIDs = ids(audio, audioRows)
            let recordingRows = try recordings.map { recording in
                guard try pathParts(recording.directoryName).count == 1 else { throw Failure.unsafePath }
                return try RecordingSessionRow(id: makeID(), recording,
                    audioAssetIDs: recording.audioAssets.map { try id($0, in: audioIDs) },
                    segmentIDs: recording.segments.map { try id($0, in: segmentIDs) },
                    noteID: recording.note.map { try id($0, in: noteIDs) })
            }
            let taskRows = tasks.map { TodoTaskRow(id: makeID(), $0) }
            let stepRows = steps.map { TaskStepRow(id: makeID(), $0) }
            let chatRows = try chats.map { chat in
                try ChatLogEntryRow(id: makeID(), chat, imageFileID: chat.imageData.map {
                    guard $0.count <= Limits.records else { throw Failure.archiveTooLarge }
                    return try writer.add(data: $0, kind: .attachment, name: "Chat image.jpg")
                })
            }
            let memoryRows = memories.map { MemoryFactRow(id: makeID(), $0) }
            let replyRows = try replies.map { reply in
                var file: UUID?
                var missing: String?
                if let path = reply.attachmentPath {
                    if let attachmentVault, let parts = try vaultPath(path, in: attachmentVault) {
                        file = try writer.add(path: parts, under: attachmentVault, kind: .attachment,
                                              name: reply.attachmentName ?? parts.last!)
                        if file == nil { missing = "Local attachment file not found." }
                    } else { missing = "Attachment is outside the configured document vault." }
                }
                return ReplyProposalRow(id: makeID(), reply, attachmentFileID: file, missingAttachmentReason: missing)
            }
            let actionRows = actions.map { ActionProposalRow(id: makeID(), $0) }
            let collections = Collections(recordingSession: recordingRows, audioAsset: audioRows, storedSegment: segmentRows,
                                          speakerRecord: speakerRows, sessionNote: noteRows, todoTask: taskRows,
                                          taskStep: stepRows, chatLogEntry: chatRows, memoryFact: memoryRows,
                                          replyProposal: replyRows, actionProposal: actionRows)
            let entries = readable(collections, projects: projects)
            _ = try writer.add(data: encoder().encode(Records(schema: 1, collections: collections)),
                               kind: .records, name: "SwiftData records.json")
            if let projects {
                _ = try writer.add(data: encoder().encode(projects), kind: .projects, name: "Chat projects.json")
            }
            let missingAudio = audioRows.filter { $0.fileID == nil }.count
            let missingAttachments = replyRows.filter { $0.missingAttachmentReason != nil }.count
            let manifest = Manifest(schema: 1, source: "swiftMac", account: account, createdAt: now, entries: entries,
                files: writer.members, dispositions: [
                    .init(collection: "SwiftData", mode: .archive, reason: "Logical records from the active account, including orphaned rows."),
                    .init(collection: "Audio and attachments", mode: .archive,
                          reason: "Referenced local audio, chat images and document-vault attachments. Unavailable: \(missingAudio) audio files and \(missingAttachments) attachments. See the records for details."),
                    .init(collection: "Chat projects", mode: projects == nil ? .exclude : .archive,
                          reason: projects == nil ? "No project state was provided." : "Project names, titles and placements without relay consent."),
                    .init(collection: "Credentials and authorizations", mode: .exclude, reason: "Keys, settings, relay permissions and account credentials cannot transfer."),
                    .init(collection: "Other local data", mode: .exclude, reason: "Raw database files, diagnostics, caches and unrelated files are not copied."),
                ])
            try validate(manifest, collections: collections)
            let metadata = try encoder().encode(manifest)
            guard metadata.count <= Limits.manifest else { throw Failure.archiveTooLarge }
            try metadata.write(to: staging.appendingPathComponent("manifest.json"), options: .withoutOverwriting)
        }
    }

    /// Validates the archive and restores it into a new, offline profile.
    /// No caller can pass an active container or restore into an existing folder.
    public static func restore(from archive: URL, to destination: URL) throws {
        try withNewDirectory(destination) { staging in
            let manifest = try decoder().decode(Manifest.self,
                                                from: requiredData(["manifest.json"], under: archive, limit: Limits.manifest))
            guard manifest.schema == 1, manifest.source == "swiftMac",
                  let record = manifest.files.first(where: { $0.kind == .records }) else { throw Failure.invalidArchive }
            let members = try validateMembers(manifest)
            let expected = Set(manifest.files.map(\.id)).union(["manifest.json"])
            guard Set(try FileManager.default.contentsOfDirectory(atPath: archive.path)) == expected else {
                throw Failure.invalidArchive
            }
            let records = try decoder().decode(Records.self, from: verifiedData(record, under: archive))
            guard records.schema == 1 else { throw Failure.invalidArchive }
            let rows = records.collections
            try validate(manifest, collections: rows)

            let files = FileManager.default
            let sessions = staging.appendingPathComponent("sessions", isDirectory: true)
            let attachments = staging.appendingPathComponent("attachments", isDirectory: true)
            try files.createDirectory(at: sessions, withIntermediateDirectories: false)
            try files.createDirectory(at: attachments, withIntermediateDirectories: false)
            var paths: [String: UUID] = [:]
            for asset in rows.audioAsset {
                let parts = try pathParts(asset.relativePath)
                guard let id = asset.fileID else { continue }
                if let existing = paths[asset.relativePath] {
                    guard existing == id else { throw Failure.invalidArchive }
                    continue
                }
                let output = parts.reduce(sessions) { $0.appendingPathComponent($1) }
                try files.createDirectory(at: output.deletingLastPathComponent(), withIntermediateDirectories: true)
                try verifiedCopy(members[id]!, under: archive, to: output)
                paths[asset.relativePath] = id
            }
            var restoredPaths: [UUID: String] = [:]
            for reply in rows.replyProposal {
                guard let id = reply.attachmentFileID, restoredPaths[id] == nil else { continue }
                let name = id.uuidString
                try verifiedCopy(members[id]!, under: archive, to: attachments.appendingPathComponent(name))
                restoredPaths[id] = destination.appendingPathComponent("attachments").appendingPathComponent(name).path
            }
            if let projects = manifest.files.first(where: { $0.kind == .projects }) {
                let state = try decoder().decode(ChatProjectsState.self, from: verifiedData(projects, under: archive))
                // The detached profile's sidecar uses the local Swift project format.
                try state.encoded().write(to: staging.appendingPathComponent("chat-projects.json"), options: .withoutOverwriting)
            }
            try restoreRecords(rows, members: members, attachments: restoredPaths, archive: archive, staging: staging)
        }
    }

    static var schema: Schema {
        Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self, SessionNote.self,
                TodoTask.self, TaskStep.self, ChatLogEntry.self, MemoryFact.self, ReplyProposal.self, ActionProposal.self])
    }

    static func offlineConfiguration(at destination: URL) -> ModelConfiguration {
        ModelConfiguration(schema: schema, url: destination.appendingPathComponent("arca.store"), cloudKitDatabase: .none)
    }

    private static func restoreRecords(_ rows: Collections, members: [UUID: Member], attachments: [UUID: String],
                                       archive: URL, staging: URL) throws {
        let container = try ModelContainer(for: schema, configurations: offlineConfiguration(at: staging))
        let context = ModelContext(container)
        context.autosaveEnabled = false
        func insert<T: PersistentModel, R: Identifiable>(_ rows: [R], make: (R) throws -> T) rethrows -> [UUID: T]
            where R.ID == UUID {
            try Dictionary(uniqueKeysWithValues: rows.map { row in
                let value = try make(row)
                context.insert(value)
                return (row.id, value)
            })
        }
        let speakers = insert(rows.speakerRecord) { $0.make() }
        let notes = insert(rows.sessionNote) { $0.make() }
        let audio = insert(rows.audioAsset) { $0.make() }
        let segments = insert(rows.storedSegment) { row in
            let value = row.make()
            value.speaker = row.speakerID.flatMap { speakers[$0] }
            return value
        }
        for row in rows.recordingSession {
            let value = row.make()
            context.insert(value)
            value.audioAssets = row.audioAssetIDs.compactMap { audio[$0] }
            value.segments = row.segmentIDs.compactMap { segments[$0] }
            value.note = row.noteID.flatMap { notes[$0] }
        }
        _ = insert(rows.todoTask) { $0.make() }
        _ = insert(rows.taskStep) { $0.make() }
        var images: [UUID: Data] = [:]
        for row in rows.chatLogEntry {
            if let id = row.imageFileID, images[id] == nil {
                guard let member = members[id], member.size <= Limits.records else { throw Failure.archiveTooLarge }
                images[id] = try verifiedData(member, under: archive)
            }
            context.insert(row.make(imageData: row.imageFileID.flatMap { images[$0] }))
        }
        _ = insert(rows.memoryFact) { $0.make() }
        _ = insert(rows.replyProposal) { $0.make(restoredAttachmentPath: $0.attachmentFileID.flatMap { attachments[$0] }) }
        _ = insert(rows.actionProposal) { $0.make() }
        try context.save()
    }

    private static func ids<T: PersistentModel, R: Identifiable>(_ values: [T], _ rows: [R]) -> [PersistentIdentifier: UUID]
        where R.ID == UUID {
        Dictionary(uniqueKeysWithValues: zip(values.map(\.persistentModelID), rows.map(\.id)))
    }

    private static func id<T: PersistentModel>(_ value: T, in ids: [PersistentIdentifier: UUID]) throws -> UUID {
        guard let id = ids[value.persistentModelID] else { throw Failure.incompleteSnapshot }
        return id
    }

    private static func encoder() -> JSONEncoder {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        encoder.dateEncodingStrategy = .millisecondsSince1970
        return encoder
    }

    private static func decoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .millisecondsSince1970
        return decoder
    }
}
#endif
