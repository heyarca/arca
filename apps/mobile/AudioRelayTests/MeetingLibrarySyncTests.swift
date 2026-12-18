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
        phone.note = SessionNote(roughMarkdown: "Private phone draft fixture")
        phone.segments = [StoredSegment(text: String(repeating: "synthetic ", count: 24000), start: 1, end: 10, channel: .microphone)]
        phone.audioAssets = [AudioAsset(channel: .microphone, relativePath: "private/audio.m4a", duration: 10)]
        container.mainContext.insert(phone)
        try container.mainContext.save()
        let context = ModelContext(container)
        let local = try #require(context.fetch(FetchDescriptor<RecordingSession>()).first)
        let phoneID = local.directoryName
        let macID = UUID().uuidString
        let scope = UUID().uuidString
        let firstPerson = UUID().uuidString, secondPerson = UUID().uuidString
        var mac: Object = ["uid":macID,"title":"Mac fixture","createdAt":1000,"updatedAt":1000,"sourceRaw":"macMeeting",
                           "stateRaw":"ready","duration":3,"summaryMarkdown":"Mac project notes","macOriginV1":true,
                           "roughMarkdown":"Legacy explicit relay fixture", "extension":["extra":true],
                           "topics":[["title":"Planning", "body":"Independent topic"]],
                           "segments":[["text":"A synthetic turn", "start":0, "end":2, "channelRaw":"systemAudio",
                                        "speakerKey":"stable-key", "speakerName":"Rae", "futureSegment":true],
                                       ["text":"Another turn", "start":2, "end":3, "channelRaw":"systemAudio",
                                        "speakerKey":"second-key", "speakerName":"Min"]],
                           "participants":[["name":"Kim", "email":"kim@first.example", "origin":"calendar",
                                             "emailOrigin":"calendar", "confirmed":true, "rosterId":firstPerson, "futureRow":true],
                                            ["name":"Kim", "email":"kim@second.example", "origin":"typed", "rosterId":secondPerson]]]
        var remote: [String:(String,Data)] = [macID:("1",try JSONSerialization.data(withJSONObject: mac))]
        var puts = 0, gets = 0, staging = Data()
        func exchange(_ q: Object) async throws -> Object {
            #expect(q["shareAuthorityV1"] as? Bool == true)
            switch q["op"] as? String {
            case "list":
                return ["shareAuthorityV1":true, "rows":remote.sorted { $0.key < $1.key }.map { ["id":$0.key,"uid":$0.key,"rev":$0.value.0] }]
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
                    let text = String(decoding: staging, as: UTF8.self)
                    #expect(!text.contains("private/audio"))
                    #expect(!text.contains("Private phone draft fixture"))
                    #expect(!text.contains("macOriginV1"))
                    var saved = try #require(JSONSerialization.jsonObject(with: staging) as? Object)
                    if uid == macID { saved["macOriginV1"] = true }
                    remote[uid] = (rev,try JSONSerialization.data(withJSONObject: saved))
                    return ["rev":rev]
                }
                return ["offset":staging.count]
            }
        }
        try await MeetingLibrarySync.run(context: context, scope: scope, hostID: "mac-fixture", exchange: exchange)
        #expect(puts > 1)
        #expect(try context.fetchCount(FetchDescriptor<RecordingSession>()) == 2)
        let imported = try #require(context.fetch(FetchDescriptor<RecordingSession>()).first { $0.directoryName == macID })
        #expect(imported.note?.summaryMarkdown == "Mac project notes")
        #expect(imported.note?.roughMarkdown == "")
        #expect(imported.note?.relayTopics.map(\.body) == ["Independent topic"])
        #expect(imported.source == .shared)
        #expect(imported.meetingLibraryOriginHost == "mac-fixture")
        #expect(!MeetingLibrarySync.canShareHere(imported, audioExists: { _ in true }))
        let firstTurn = try #require(imported.segments.first { $0.start == 0 })
        #expect(firstTurn.relaySpeakerName == "Rae")
        #expect(firstTurn.speakerKey == "stable-key")
        #expect(firstTurn.speaker == nil)
        #expect(imported.participants.map(\.name) == ["Kim", "Kim"])
        #expect(imported.participants.first?.emailOrigin == .calendar)
        #expect(imported.participants.first?.confirmed == true)
        let firstCount = puts
        let firstGets = gets
        try await MeetingLibrarySync.run(context: context, scope: scope, hostID: "mac-fixture", exchange: exchange)
        #expect(puts == firstCount && gets == firstGets)
        // Both peers edit different fields with the connection down.
        imported.title = "Phone edit"
        imported.touch()
        try context.save()
        mac["summaryMarkdown"] = "Mac offline edit"
        remote[macID] = ("2",try JSONSerialization.data(withJSONObject: mac))
        try await MeetingLibrarySync.run(context: context, scope: scope, hostID: "mac-fixture", exchange: exchange)
        #expect(imported.title == "Phone edit" && imported.note?.summaryMarkdown == "Mac offline edit")
        #expect(local.audioAssets.map(\.relativePath) == ["private/audio.m4a"])
        #expect(local.note?.roughMarkdown == "Private phone draft fixture")
        let first = try #require(imported.participants.first)
        imported.participants = [first.editing(name: "Kim Park", email: first.email)]
        let phoneTurn = try #require(imported.segments.first { $0.start == 0 })
        phoneTurn.relaySpeakerName = "Rae Kim"
        imported.touch()
        try context.save()
        // The Mac corrects a different speaker and adds a turn while the
        // phone is offline. Two different edits to one turn should also merge.
        let currentMac = try #require(remote[macID]?.1)
        var revisedMac = try #require(JSONSerialization.jsonObject(with: currentMac) as? Object)
        var revisedTurns = try #require(revisedMac["segments"] as? [Object])
        revisedTurns[0]["text"] = "A corrected synthetic turn"
        revisedTurns[1]["speakerName"] = "Min Park"
        revisedTurns.append(["text":"A new Mac turn", "start":4, "end":5, "channelRaw":"systemAudio",
                             "speakerName":"Alex", "futureSegment":true])
        revisedMac["segments"] = revisedTurns
        remote[macID] = ("mac-transcript-edit", try JSONSerialization.data(withJSONObject: revisedMac))
        try await MeetingLibrarySync.run(context: context, scope: scope, hostID: "mac-fixture", exchange: exchange)
        let remoteData = try #require(remote[macID]?.1)
        let roundTrip = try #require(JSONSerialization.jsonObject(with: remoteData) as? Object)
        let roster = try #require(roundTrip["participants"] as? [Object])
        #expect(roster.count == 1)
        #expect(roster.first?["name"] as? String == "Kim Park")
        #expect(roster.first?["futureRow"] as? Bool == true)
        #expect(roster.first?["emailOrigin"] as? String == "calendar")
        #expect((roundTrip["extension"] as? Object)?["extra"] as? Bool == true)
        let mergedTurns = try #require(roundTrip["segments"] as? [Object])
        #expect(mergedTurns.compactMap { $0["speakerName"] as? String } == ["Rae Kim", "Min Park", "Alex"])
        #expect(mergedTurns.compactMap { $0["text"] as? String } == ["A corrected synthetic turn", "Another turn", "A new Mac turn"])
        #expect(mergedTurns.first?["futureSegment"] as? Bool == true)
        #expect(mergedTurns.last?["futureSegment"] as? Bool == true)
        #expect(imported.segments.sorted { $0.start < $1.start }.compactMap(\.relaySpeakerName) == ["Rae Kim", "Min Park", "Alex"])
        #expect(roundTrip["roughMarkdown"] as? String == "Legacy explicit relay fixture")
        #expect(imported.note?.relayTopics.map(\.body) == ["Independent topic"])
        let after = puts
        try await MeetingLibrarySync.run(context: ModelContext(container), scope: scope, hostID: "mac-fixture", exchange: exchange)
        #expect(puts == after)
        #expect(try context.fetchCount(FetchDescriptor<RecordingSession>()) == 2)

        // Overlapping edits should neither upload nor overwrite the phone edit.
        let editedTurn = try #require(imported.segments.first { $0.start == 0 })
        editedTurn.relaySpeakerName = "Phone label"
        try context.save()
        var conflictingWire = roundTrip
        var conflictingTurns = mergedTurns
        conflictingTurns[0]["speakerName"] = "Mac label"
        conflictingWire["segments"] = conflictingTurns
        remote[macID] = ("overlap", try JSONSerialization.data(withJSONObject: conflictingWire))
        var conflictIDs = Set<String>()
        do {
            try await MeetingLibrarySync.run(context: context, scope: scope, hostID: "mac-fixture",
                                             reportTranscriptConflict: { uid, conflict in
                if conflict { conflictIDs.insert(uid) } else { conflictIDs.remove(uid) }
            }, exchange: exchange)
            Issue.record("Expected overlapping speaker edits to conflict")
        } catch let error as MeetingLibrarySync.SyncError {
            #expect(error == .transcriptConflict)
        }
        #expect(conflictIDs == [macID])
        #expect(editedTurn.relaySpeakerName == "Phone label")
        #expect(puts == after)
    }

    @Test func firstSyncRetainsOnlyProvenLegacySendAuthority() async throws {
        typealias Object = MeetingLibrarySync.Object
        let schema = Schema([RecordingSession.self, SessionNote.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self])
        let config = ModelConfiguration(schema: schema, isStoredInMemoryOnly: true)
        let container = try ModelContainer(for: schema, configurations: config)
        let context = container.mainContext
        let suite = "LegacyOriginFixture." + UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let account = "fixture-account"
        func migratedRecording() -> RecordingSession {
            let session = RecordingSession(title: "Pre-upgrade recording", source: .voiceMemo)
            session.state = .ready
            session.note = SessionNote()
            session.note?.summaryMarkdown = "Fixture"
            session.locallyAuthoredForSharing = nil
            session.audioAssets = [AudioAsset(channel: .microphone, relativePath: session.directoryName + "/audio.m4a", duration: 3)]
            context.insert(session)
            return session
        }
        let original = migratedRecording(), ambiguous = migratedRecording()
        let checkpoint = AccountDefaults.key("meetingLibrary.v1.host." + original.directoryName, accountId: account)
        let github = AccountDefaults.key("relaySessionShas.v2.fixture", accountId: account)
        defaults.set([ambiguous.directoryName.lowercased() + ".json": "relay-checkpoint"], forKey: github)
        try context.save()
        func audioExists(_ path: String) -> Bool {
            path == original.audioAssets.first?.relativePath || path == ambiguous.audioAssets.first?.relativePath
        }
        var uploads = Set<String>()
        func exchange(_ q: Object) async throws -> Object {
            #expect(q["shareAuthorityV1"] as? Bool == true)
            switch q["op"] as? String {
            case "list": return ["shareAuthorityV1": true, "rows": []]
            case "put":
                let uid = try #require(q["uid"] as? String)
                uploads.insert(uid)
                if uid == original.directoryName {
                    #expect(original.locallyAuthoredForSharing == true)
                    #expect(defaults.dictionary(forKey: checkpoint) == nil)
                }
                return ["rev":"1"]
            default: throw MeetingLibrarySync.SyncError.invalidRecord
            }
        }
        try await MeetingLibrarySync.run(context: context, scope: "host", accountID: account, defaults: defaults,
                                         audioExists: audioExists, exchange: exchange)
        #expect(uploads == [original.directoryName, ambiguous.directoryName])
        #expect(defaults.dictionary(forKey: checkpoint)?["rev"] as? String == "1")
        // This is the same authority gate used by manual approval, with no real send.
        #expect(MeetingLibrarySync.canShareHere(original, accountID: account, defaults: defaults, audioExists: audioExists))
        #expect(ambiguous.locallyAuthoredForSharing == nil)
        #expect(!MeetingLibrarySync.canShareHere(ambiguous, accountID: account, defaults: defaults, audioExists: audioExists))
    }

    @Test func actionConflictKeepsLocalEditAndAdoptsShareClaimWhileLaterRowsSync() async throws {
        typealias Object = MeetingLibrarySync.Object
        let schema = Schema([RecordingSession.self, SessionNote.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self])
        let config = ModelConfiguration(schema: schema, isStoredInMemoryOnly: true)
        let container = try ModelContainer(for: schema, configurations: config)
        let context = container.mainContext
        let scope = UUID().uuidString
        let uid = UUID().uuidString, later = UUID().uuidString, actionID = UUID().uuidString
        func actions(day: String) throws -> Data {
            try JSONSerialization.data(withJSONObject: [["id": actionID, "text": "Send report", "dueDay": day]], options: [.sortedKeys])
        }
        func record(_ id: String, day: String) throws -> Object {
            ["uid": id, "title": "Fixture", "createdAt": 1000, "updatedAt": 1000, "sourceRaw": "macMeeting",
             "stateRaw": "ready", "duration": 3, "summaryMarkdown": "Synthetic", "segments": [],
             "actionItemsJSON": try actions(day: day).base64EncodedString()]
        }
        var remote = [uid: try record(uid, day: "2026-12-03")]
        var revision = "base", malformed = false, puts = 0
        var conflicts = Set<String>()
        func report(_ id: String, _ conflict: Bool) {
            if conflict { conflicts.insert(id) } else { conflicts.remove(id) }
        }
        func exchange(_ q: Object) async throws -> Object {
            switch q["op"] as? String {
            case "list":
                var rows: [Any] = [["id": "1", "uid": uid, "rev": revision]]
                if malformed { rows.append(["id": "2", "uid": "invalid/record", "rev": "bad"]) }
                if remote[later] != nil { rows.append(["id": "3", "uid": later, "rev": "other"]) }
                return ["shareAuthorityV1": true, "rows": rows]
            case "get":
                let id = try #require(q["uid"] as? String)
                let row = try #require(remote[id])
                let data = try JSONSerialization.data(withJSONObject: row)
                return ["data": data.base64EncodedString(), "size": data.count]
            default:
                puts += 1
                return ["rev": "unexpected"]
            }
        }
        try await MeetingLibrarySync.run(context: context, scope: scope, reportActionConflict: report, exchange: exchange)
        let session = try #require(context.fetch(FetchDescriptor<RecordingSession>()).first)
        session.note?.actionItemsJSON = try actions(day: "2026-12-04")
        session.note?.roughMarkdown = "Private phone draft"
        try context.save()
        remote[uid]?["actionItemsJSON"] = try actions(day: "2026-12-08").base64EncodedString()
        remote[uid]?["sharedAt"] = "2026-12-05T10:11:12Z"
        remote[uid]?["sharedTo"] = "fixture@example.test"
        remote[later] = try record(later, day: "2026-12-03")
        revision = "concurrent"
        malformed = true
        do {
            try await MeetingLibrarySync.run(context: context, scope: scope, reportActionConflict: report, exchange: exchange)
            Issue.record("Expected the concurrent deadline edit to conflict")
        } catch let error as MeetingLibrarySync.SyncError {
            #expect(error == .actionConflict)
        }
        #expect(conflicts == [uid])
        #expect(puts == 0)
        #expect(session.note?.actionItemsJSON == (try actions(day: "2026-12-04")))
        #expect(session.note?.roughMarkdown == "Private phone draft")
        #expect(session.note?.sharedAt == SessionWire.parseShareTimestamp("2026-12-05T10:11:12Z"))
        #expect(session.note?.sharedTo == "fixture@example.test")
        #expect(session.locallyAuthoredForSharing == false)
        #expect(try context.fetchCount(FetchDescriptor<RecordingSession>()) == 2)
    }

    @Test func localDeletionSuppressesReimportAcrossHostsButNotAcrossAccounts() async throws {
        typealias Object = MeetingLibrarySync.Object
        let schema = Schema([RecordingSession.self, SessionNote.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self])
        let config = ModelConfiguration(schema: schema, isStoredInMemoryOnly: true)
        let container = try ModelContainer(for: schema, configurations: config)
        let context = container.mainContext
        let suite = "MeetingDeletionFixture." + UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let uid = UUID().uuidString
        let record: Object = ["uid":uid, "title":"Existing host fixture", "createdAt":1000, "updatedAt":1000,
                              "sourceRaw":"macMeeting", "stateRaw":"ready", "duration":0, "segments":[]]
        let data = try JSONSerialization.data(withJSONObject: record)
        var gets = 0, puts = 0
        var deleteInFlight = true
        func exchange(_ q: Object) async throws -> Object {
            switch q["op"] as? String {
            case "list": return ["rows":[["uid":uid.lowercased(), "id":uid, "rev":"1"]]]
            case "get":
                gets += 1
                if deleteInFlight {
                    deleteInFlight = false
                    MeetingLibrarySync.recordLocalDeletion(uid, accountID: "fixture-a", defaults: defaults)
                }
                return ["data":data.base64EncodedString(), "size":data.count]
            default:
                puts += 1
                return [:]
            }
        }

        // Deleting while a fetch is in flight must not let it re-create the row.
        try await MeetingLibrarySync.run(context: context, scope: "host-a", accountID: "fixture-a", defaults: defaults, exchange: exchange)
        #expect(gets == 1)
        #expect(try context.fetchCount(FetchDescriptor<RecordingSession>()) == 0)
        try await MeetingLibrarySync.run(context: context, scope: "host-b", accountID: "fixture-a", defaults: defaults, exchange: exchange)
        #expect(gets == 1 && puts == 0)
        #expect(try context.fetchCount(FetchDescriptor<RecordingSession>()) == 0)

        let other = try ModelContainer(for: schema, configurations: config)
        try await MeetingLibrarySync.run(context: other.mainContext, scope: "host-a", accountID: "fixture-b", defaults: defaults, exchange: exchange)
        #expect(gets == 2 && puts == 0)
        #expect(try other.mainContext.fetchCount(FetchDescriptor<RecordingSession>()) == 1)
    }
}
