import ArcaVoiceKit
import Foundation
import SwiftData
import Testing

@Suite @MainActor struct MeetingLibrarySyncTests {
    @Test func reconnectConvergesOfflineChangesWithoutUploadingAudioOrEchoing() async throws {
        typealias Object = MeetingLibrarySync.Object
        let schema = Schema([RecordingSession.self, SessionNote.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self])
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let container = try ModelContainer(for: schema, configurations: ModelConfiguration(schema: schema, url: folder.appendingPathComponent("library.store")))
        let phone = RecordingSession(title: "Phone fixture", source: .voiceMemo)
        phone.state = .ready
        phone.participants = [MeetingParticipant(name: "Mina")]
        phone.note = SessionNote(roughMarkdown: "Project Cedar")
        phone.segments = [StoredSegment(text: String(repeating: "synthetic ", count: 24000), start: 1, end: 10, channel: .microphone)]
        phone.audioAssets = [AudioAsset(channel: .microphone, relativePath: "private/audio.m4a", duration: 10)]
        container.mainContext.insert(phone)
        try container.mainContext.save()
        let context = ModelContext(container)
        let local = try #require(context.fetch(FetchDescriptor<RecordingSession>()).first)
        let phoneID = local.directoryName
        let macID = UUID().uuidString
        let scope = UUID().uuidString
        var mac: Object = ["uid":macID,"title":"Mac fixture","createdAt":1000,"updatedAt":1000,"sourceRaw":"macMeeting",
                           "stateRaw":"ready","duration":3,"segments":[],"participants":[],"summaryMarkdown":"Mac project notes"]
        var remote: [String:(String,Data)] = [macID:("1",try JSONSerialization.data(withJSONObject: mac))]
        var puts = 0, gets = 0, staging = Data()
        func exchange(_ q: Object) async throws -> Object {
            switch q["op"] as? String {
            case "list":
                return ["rows":remote.sorted { $0.key < $1.key }.map { ["id":$0.key,"uid":$0.key,"rev":$0.value.0] }]
            case "get":
                gets += 1
                let uid = try #require(q["uid"] as? String)
                let data = try #require(remote[uid]?.1)
                let offset = try #require(q["offset"] as? Int)
                return ["data":data[offset..<min(offset + 96000,data.count)].base64EncodedString(),"size":data.count]
            default:
                puts += 1
                let uid = try #require(q["uid"] as? String)
                #expect(q["base"] as? String == remote[uid]?.0)
                let offset = try #require(q["offset"] as? Int)
                if offset == 0 { staging = Data() }
                #expect(offset == staging.count)
                let base64 = try #require(q["data"] as? String)
                staging.append(try #require(Data(base64Encoded: base64)))
                if staging.count == q["size"] as? Int {
                    let rev = String(puts + 10)
                    #expect(!String(decoding: staging, as: UTF8.self).contains("private/audio"))
                    remote[uid] = (rev,staging)
                    return ["rev":rev]
                }
                return ["offset":staging.count]
            }
        }
        try await MeetingLibrarySync.run(context: context, scope: scope, exchange: exchange)
        #expect(puts > 1)
        #expect(try context.fetchCount(FetchDescriptor<RecordingSession>()) == 2)
        let imported = try #require(context.fetch(FetchDescriptor<RecordingSession>()).first { $0.directoryName == macID })
        #expect(imported.note?.summaryMarkdown == "Mac project notes")
        let firstCount = puts
        let firstGets = gets
        try await MeetingLibrarySync.run(context: context, scope: scope, exchange: exchange)
        #expect(puts == firstCount && gets == firstGets)
        // Both peers edit different fields with the connection down.
        imported.title = "Phone edit"
        imported.touch()
        try context.save()
        mac["summaryMarkdown"] = "Mac offline edit"
        remote[macID] = ("2",try JSONSerialization.data(withJSONObject: mac))
        try await MeetingLibrarySync.run(context: context, scope: scope, exchange: exchange)
        #expect(imported.title == "Phone edit" && imported.note?.summaryMarkdown == "Mac offline edit")
        #expect(local.audioAssets.map(\.relativePath) == ["private/audio.m4a"])
        let after = puts
        try await MeetingLibrarySync.run(context: ModelContext(container), scope: scope, exchange: exchange)
        #expect(puts == after)
        #expect(try context.fetchCount(FetchDescriptor<RecordingSession>()) == 2)
    }
}
