import ArcaVoiceKit
import Foundation
import SwiftData
import Testing

@Suite @MainActor struct PrivateMeetingInboxTests {
    private enum Transport: Error { case leaseExpired, unexpectedRequest }

    @Test func libraryImportsReceivePrivateCopiesAcrossSocketLease() async throws {
        let schema = Schema([RecordingSession.self, SessionNote.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self])
        let container = try ModelContainer(for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        let context = container.mainContext
        let owner = UUID().uuidString
        let host = "fixture-mac"
        let pair = PrivateMeetingInbox.Pair(owner: owner, host: host, phone: "fixture-phone")
        let account = "fixture-account"
        let defaultSuite = "private-inbox-test." + UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: defaultSuite))
        let sessions = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        defer {
            defaults.removePersistentDomain(forName: defaultSuite)
            try? FileManager.default.removeItem(at: sessions)
        }

        let stale = UUID().uuidString
        let first = UUID().uuidString
        let following = UUID().uuidString
        let phoneOriginal = UUID().uuidString
        let ids = [stale, first, following, phoneOriginal]
        let scope = owner + "." + host
        try await MeetingLibrarySync.run(context: context, scope: scope, hostID: host, accountID: account, defaults: defaults) { body in
            switch body["op"] as? String {
            case "list":
                return ["shareAuthorityV1": true, "rows": ids.sorted().map { ["id": $0, "uid": $0, "rev": "1"] }]
            case "get":
                let id = try #require(body["uid"] as? String)
                let mac = id != phoneOriginal
                let row: [String: Any] = ["uid": id, "title": "Synthetic meeting", "sourceRaw": mac ? "macMeeting" : "voiceMemo",
                                          "macOriginV1": mac, "stateRaw": "ready", "createdAt": 1000, "updatedAt": 1000,
                                          "duration": 3, "segments": [], "summaryMarkdown": "Fixture"]
                let data = try JSONSerialization.data(withJSONObject: row)
                return ["data": data.base64EncodedString(), "size": data.count]
            default:
                throw Transport.unexpectedRequest
            }
        }
        let records = try context.fetch(FetchDescriptor<RecordingSession>())
        let imported = try #require(records.first { $0.directoryName == first })
        let original = try #require(records.first { $0.directoryName == phoneOriginal })
        #expect(imported.source == .shared)
        #expect(imported.locallyAuthoredForSharing == false)
        #expect(imported.meetingLibraryOriginHost == host)
        #expect(PrivateMeetingInbox.root(for: original, sessions: sessions) == nil)
        func root(_ id: String) -> URL {
            sessions.appendingPathComponent(id).appendingPathComponent(PrivateMeetingCopy.rootName)
        }

        let chunk = PrivateMeetingCopy.chunkBytes
        let revision = String(repeating: "a", count: 64)
        let ticket = String(repeating: "b", count: 64)
        let inbox = PrivateMeetingInbox()
        var audioReceived: [String] = []
        var offsets: [Int] = []
        var rolloverValidated = false
        var expired = false
        var issuedDraft = false
        var requested: Set<String> = []
        func exchange(_ body: [String: Any]) async throws -> [String: Any] {
            let isDraft = body["kind"] as? String == "draftSync"
            func bytes(_ id: String) -> Int { !isDraft && id == first ? chunk + 1 : 1 }
            if body["op"] as? String == "list" {
                let offered = isDraft ? (issuedDraft ? [] : [first]) : [phoneOriginal, stale, first, following]
                return ["rows": offered.filter { !audioReceived.contains($0) }.map { id in
                    ["uid": id, "revision": revision, "ticket": ticket,
                     "files": [["format": isDraft ? "txt" : "wav", "size": bytes(id)]]]
                }]
            }
            let id = try #require(body["meeting"] as? String)
            #expect(body["ticket"] as? String == ticket)
            requested.insert(id)
            switch body["op"] as? String {
            case "validate":
                if id == stale {
                    // A valid remote reply does not override a target that changed locally in flight.
                    defaults.removeObject(forKey: AccountDefaults.key("meetingLibrary.v1." + scope, accountId: account) + "." + stale)
                }
                if id == first && !isDraft && expired { rolloverValidated = true }
                return ["valid": true]
            case "get":
                let offset = try #require(body["offset"] as? Int)
                if id == first && !isDraft {
                    offsets.append(offset)
                    if offset == chunk && !expired {
                        expired = true
                        throw Transport.leaseExpired
                    }
                    if offset == chunk { #expect(rolloverValidated) }
                }
                return ["offset": offset, "data": Data(repeating: 65, count: min(chunk, bytes(id) - offset)).base64EncodedString()]
            case "ack":
                if isDraft { issuedDraft = true }
                else { audioReceived.append(id) }
                return ["received": true]
            default:
                throw Transport.unexpectedRequest
            }
        }

        let otherPair = PrivateMeetingInbox.Pair(owner: owner, host: "other-fixture-mac", phone: pair.phone)
        let otherScope = AccountDefaults.key("meetingLibrary.v1." + owner + "." + otherPair.host, accountId: account)
        defaults.set(["rev": "1"], forKey: otherScope + "." + first)
        try await inbox.run(context: context, pair: otherPair, sessions: sessions, accountID: account, defaults: defaults,
                            check: {}, exchange: exchange)
        #expect(requested.isEmpty)

        try await inbox.run(context: context, pair: pair, sessions: sessions, accountID: account, defaults: defaults,
                            check: {}, exchange: exchange)
        #expect(issuedDraft)
        #expect(audioReceived == [first])
        #expect(offsets == [0, chunk, chunk])
        #expect(rolloverValidated)
        #expect(!requested.contains(phoneOriginal))
        #expect(PrivateMeetingCopy.installed(root: root(stale), kind: .audioSync) == nil)
        #expect(PrivateMeetingCopy.installed(root: root(first), kind: .draftSync) != nil)
        let audio = try #require(PrivateMeetingCopy.installed(root: root(first), kind: .audioSync))
        #expect(try Data(contentsOf: audio.file(0)).count == chunk + 1)
        #expect(imported.audioAssets.isEmpty)
        #expect(imported.note?.roughMarkdown == "")

        try await inbox.run(context: context, pair: pair, sessions: sessions, accountID: account, defaults: defaults,
                            check: {}, exchange: exchange)
        #expect(audioReceived == [first, following])
        #expect(PrivateMeetingCopy.installed(root: root(following), kind: .audioSync) != nil)
    }
}
