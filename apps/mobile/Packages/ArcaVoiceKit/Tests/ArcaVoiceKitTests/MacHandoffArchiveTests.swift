#if os(macOS)
import ArcaVoiceCore
import Foundation
import SwiftData
import Testing
@testable import Store

@Suite @MainActor
struct MacHandoffArchiveTests {
    private let time = Date(timeIntervalSince1970: 1_700_000_000.125)
    private let account = MacHandoffArchive.Account(id: "fixture", name: "Synthetic Swift Account", email: "fixture@example.invalid")
    private let audioBytes = Data("synthetic microphone bytes\n".utf8)
    private let imageBytes = Data([0xFF, 0xD8, 0xFF, 0xD9])
    private let attachmentBytes = Data("synthetic test attachment\n".utf8)
    private let audioPath = "fixture-meeting/audio.caf"
    private let taskID = UUID(uuidString: "6508CA5E-2860-4340-9D79-3993A9F63504")!

    @Test func archiveAndRestoreAllCollections() throws {
        let root = try scratch()
        defer { try? FileManager.default.removeItem(at: root) }
        let archive = root.appendingPathComponent("archive")
        let projects = try seedAndExport(to: archive, inputs: root.appendingPathComponent("inputs"))
        let manifest = try decodeManifest(at: archive)
        #expect(manifest.schema == 1)
        #expect(manifest.source == "swiftMac")
        #expect(manifest.account.id == account.id)
        #expect(manifest.createdAt == time)
        #expect(Set(manifest.entries.map(\.kind)) == [.meeting, .task, .chat, .memory, .proposal])
        #expect(manifest.entries.count == 6)
        let meeting = try #require(manifest.entries.first { $0.kind == .meeting })
        #expect(meeting.files.count == 1)
        for needle in ["Synthetic transcript", "Kira Synthetic", "Synthetic rough notes", "Synthetic decision", "Synthetic action", "missing.caf"] {
            #expect(meeting.text.contains(needle))
        }
        let task = try #require(manifest.entries.first { $0.kind == .task })
        #expect(task.text.contains("Synthetic logged task step"))
        let chat = try #require(manifest.entries.first { $0.kind == .chat })
        #expect(chat.title == "Synthetic chat title")
        #expect(chat.text.contains("Synthetic assistant turn"))
        #expect(chat.files.count == 1)
        try verifyRestoredCopy(archive: archive, to: root.appendingPathComponent("offline"), projects: projects)
    }

    @Test func maliciousOrCorruptInputLeavesNoDestination() throws {
        let root = try scratch()
        defer { try? FileManager.default.removeItem(at: root) }
        let archive = root.appendingPathComponent("archive")
        _ = try seedAndExport(to: archive, inputs: root.appendingPathComponent("inputs"))
        let manifestURL = archive.appendingPathComponent("manifest.json")
        let data = try Data(contentsOf: manifestURL)
        var json = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let manifest = try decodeManifest(at: archive)
        let media = try #require(manifest.files.first { $0.kind == .audio })
        let audio = archive.appendingPathComponent(media.id)
        let destination = root.appendingPathComponent("untouched")
        let files = FileManager.default

        try files.removeItem(at: audio)
        #expect(throws: (any Error).self) { try MacHandoffArchive.restore(from: archive, to: destination) }
        #expect(!files.fileExists(atPath: destination.path))
        try files.createSymbolicLink(at: audio, withDestinationURL: root.appendingPathComponent("inputs/sessions/\(audioPath)"))
        #expect(throws: MacHandoffArchive.Failure.unsafePath) {
            try MacHandoffArchive.restore(from: archive, to: destination)
        }
        try files.removeItem(at: audio)
        try Data(repeating: 0, count: audioBytes.count).write(to: audio)
        #expect(throws: MacHandoffArchive.Failure.invalidArchive) {
            try MacHandoffArchive.restore(from: archive, to: destination)
        }
        try audioBytes.write(to: audio)
        let manifestFiles = try #require(json["files"] as? [[String: Any]])
        json["files"] = manifestFiles + [manifestFiles[0]]
        try JSONSerialization.data(withJSONObject: json).write(to: manifestURL)
        #expect(throws: MacHandoffArchive.Failure.invalidArchive) {
            try MacHandoffArchive.restore(from: archive, to: destination)
        }
        json["files"] = manifestFiles
        json["schema"] = 2
        try JSONSerialization.data(withJSONObject: json).write(to: manifestURL)
        #expect(throws: MacHandoffArchive.Failure.invalidArchive) {
            try MacHandoffArchive.restore(from: archive, to: destination)
        }
        #expect(!files.fileExists(atPath: destination.path))

        let oversizedManifest = try FileHandle(forWritingTo: manifestURL)
        try oversizedManifest.truncate(atOffset: UInt64(MacHandoffArchive.Limits.manifest + 1))
        try oversizedManifest.close()
        #expect(throws: MacHandoffArchive.Failure.archiveTooLarge) {
            try MacHandoffArchive.restore(from: archive, to: destination)
        }
        #expect(!files.fileExists(atPath: destination.path))
        try data.write(to: manifestURL)
        try files.createDirectory(at: destination, withIntermediateDirectories: false)
        let marker = destination.appendingPathComponent("existing")
        try Data("keep me".utf8).write(to: marker)
        #expect(throws: MacHandoffArchive.Failure.destinationExists) {
            try MacHandoffArchive.restore(from: archive, to: destination)
        }
        #expect(try String(contentsOf: marker, encoding: .utf8) == "keep me")
    }

    @Test func exportRejectsUnsafeSourcePathAndExistingDestination() throws {
        let root = try scratch()
        defer { try? FileManager.default.removeItem(at: root) }
        let context = try ModelContext(memoryContainer())
        let asset = AudioAsset(channel: .microphone, relativePath: "../private.caf", duration: 1)
        context.insert(asset)
        let output = root.appendingPathComponent("archive")
        #expect(throws: MacHandoffArchive.Failure.unsafePath) {
            try MacHandoffArchive.export(context: context, account: account, sessions: root,
                                         attachmentVault: nil, projects: nil, to: output)
        }
        #expect(!FileManager.default.fileExists(atPath: output.path))
        asset.relativePath = "redirect.caf"
        let target = root.appendingPathComponent("private.caf")
        try Data("private synthetic target".utf8).write(to: target)
        try FileManager.default.createSymbolicLink(at: root.appendingPathComponent(asset.relativePath), withDestinationURL: target)
        #expect(throws: MacHandoffArchive.Failure.unsafePath) {
            try MacHandoffArchive.export(context: context, account: account, sessions: root,
                                         attachmentVault: nil, projects: nil, to: output)
        }
        try FileManager.default.createDirectory(at: output, withIntermediateDirectories: false)
        #expect(throws: MacHandoffArchive.Failure.destinationExists) {
            try MacHandoffArchive.export(context: context, account: account, sessions: root,
                                         attachmentVault: nil, projects: nil, to: output)
        }
    }

    @Test func pausePersistsAndRefusesNewRequestsForOnlyThatAccount() async throws {
        let name = "arca.handoff.fixture.\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let pause = MacHandoffRelayPause(defaults: defaults)
        let (started, noteStarted) = AsyncStream.makeStream(of: Void.self)
        let (release, allowFinish) = AsyncStream.makeStream(of: Void.self)
        let inFlight = Task {
            try await pause.whileActive(account: "one") {
                noteStarted.yield(())
                var next = release.makeAsyncIterator()
                await next.next()
                return 6
            }
        }
        var next = started.makeAsyncIterator()
        await next.next()
        pause.setPaused(true, account: "one")
        #expect(MacHandoffRelayPause(defaults: defaults).isPaused(account: "one"))
        #expect(!pause.isPaused(account: "two"))
        await #expect(throws: CancellationError.self) {
            try await pause.whileActive(account: "one") { _ = Issue.record("Started a request during pause") }
        }
        #expect(try await pause.whileActive(account: "two") { 5 } == 5)
        let drain = Task { await pause.waitForIdle(account: "one") }
        allowFinish.yield(())
        #expect(try await inFlight.value == 6)
        await drain.value
        pause.setPaused(false, account: "one")
        #expect(try await pause.whileActive(account: "one") { 7 } == 7)
    }

    @Test func emitDeterministicSyntheticFixtureWhenRequested() throws {
        guard let output = ProcessInfo.processInfo.environment["ARCA_TEST_HANDOFF_OUTPUT"] else { return }
        let outputURL = URL(fileURLWithPath: output, isDirectory: true)
        let inputs = outputURL.deletingLastPathComponent().appendingPathComponent(".\(outputURL.lastPathComponent)-fixture-inputs")
        #expect(!FileManager.default.fileExists(atPath: outputURL.path))
        try FileManager.default.createDirectory(at: inputs, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: inputs) }
        _ = try seedAndExport(to: outputURL, inputs: inputs)
    }

    @Test func restoreSyntheticFixtureAfterElectronExportWhenRequested() throws {
        guard let input = ProcessInfo.processInfo.environment["ARCA_TEST_HANDOFF_INPUT"] else { return }
        let root = try scratch()
        defer { try? FileManager.default.removeItem(at: root) }
        let archive = URL(fileURLWithPath: input, isDirectory: true)
        #expect(try decodeManifest(at: archive).account.id == account.id)
        try verifyRestoredCopy(archive: archive, to: root.appendingPathComponent("restored"), projects: fixtureProjects())
    }

    private func fixtureProjects() -> ChatProjectsState {
        ChatProjectsState(
            projects: ["fixture-project": .init(id: "fixture-project", name: "Fixture Project", createdAt: time, updatedAt: time, editedBy: "fixture")],
            placements: ["fixture-chat": .init(projectId: "fixture-project", source: .manual, updatedAt: time, editedBy: "fixture")],
            titles: ["fixture-chat": .init(title: "Synthetic chat title", source: .manual, updatedAt: time, editedBy: "fixture")])
    }

    private func seedAndExport(to archive: URL, inputs: URL) throws -> ChatProjectsState {
        let context = try ModelContext(memoryContainer())
        let sessions = inputs.appendingPathComponent("sessions")
        let vault = inputs.appendingPathComponent("vault")
        let audio = sessions.appendingPathComponent(audioPath)
        try FileManager.default.createDirectory(at: audio.deletingLastPathComponent(), withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: vault, withIntermediateDirectories: true)
        try audioBytes.write(to: audio)
        let attachment = vault.appendingPathComponent("synthetic.pdf")
        try attachmentBytes.write(to: attachment)
        try Data("never exported".utf8).write(to: vault.appendingPathComponent("unrelated.pdf"))

        let session = RecordingSession(title: "Synthetic meeting", source: .macMeeting, directoryName: "fixture-meeting", createdAt: time)
        session.state = .ready
        session.duration = 14.25
        session.processingError = "Historical fixture error"
        session.qualityPassPending = true
        session.meetingApp = "FixtureApp"
        session.participants = [.init(name: "Kira Synthetic", email: "kira@example.invalid")]
        session.locallyAuthoredForSharing = true
        session.meetingLibraryOriginHost = "fixture-host"
        session.updatedAt = time.addingTimeInterval(24)
        session.audioAssets = [AudioAsset(channel: .microphone, relativePath: audioPath, duration: 14.25),
                               AudioAsset(channel: .systemAudio, relativePath: "fixture-meeting/missing.caf", duration: 14.25)]
        let speaker = SpeakerRecord(name: "Kira Synthetic", colorHex: "aaaaaa", email: "kira@example.invalid", embeddingData: Data([0x22, 0x33]))
        let segment = StoredSegment(text: "Synthetic transcript", start: 1.25, end: 2.5, channel: .microphone, speakerKey: "key", isFinal: true)
        segment.relaySpeakerName = "Previous fixture label"
        segment.speaker = speaker
        session.segments = [segment]
        let note = SessionNote(roughMarkdown: "Synthetic rough notes")
        note.enhancedMarkdown = "Synthetic enhanced notes"
        note.summaryMarkdown = "Synthetic summary"
        note.relayTopicsJSON = Data(#"[{"title":"Synthetic topic"}]"#.utf8)
        note.decisionsJSON = Data(#"["Synthetic decision"]"#.utf8)
        note.actionItemsJSON = Data(#"[{"text":"Synthetic action"}]"#.utf8)
        note.memoryExtractedAt = time
        note.summaryEmailedAt = time
        note.sharedAt = time
        note.sharedNeedsReconciliation = true
        note.locallyClaimedForSharingAt = time
        note.sharedTo = "fictional@example.invalid"
        note.sharedSlackChannel = "fixture-only"
        note.sharedReceipts = "fake-receipt"
        session.note = note
        context.insert(session)
        context.insert(SpeakerRecord(name: "Orphan speaker", colorHex: "ffffff"))
        context.insert(StoredSegment(text: "Orphan segment", start: 9, end: 10, channel: .microphone))
        context.insert(SessionNote(roughMarkdown: "Orphan note"))
        context.insert(AudioAsset(channel: .mixed, relativePath: "orphan/missing.caf", duration: 0))

        let task = TodoTask(title: "Synthetic task", detail: "Fixture details", actionKind: .send,
                            autonomyRationale: "Fixture rationale", source: "arca:fixture", createdAt: time)
        task.uid = taskID
        task.state = .running
        task.urgency = .today
        task.dueAt = time.addingTimeInterval(300)
        task.updatedAt = time.addingTimeInterval(50)
        task.resultMarkdown = "Fixture result"
        task.planJSON = #"[{"text":"Synthetic task plan"}]"#
        context.insert(task)
        context.insert(TaskStep(taskUID: taskID, text: "Synthetic logged task step", kind: .sending, at: time))
        let noTask = UUID(uuidString: "6508CA5E-2860-4340-9D79-3993A9F63505")!
        context.insert(TaskStep(taskUID: noTask, text: "Orphan step", at: time.addingTimeInterval(1)))
        let chat = ChatLogEntry(role: "user", text: "Synthetic user turn", conversationId: "fixture-chat", projectName: "Fixture project",
                                imageData: imageBytes, taskUIDs: [taskID], createdAt: time)
        chat.libraryMessageID = "fixture-message"
        chat.libraryThreadID = "fixture-thread"
        context.insert(chat)
        context.insert(ChatLogEntry(role: "assistant", text: "Synthetic assistant turn", conversationId: "fixture-chat", createdAt: time.addingTimeInterval(1)))
        context.insert(MemoryFact(text: "Synthetic memory", kind: "preference", source: "manual", createdAt: time))

        let reply = ReplyProposal(source: "gmail", channel: "reply@example.invalid", threadTs: "fixture-thread", author: "Fictional",
                                  original: "Synthetic original message", draft: "Synthetic historical reply")
        reply.uid = UUID(uuidString: "6508CA5E-2860-4340-9D79-3993A9F63506")!
        reply.createdAt = time
        reply.sentAt = time.addingTimeInterval(40)
        reply.subject = "Synthetic reply subject"
        reply.question = "Synthetic reply question"
        reply.attachmentPath = attachment.path
        reply.attachmentName = "synthetic.pdf"
        reply.routine = true
        reply.autoSent = true
        reply.stateRaw = "sent"
        reply.planJSON = #"[{"text":"Synthetic historic reply plan"}]"#
        context.insert(reply)
        let action = ActionProposal(kind: "calendar", source: "gmail", sender: "Synthetic sender", subject: "Synthetic action subject",
                                    summary: "Synthetic action summary", question: "Synthetic action question", payloadJSON: "{}")
        action.uid = UUID(uuidString: "6508CA5E-2860-4340-9D79-3993A9F63507")!
        action.createdAt = time
        action.resolvedAt = time.addingTimeInterval(45)
        action.stateRaw = "accepted"
        action.note = "Historical fixture note"
        action.planJSON = #"[{"text":"Synthetic historic action plan"}]"#
        context.insert(action)
        try context.save()
        let projects = fixtureProjects()
        var lastID: Int = 0
        try MacHandoffArchive.export(context: context, account: account, sessions: sessions, attachmentVault: vault,
                                     projects: projects, to: archive, now: time, makeID: {
            lastID += 1
            return UUID(uuidString: "00000000-0000-4000-8000-\(String(format: "%012d", lastID))")!
        })
        return projects
    }

    private func verifyRestoredCopy(archive: URL, to destination: URL, projects: ChatProjectsState) throws {
        try MacHandoffArchive.restore(from: archive, to: destination)
        let container = try ModelContainer(for: MacHandoffArchive.schema, configurations: MacHandoffArchive.offlineConfiguration(at: destination))
        let context = container.mainContext
        let session = try #require(context.fetch(FetchDescriptor<RecordingSession>()).first)
        #expect(session.createdAt == time)
        #expect(session.updatedAt == time.addingTimeInterval(24))
        #expect(session.audioAssets.count == 2)
        #expect(session.segments.count == 1)
        #expect(session.segments.first?.speaker?.name == "Kira Synthetic")
        #expect(session.segments.first?.speaker?.embeddingData == Data([0x22, 0x33]))
        #expect(session.participants.first?.email == "kira@example.invalid")
        #expect(session.note?.sharedReceipts == "fake-receipt")
        #expect(session.note?.sharedNeedsReconciliation == true)
        #expect(session.qualityPassPending)
        #expect(try context.fetchCount(FetchDescriptor<SpeakerRecord>()) == 2)
        #expect(try context.fetchCount(FetchDescriptor<StoredSegment>()) == 2)
        #expect(try context.fetchCount(FetchDescriptor<SessionNote>()) == 2)
        #expect(try context.fetchCount(FetchDescriptor<AudioAsset>()) == 3)
        #expect(try context.fetchCount(FetchDescriptor<TaskStep>()) == 2)
        let task = try #require(context.fetch(FetchDescriptor<TodoTask>()).first)
        #expect(task.uid == taskID)
        #expect(task.state == .running)
        #expect(task.dueAt == time.addingTimeInterval(300))
        let chats = try context.fetch(FetchDescriptor<ChatLogEntry>())
        #expect(chats.count == 2)
        #expect(chats.first(where: { $0.roleRaw == "user" })?.imageData == imageBytes)
        #expect(chats.first(where: { $0.roleRaw == "user" })?.taskIDs == [taskID])
        #expect(try context.fetch(FetchDescriptor<MemoryFact>()).first?.kindRaw == "preference")
        let reply = try #require(context.fetch(FetchDescriptor<ReplyProposal>()).first)
        let restoredAttachment = try #require(reply.attachmentPath)
        #expect(restoredAttachment.hasPrefix(destination.appendingPathComponent("attachments").path + "/"))
        #expect(try Data(contentsOf: URL(fileURLWithPath: restoredAttachment)) == attachmentBytes)
        #expect(reply.autoSent)
        #expect(try context.fetch(FetchDescriptor<ActionProposal>()).first?.stateRaw == "accepted")
        #expect(try Data(contentsOf: destination.appendingPathComponent("sessions/\(audioPath)")) == audioBytes)
        #expect(!FileManager.default.fileExists(atPath: destination.appendingPathComponent("sessions/fixture-meeting/missing.caf").path))
        let projectsData = try Data(contentsOf: destination.appendingPathComponent("chat-projects.json"))
        #expect(try ChatProjectsState.decoded(from: projectsData) == projects)
    }

    private func decodeManifest(at archive: URL) throws -> MacHandoffArchive.Manifest {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .millisecondsSince1970
        return try decoder.decode(MacHandoffArchive.Manifest.self, from: Data(contentsOf: archive.appendingPathComponent("manifest.json")))
    }

    private func memoryContainer() throws -> ModelContainer {
        let schema = MacHandoffArchive.schema
        return try ModelContainer(for: schema,
                                  configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true, cloudKitDatabase: .none))
    }

    private func scratch() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("arca-handoff-fixture-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        return folder
    }
}
#endif
