#if os(macOS)
import ArcaVoiceCore
import Foundation

extension MacHandoffArchive {
    static func readable(_ rows: Collections, projects: ChatProjectsState?) -> [Entry] {
        let audio = Dictionary(rows.audioAsset.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let transcript = Dictionary(rows.storedSegment.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let speakers = Dictionary(rows.speakerRecord.map { ($0.id, $0.name) }, uniquingKeysWith: { first, _ in first })
        let notes = Dictionary(rows.sessionNote.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let steps = Dictionary(grouping: rows.taskStep, by: \.taskUID)
        let meetings = rows.recordingSession.map { row in
            let note = row.noteID.flatMap { notes[$0] }
            let lines = row.segmentIDs.compactMap { transcript[$0] }.sorted { $0.start < $1.start }.map { segment in
                let speaker = segment.speakerID.flatMap { speakers[$0] } ?? segment.relaySpeakerName
                    ?? segment.speakerKey ?? segment.channelRaw
                return "[\(segment.start)s] \(speaker): \(segment.text)"
            }.joined(separator: "\n")
            let assets = row.audioAssetIDs.compactMap { audio[$0] }
            let unavailable = assets.filter { $0.fileID == nil }.map(\.relativePath).joined(separator: "\n")
            let text = sections([
                ("Participants", jsonText(row.participantsJSON)), ("Transcript", lines),
                ("Rough notes", note?.roughMarkdown), ("Notes", note?.enhancedMarkdown),
                ("Summary", note?.summaryMarkdown), ("Topics", jsonText(note?.relayTopicsJSON)),
                ("Decisions", jsonText(note?.decisionsJSON)), ("Action items", jsonText(note?.actionItemsJSON)),
                ("Unavailable local audio", unavailable),
            ])
            return Entry(id: row.id, kind: .meeting, title: row.title, text: text,
                         createdAt: row.createdAt, files: unique(assets.compactMap(\.fileID)))
        }
        let tasks = rows.todoTask.filter { $0.stateRaw != TaskState.trashed.rawValue }.map { row in
            let history = (steps[row.uid] ?? []).sorted { $0.at < $1.at }.map {
                "\($0.kindRaw): \($0.text)"
            }.joined(separator: "\n")
            let text = sections([("Details", row.detail), ("Status", row.stateRaw),
                                 ("Steps", history), ("Plan", row.planJSON), ("Result", row.resultMarkdown)])
            return Entry(id: row.id, kind: .task, title: row.title, text: text, createdAt: row.createdAt, files: [])
        }
        let conversations = Dictionary(grouping: rows.chatLogEntry, by: \.conversationId)
        let chats = conversations.keys.sorted().compactMap { id -> Entry? in
            let visible = (conversations[id] ?? []).filter { !$0.text.isEmpty || $0.imageFileID != nil }
            guard let first = visible.first else { return nil }
            let title = projects?.titles[id]?.title
                ?? visible.first(where: { $0.roleRaw == "user" }).map { String($0.text.prefix(100)) } ?? "Chat"
            let text = visible.map { "\($0.roleRaw): \($0.text)" }.joined(separator: "\n\n")
            return Entry(id: first.id, kind: .chat, title: title, text: text,
                         createdAt: first.createdAt, files: unique(visible.compactMap(\.imageFileID)))
        }
        let memories = rows.memoryFact.map { row in
            Entry(id: row.id, kind: .memory, title: String(row.text.prefix(100)),
                  text: row.text, createdAt: row.createdAt, files: [])
        }
        let replies = rows.replyProposal.map { row in
            let text = sections([("Original message", row.original), ("Draft reply", row.draft),
                                 ("Question", row.question), ("Status", row.stateRaw), ("Plan", row.planJSON),
                                 ("Unavailable attachment", row.missingAttachmentReason)])
            return Entry(id: row.id, kind: .proposal, title: row.subject ?? "Reply to \(row.author)", text: text,
                         createdAt: row.createdAt, files: [row.attachmentFileID].compactMap { $0 })
        }
        let actions = rows.actionProposal.map { row in
            let text = sections([("Summary", row.summary), ("Question", row.question), ("Status", row.stateRaw),
                                 ("Action details", row.payloadJSON), ("Plan", row.planJSON), ("Note", row.note)])
            return Entry(id: row.id, kind: .proposal, title: row.subject, text: text, createdAt: row.createdAt, files: [])
        }
        return meetings + tasks + chats + memories + replies + actions
    }

    private static func unique(_ ids: [UUID]) -> [UUID] {
        var seen = Set<UUID>()
        return ids.filter { seen.insert($0).inserted }
    }

    private static func sections(_ values: [(String, String?)]) -> String {
        values.compactMap { label, value in
            guard let value, !value.isEmpty else { return nil }
            return "\(label)\n\(value)"
        }.joined(separator: "\n\n")
    }

    private static func jsonText(_ data: Data?) -> String? {
        guard let data, let json = try? JSONSerialization.jsonObject(with: data),
              let formatted = try? JSONSerialization.data(withJSONObject: json, options: [.prettyPrinted, .sortedKeys]) else {
            return nil
        }
        return String(data: formatted, encoding: .utf8)
    }

    static func validateMembers(_ manifest: Manifest) throws -> [UUID: Member] {
        guard manifest.createdAt.timeIntervalSince1970.isFinite,
              !manifest.account.id.isEmpty,
              manifest.files.filter({ $0.kind == .records }).count == 1,
              manifest.files.filter({ $0.kind == .projects }).count <= 1 else { throw Failure.invalidArchive }
        guard manifest.entries.count <= Limits.itemCount, manifest.files.count <= Limits.itemCount,
              [manifest.account.id, manifest.account.name, manifest.account.email ?? ""]
                .allSatisfy({ $0.utf16.count <= Limits.accountFieldLength }) else { throw Failure.archiveTooLarge }
        var total: Int64 = 0
        var members: [UUID: Member] = [:]
        for member in manifest.files {
            guard let id = UUID(uuidString: member.id), member.id.uppercased() == id.uuidString,
                  members[id] == nil, member.size >= 0, member.name == displayName(member.name),
                  member.sha256.utf8.count == 64,
                  member.sha256.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }) else {
                throw Failure.invalidArchive
            }
            guard member.size <= member.sizeLimit else { throw Failure.archiveTooLarge }
            total += member.size
            guard total <= Limits.total else { throw Failure.archiveTooLarge }
            members[id] = member
        }
        let entryIDs = manifest.entries.map(\.id)
        guard Set(entryIDs).count == entryIDs.count else { throw Failure.invalidArchive }
        for entry in manifest.entries {
            guard entry.title.utf16.count <= Limits.titleLength, entry.text.utf16.count <= Limits.textLength else {
                throw Failure.archiveTooLarge
            }
            guard entry.createdAt.timeIntervalSince1970.isFinite, Set(entry.files).count == entry.files.count,
                  entry.files.allSatisfy({ members[$0]?.kind == .audio || members[$0]?.kind == .attachment }) else {
                throw Failure.invalidArchive
            }
        }
        return members
    }

    static func validate(_ manifest: Manifest, collections: Collections) throws {
        let members = try validateMembers(manifest)
        let rowIDs = collections.allIDs
        guard Set(rowIDs).count == rowIDs.count else { throw Failure.invalidArchive }
        let audioIDs = Set(collections.audioAsset.map(\.id))
        let segmentIDs = Set(collections.storedSegment.map(\.id))
        let noteIDs = Set(collections.sessionNote.map(\.id))
        let speakerIDs = Set(collections.speakerRecord.map(\.id))
        for row in collections.recordingSession {
            guard try pathParts(row.directoryName).count == 1 else { throw Failure.unsafePath }
            guard row.audioAssetIDs.allSatisfy(audioIDs.contains), row.segmentIDs.allSatisfy(segmentIDs.contains),
                  row.noteID.map(noteIDs.contains) ?? true else { throw Failure.invalidArchive }
        }
        guard collections.storedSegment.allSatisfy({ $0.speakerID.map(speakerIDs.contains) ?? true }) else {
            throw Failure.invalidArchive
        }
        var usedFiles = Set<UUID>()
        func use(_ id: UUID, kind: Member.Kind) throws {
            guard members[id]?.kind == kind else { throw Failure.invalidArchive }
            usedFiles.insert(id)
        }
        // A repeated source path must always have the same disposition.
        var knownAudio: [String: AudioAssetRow] = [:]
        for row in collections.audioAsset {
            _ = try pathParts(row.relativePath)
            if let known = knownAudio[row.relativePath], known.fileID != row.fileID { throw Failure.invalidArchive }
            knownAudio[row.relativePath] = row
            if let id = row.fileID {
                guard row.missingReason == nil else { throw Failure.invalidArchive }
                try use(id, kind: .audio)
            } else if row.missingReason?.isEmpty != false { throw Failure.invalidArchive }
        }
        for row in collections.chatLogEntry {
            if let id = row.imageFileID { try use(id, kind: .attachment) }
        }
        for row in collections.replyProposal {
            if let id = row.attachmentFileID {
                guard row.attachmentPath != nil, row.missingAttachmentReason == nil else { throw Failure.invalidArchive }
                try use(id, kind: .attachment)
            } else if row.attachmentPath != nil, row.missingAttachmentReason?.isEmpty != false {
                throw Failure.invalidArchive
            }
        }
        let assetIDs = members.filter { $0.value.kind == .audio || $0.value.kind == .attachment }.keys
        guard usedFiles == Set(assetIDs) else { throw Failure.invalidArchive }
    }
}
#endif
