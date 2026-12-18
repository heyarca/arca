import ArcaVoiceCore
import Foundation
import Testing

struct MeetingActionSyncTests {
    private let first = "034BEB06-0D64-445F-ADEB-E316987BA48E"
    private let second = "19BA92D4-01CE-48BE-845B-C68D1DF57C13"

    private func payload(_ items: [MeetingActionSync.Item]) throws -> String {
        try JSONSerialization.data(withJSONObject: items, options: [.sortedKeys]).base64EncodedString()
    }

    private func decode(_ value: String?) throws -> [MeetingActionSync.Item] {
        let bytes = try #require(value.flatMap { Data(base64Encoded: $0) })
        return try #require(JSONSerialization.jsonObject(with: bytes) as? [MeetingActionSync.Item])
    }

    @Test func mergesOfflineTextWithAnotherItemsCorrectedDeadline() throws {
        let original: [MeetingActionSync.Item] = [
            ["id": first, "text": "Send the report", "dueDay": "2026-12-04", "evidence": [1.2]],
            ["id": second, "text": "Review minutes", "futureField": ["label": "retain"]]
        ]
        var mac = original, phone = original
        MeetingActionSync.setDeadline(&mac[0], day: "2026-12-19")
        phone[1]["text"] = "Review final minutes"
        let base = try MeetingActionSync.checkpoint(payload(original))
        let merged = try MeetingActionSync.merge(local: payload(phone), remote: payload(mac), base: base)
        let items = try decode(merged)
        #expect(items[0]["dueDay"] as? String == "2026-12-19")
        #expect(items[0]["evidence"] as? [Double] == [1.2])
        #expect(items[1]["text"] as? String == "Review final minutes")
        #expect((items[1]["futureField"] as? [String: String])?["label"] == "retain")
        let checkpoint = try MeetingActionSync.checkpoint(merged)
        #expect(try MeetingActionSync.merge(local: merged, remote: merged, base: checkpoint) == merged)
    }

    @Test func clearAndCorrectOfTheSameDeadlineConflict() throws {
        let initial: [MeetingActionSync.Item] = [["id": first, "text": "Send the report", "dueDay": "2026-12-04"]]
        var mac = initial, phone = initial
        MeetingActionSync.setDeadline(&mac[0], day: "2026-12-19")
        MeetingActionSync.setDeadline(&phone[0], day: nil)
        let base = try MeetingActionSync.checkpoint(payload(initial))
        let local = try payload(phone), remote = try payload(mac)
        #expect(throws: MeetingActionSync.MergeError.conflict) {
            try MeetingActionSync.merge(local: local, remote: remote, base: base)
        }
        let accepted = try MeetingActionSync.merge(local: local, remote: payload(initial), base: base)
        let cleared = try decode(accepted)
        #expect(cleared[0]["dueCleared"] as? Bool == true)
        #expect(cleared[0]["dueDay"] == nil)
    }

    @Test func exactLegacyIdentityMigratesAndAmbiguousRowsDoNot() throws {
        let raw: [MeetingActionSync.Item] = [["text": "Send the report", "dueText": "내일 오후"]]
        let duplicate = try payload(raw + raw)
        #expect(throws: MeetingActionSync.MergeError.conflict) { try MeetingActionSync.prepare(duplicate) }
        let candidate = try MeetingActionSync.prepare(payload(raw))
        let prepared = try #require(candidate)
        let migrated = try decode(prepared)
        #expect(migrated[0]["id"] as? String != nil)
        #expect(migrated[0]["dueText"] as? String == "내일 오후")
        #expect(try MeetingActionSync.prepare(payload(raw)) == prepared)
    }

    @Test func civilDaysStayFixedAndLinksStayOnTheirDevice() throws {
        let action = MeetingNotes.ActionItem(text: "Draft", dueDay: "2026-12-19")
        #expect(action.dueDisplay == "2026-12-19")
        var east = Calendar(identifier: .gregorian), west = east
        east.timeZone = try #require(TimeZone(identifier: "Pacific/Kiritimati"))
        west.timeZone = try #require(TimeZone(identifier: "America/Los_Angeles"))
        let day = DateComponents(year: 2026, month: 12, day: 19)
        let eastDate = try #require(east.date(from: day)), westDate = try #require(west.date(from: day))
        #expect(eastDate != westDate)
        #expect(MeetingNotes.ActionItem.civilDay(eastDate, calendar: east) == action.dueDisplay)
        #expect(MeetingNotes.ActionItem.civilDay(westDate, calendar: west) == action.dueDisplay)
        let legacy = MeetingNotes.ActionItem(text: "Draft", dueText: "next week", dueCleared: true)
        #expect(!legacy.hasDeadlineValue)
        let item: [MeetingActionSync.Item] = [["id": first, "text": "Draft", "todoTaskUID": "local-task",
                                             "calendarEventID": "local-event", "unknown": 3]]
        let here = try payload(item)
        let candidate = try MeetingActionSync.prepare(here)
        let outward = try #require(candidate)
        let sent = try decode(outward)
        #expect(sent[0]["todoTaskUID"] == nil)
        #expect(sent[0]["calendarEventID"] == nil)
        let preserved = try MeetingActionSync.preserveLocalLinks(incoming: Data(base64Encoded: outward),
                                                                    local: Data(base64Encoded: here))
        let returned = try #require(preserved)
        let restored = try decode(returned.base64EncodedString())
        #expect(restored[0]["todoTaskUID"] as? String == "local-task")
        #expect(restored[0]["calendarEventID"] as? String == "local-event")
        #expect(restored[0]["unknown"] as? Int == 3)
    }
}
