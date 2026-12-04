import Foundation
import SwiftData
import Testing
@testable import ArcaVoiceKit

/// "Approve and send" must reach people at most once per meeting, and the
/// recipient list must start from who was actually there.
@Suite @MainActor struct MeetingShareTests {
    private func makeContext() throws -> ModelContext {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self])
        let container = try ModelContainer(
            for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        return ModelContext(container)
    }

    @Test func prefillPutsOwnerFirstAndDropsDuplicatesAndJunk() {
        let list = MeetingShare.prefillRecipients(
            owner: "me@example.com",
            attendees: ["Kim@Example.com", nil, "  kim@example.com ", "ME@example.com", "not-an-email", "", "lee@example.com"])
        #expect(list == ["me@example.com", "Kim@Example.com", "lee@example.com"])
        #expect(MeetingShare.prefillRecipients(owner: nil, attendees: []) == [])
    }

    @Test func secondApprovalNeverSendsAgain() async {
        let note = SessionNote()
        var sends: [String] = []
        var saves = 0
        let first = await MeetingShare.approveAndSend(
            note: note, recipients: ["a@example.com", "A@example.com", "b@example.com"], slackChannel: "#team",
            email: { sends.append($0); return "msg-\($0)" },
            slack: { sends.append($0); return "ts-1" },
            persist: { saves += 1 })
        #expect(first.sent.map(\.target) == ["a@example.com", "b@example.com", "#team"])
        #expect(note.sharedAt != nil)
        #expect(note.sharedTo == "a@example.com, b@example.com")
        #expect(note.sharedSlackChannel == "#team")
        #expect(note.sharedReceipts?.contains("slack:#team=ts-1") == true)
        // The claim is saved before the first send goes out.
        #expect(saves == 2)

        let again = await MeetingShare.approveAndSend(
            note: note, recipients: ["a@example.com"], slackChannel: nil,
            email: { sends.append($0); return nil }, slack: nil, persist: {})
        #expect(again.alreadySent)
        #expect(sends == ["a@example.com", "b@example.com", "#team"])
    }

    @Test func allFailedReleasesTheClaimForARetry() async {
        struct Boom: Error {}
        let note = SessionNote()
        let outcome = await MeetingShare.approveAndSend(
            note: note, recipients: ["a@example.com"], slackChannel: nil,
            email: { _ in throw Boom() }, slack: nil, persist: {})
        #expect(outcome.sent.isEmpty && outcome.failed.count == 1)
        #expect(note.sharedAt == nil)
    }

    @Test func sentFlagCrossesTheRelayAndIsNeverUndone() throws {
        let context = try makeContext()
        let phone = RecordingSession(title: "회의", source: .voiceMemo, directoryName: "uid-share")
        phone.state = .ready
        phone.note = SessionNote()
        phone.note?.summaryMarkdown = "요약"
        phone.note?.sharedAt = Date(timeIntervalSince1970: 1_000)
        phone.note?.sharedTo = "me@example.com"
        context.insert(phone)
        let wire = try #require(SessionWire.forFinishedSession(phone))

        // The Mac's copy is newer but hasn't heard about the send.
        let mac = RecordingSession(title: "회의", source: .voiceMemo, directoryName: "uid-share-mac")
        mac.note = SessionNote()
        mac.touch()
        #expect(wire.adoptShare(into: mac))
        #expect(mac.note?.sharedTo == "me@example.com")

        // A newer payload without the flag must not clear it.
        var stale = SessionWire(mac)
        stale.sharedAt = nil
        stale.sharedTo = nil
        stale.updatedAt = .distantFuture
        stale.apply(to: phone, context: context)
        #expect(phone.note?.sharedAt == Date(timeIntervalSince1970: 1_000))

        // Old payloads without the keys still decode.
        let encoded = try JSONEncoder().encode(wire)
        var json = try #require(JSONSerialization.jsonObject(with: encoded) as? [String: Any])
        json["sharedAt"] = nil; json["sharedTo"] = nil; json["sharedSlackChannel"] = nil
        let legacy = try JSONDecoder().decode(SessionWire.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(legacy.sharedAt == nil)
    }
}
