#if os(macOS)
import ArcaVoiceCore
import Foundation
import SwiftData

// These are archive DTOs, not another SwiftData schema. Keep their v1 keys stable.
extension MacHandoffArchive {
    struct Records: Codable {
        let schema: Int
        let collections: Collections
    }

    struct Collections: Codable {
        let recordingSession: [RecordingSessionRow]
        let audioAsset: [AudioAssetRow]
        let storedSegment: [StoredSegmentRow]
        let speakerRecord: [SpeakerRecordRow]
        let sessionNote: [SessionNoteRow]
        let todoTask: [TodoTaskRow]
        let taskStep: [TaskStepRow]
        let chatLogEntry: [ChatLogEntryRow]
        let memoryFact: [MemoryFactRow]
        let replyProposal: [ReplyProposalRow]
        let actionProposal: [ActionProposalRow]

        enum CodingKeys: String, CodingKey {
            case recordingSession = "RecordingSession"
            case audioAsset = "AudioAsset"
            case storedSegment = "StoredSegment"
            case speakerRecord = "SpeakerRecord"
            case sessionNote = "SessionNote"
            case todoTask = "TodoTask"
            case taskStep = "TaskStep"
            case chatLogEntry = "ChatLogEntry"
            case memoryFact = "MemoryFact"
            case replyProposal = "ReplyProposal"
            case actionProposal = "ActionProposal"
        }

        var allIDs: [UUID] {
            [
                recordingSession.map(\.id),
                audioAsset.map(\.id),
                storedSegment.map(\.id),
                speakerRecord.map(\.id),
                sessionNote.map(\.id),
                todoTask.map(\.id),
                taskStep.map(\.id),
                chatLogEntry.map(\.id),
                memoryFact.map(\.id),
                replyProposal.map(\.id),
                actionProposal.map(\.id),
            ].flatMap { $0 }
        }
    }

    struct RecordingSessionRow: Codable, Identifiable {
        let id: UUID
        let title: String
        let createdAt: Date
        let stateRaw: String
        let sourceRaw: String
        let duration: Double
        let directoryName: String
        let processingError: String?
        let qualityPassPending: Bool
        let meetingApp: String?
        let participantsJSON: Data?
        let locallyAuthoredForSharing: Bool?
        let meetingLibraryOriginHost: String?
        let updatedAt: Date
        let audioAssetIDs: [UUID]
        let segmentIDs: [UUID]
        let noteID: UUID?

        init(id: UUID, _ value: RecordingSession, audioAssetIDs: [UUID], segmentIDs: [UUID], noteID: UUID?) {
            self.id = id
            title = value.title
            createdAt = value.createdAt
            stateRaw = value.stateRaw
            sourceRaw = value.sourceRaw
            duration = value.duration
            directoryName = value.directoryName
            processingError = value.processingError
            qualityPassPending = value.qualityPassPending
            meetingApp = value.meetingApp
            participantsJSON = value.participantsJSON
            locallyAuthoredForSharing = value.locallyAuthoredForSharing
            meetingLibraryOriginHost = value.meetingLibraryOriginHost
            updatedAt = value.updatedAt
            self.audioAssetIDs = audioAssetIDs
            self.segmentIDs = segmentIDs
            self.noteID = noteID
        }

        func make() -> RecordingSession {
            let value = RecordingSession(title: title, source: .voiceMemo, directoryName: directoryName, createdAt: createdAt)
            value.stateRaw = stateRaw
            value.sourceRaw = sourceRaw
            value.duration = duration
            value.processingError = processingError
            value.qualityPassPending = qualityPassPending
            value.meetingApp = meetingApp
            value.participantsJSON = participantsJSON
            value.locallyAuthoredForSharing = locallyAuthoredForSharing
            value.meetingLibraryOriginHost = meetingLibraryOriginHost
            value.updatedAt = updatedAt
            return value
        }
    }

    struct AudioAssetRow: Codable, Identifiable {
        let id: UUID
        let channelRaw: String
        let relativePath: String
        let duration: Double
        let fileID: UUID?
        let missingReason: String?

        init(id: UUID, _ value: AudioAsset, fileID: UUID?, missingReason: String?) {
            self.id = id
            channelRaw = value.channelRaw
            relativePath = value.relativePath
            duration = value.duration
            self.fileID = fileID
            self.missingReason = missingReason
        }

        func make() -> AudioAsset {
            let value = AudioAsset(channel: .mixed, relativePath: relativePath, duration: duration)
            value.channelRaw = channelRaw
            return value
        }
    }

    struct StoredSegmentRow: Codable, Identifiable {
        let id: UUID
        let text: String
        let start: Double
        let end: Double
        let channelRaw: String
        let speakerKey: String?
        let relaySpeakerName: String?
        let isFinal: Bool
        let speakerID: UUID?

        init(id: UUID, _ value: StoredSegment, speakerID: UUID?) {
            self.id = id
            text = value.text
            start = value.start
            end = value.end
            channelRaw = value.channelRaw
            speakerKey = value.speakerKey
            relaySpeakerName = value.relaySpeakerName
            isFinal = value.isFinal
            self.speakerID = speakerID
        }

        func make() -> StoredSegment {
            let value = StoredSegment(text: text, start: start, end: end, channel: .mixed, speakerKey: speakerKey, isFinal: isFinal)
            value.channelRaw = channelRaw
            value.relaySpeakerName = relaySpeakerName
            return value
        }
    }

    struct SpeakerRecordRow: Codable, Identifiable {
        let id: UUID
        let name: String
        let colorHex: String
        let email: String?
        let embeddingData: Data?

        init(id: UUID, _ value: SpeakerRecord) {
            self.id = id
            name = value.name
            colorHex = value.colorHex
            email = value.email
            embeddingData = value.embeddingData
        }

        func make() -> SpeakerRecord {
            let value = SpeakerRecord(name: name, colorHex: colorHex, email: email, embeddingData: embeddingData)
            return value
        }
    }

    struct SessionNoteRow: Codable, Identifiable {
        let id: UUID
        let roughMarkdown: String
        let enhancedMarkdown: String?
        let summaryMarkdown: String?
        let relayTopicsJSON: Data?
        let decisionsJSON: Data?
        let actionItemsJSON: Data?
        let memoryExtractedAt: Date?
        let summaryEmailedAt: Date?
        let sharedAt: Date?
        let sharedNeedsReconciliation: Bool
        let locallyClaimedForSharingAt: Date?
        let sharedTo: String?
        let sharedSlackChannel: String?
        let sharedReceipts: String?

        init(id: UUID, _ value: SessionNote) {
            self.id = id
            roughMarkdown = value.roughMarkdown
            enhancedMarkdown = value.enhancedMarkdown
            summaryMarkdown = value.summaryMarkdown
            relayTopicsJSON = value.relayTopicsJSON
            decisionsJSON = value.decisionsJSON
            actionItemsJSON = value.actionItemsJSON
            memoryExtractedAt = value.memoryExtractedAt
            summaryEmailedAt = value.summaryEmailedAt
            sharedAt = value.sharedAt
            sharedNeedsReconciliation = value.sharedNeedsReconciliation
            locallyClaimedForSharingAt = value.locallyClaimedForSharingAt
            sharedTo = value.sharedTo
            sharedSlackChannel = value.sharedSlackChannel
            sharedReceipts = value.sharedReceipts
        }

        func make() -> SessionNote {
            let value = SessionNote(roughMarkdown: roughMarkdown)
            value.enhancedMarkdown = enhancedMarkdown
            value.summaryMarkdown = summaryMarkdown
            value.relayTopicsJSON = relayTopicsJSON
            value.decisionsJSON = decisionsJSON
            value.actionItemsJSON = actionItemsJSON
            value.memoryExtractedAt = memoryExtractedAt
            value.summaryEmailedAt = summaryEmailedAt
            value.sharedAt = sharedAt
            value.sharedNeedsReconciliation = sharedNeedsReconciliation
            value.locallyClaimedForSharingAt = locallyClaimedForSharingAt
            value.sharedTo = sharedTo
            value.sharedSlackChannel = sharedSlackChannel
            value.sharedReceipts = sharedReceipts
            return value
        }
    }

    struct TodoTaskRow: Codable, Identifiable {
        let id: UUID
        let uid: UUID
        let title: String
        let detail: String
        let createdAt: Date
        let updatedAt: Date
        let stateRaw: String
        let actionKindRaw: String
        let urgencyRaw: String
        let autonomyRationale: String
        let resultMarkdown: String?
        let sourceRaw: String
        let dueAt: Date?
        let planJSON: String?

        init(id: UUID, _ value: TodoTask) {
            self.id = id
            uid = value.uid
            title = value.title
            detail = value.detail
            createdAt = value.createdAt
            updatedAt = value.updatedAt
            stateRaw = value.stateRaw
            actionKindRaw = value.actionKindRaw
            urgencyRaw = value.urgencyRaw
            autonomyRationale = value.autonomyRationale
            resultMarkdown = value.resultMarkdown
            sourceRaw = value.sourceRaw
            dueAt = value.dueAt
            planJSON = value.planJSON
        }

        func make() -> TodoTask {
            let value = TodoTask(title: title, detail: detail, autonomyRationale: autonomyRationale, source: sourceRaw, createdAt: createdAt)
            value.uid = uid
            value.updatedAt = updatedAt
            value.stateRaw = stateRaw
            value.actionKindRaw = actionKindRaw
            value.urgencyRaw = urgencyRaw
            value.resultMarkdown = resultMarkdown
            value.dueAt = dueAt
            value.planJSON = planJSON
            return value
        }
    }

    struct TaskStepRow: Codable, Identifiable {
        let id: UUID
        let taskUID: UUID
        let at: Date
        let text: String
        let kindRaw: String

        init(id: UUID, _ value: TaskStep) {
            self.id = id
            taskUID = value.taskUID
            at = value.at
            text = value.text
            kindRaw = value.kindRaw
        }

        func make() -> TaskStep {
            let value = TaskStep(taskUID: taskUID, text: text, at: at)
            value.kindRaw = kindRaw
            return value
        }
    }

    struct ChatLogEntryRow: Codable, Identifiable {
        let id: UUID
        let roleRaw: String
        let text: String
        let createdAt: Date
        let conversationId: String
        let projectName: String?
        let libraryMessageID: String?
        let libraryThreadID: String?
        let taskUIDs: String?
        let imageFileID: UUID?

        init(id: UUID, _ value: ChatLogEntry, imageFileID: UUID?) {
            self.id = id
            roleRaw = value.roleRaw
            text = value.text
            createdAt = value.createdAt
            conversationId = value.conversationId
            projectName = value.projectName
            libraryMessageID = value.libraryMessageID
            libraryThreadID = value.libraryThreadID
            taskUIDs = value.taskUIDs
            self.imageFileID = imageFileID
        }

        func make(imageData: Data?) -> ChatLogEntry {
            let value = ChatLogEntry(role: roleRaw, text: text, conversationId: conversationId, projectName: projectName, imageData: imageData, createdAt: createdAt)
            value.libraryMessageID = libraryMessageID
            value.libraryThreadID = libraryThreadID
            value.taskUIDs = taskUIDs
            return value
        }
    }

    struct MemoryFactRow: Codable, Identifiable {
        let id: UUID
        let text: String
        let createdAt: Date
        let kindRaw: String
        let sourceRaw: String

        init(id: UUID, _ value: MemoryFact) {
            self.id = id
            text = value.text
            createdAt = value.createdAt
            kindRaw = value.kindRaw
            sourceRaw = value.sourceRaw
        }

        func make() -> MemoryFact {
            let value = MemoryFact(text: text, kind: kindRaw, source: sourceRaw, createdAt: createdAt)
            return value
        }
    }

    struct ReplyProposalRow: Codable, Identifiable {
        let id: UUID
        let uid: UUID
        let sourceRaw: String
        let channel: String
        let threadTs: String
        let author: String
        let original: String
        let draft: String
        let subject: String?
        let question: String?
        let attachmentPath: String?
        let attachmentName: String?
        let routine: Bool
        let autoSent: Bool
        let stateRaw: String
        let createdAt: Date
        let sentAt: Date?
        let planJSON: String?
        let attachmentFileID: UUID?
        let missingAttachmentReason: String?

        init(id: UUID, _ value: ReplyProposal, attachmentFileID: UUID?, missingAttachmentReason: String?) {
            self.id = id
            uid = value.uid
            sourceRaw = value.sourceRaw
            channel = value.channel
            threadTs = value.threadTs
            author = value.author
            original = value.original
            draft = value.draft
            subject = value.subject
            question = value.question
            attachmentPath = value.attachmentPath
            attachmentName = value.attachmentName
            routine = value.routine
            autoSent = value.autoSent
            stateRaw = value.stateRaw
            createdAt = value.createdAt
            sentAt = value.sentAt
            planJSON = value.planJSON
            self.attachmentFileID = attachmentFileID
            self.missingAttachmentReason = missingAttachmentReason
        }

        func make(restoredAttachmentPath: String?) -> ReplyProposal {
            let value = ReplyProposal(source: sourceRaw, channel: channel, threadTs: threadTs, author: author, original: original, draft: draft)
            value.uid = uid
            value.subject = subject
            value.question = question
            value.attachmentPath = restoredAttachmentPath
            value.attachmentName = attachmentName
            value.routine = routine
            value.autoSent = autoSent
            value.stateRaw = stateRaw
            value.createdAt = createdAt
            value.sentAt = sentAt
            value.planJSON = planJSON
            return value
        }
    }

    struct ActionProposalRow: Codable, Identifiable {
        let id: UUID
        let uid: UUID
        let kindRaw: String
        let sourceRaw: String
        let sender: String
        let subject: String
        let summary: String
        let question: String
        let payloadJSON: String
        let stateRaw: String
        let createdAt: Date
        let resolvedAt: Date?
        let note: String?
        let planJSON: String?

        init(id: UUID, _ value: ActionProposal) {
            self.id = id
            uid = value.uid
            kindRaw = value.kindRaw
            sourceRaw = value.sourceRaw
            sender = value.sender
            subject = value.subject
            summary = value.summary
            question = value.question
            payloadJSON = value.payloadJSON
            stateRaw = value.stateRaw
            createdAt = value.createdAt
            resolvedAt = value.resolvedAt
            note = value.note
            planJSON = value.planJSON
        }

        func make() -> ActionProposal {
            let value = ActionProposal(kind: kindRaw, source: sourceRaw, sender: sender, subject: subject, summary: summary, question: question, payloadJSON: payloadJSON)
            value.uid = uid
            value.stateRaw = stateRaw
            value.createdAt = createdAt
            value.resolvedAt = resolvedAt
            value.note = note
            value.planJSON = planJSON
            return value
        }
    }
}
#endif
