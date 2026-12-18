import Foundation
import Testing
@testable import ArcaVoiceCore

/// Request and response shapes for `/api/brain/people` (docs/ARCA-PEOPLE.md).
/// The server is the authority on matching and consent; these pin the wire
/// contract so a field rename on either side fails here, not in a meeting.
@Suite struct PeopleClientTests {
    @Test func entriesWithoutPeopleEncodeExactlyAsBefore() throws {
        let entry = BrainEntry(text: "x", source: "meeting", sourceRef: "s1", createdAt: Date(timeIntervalSince1970: 0), people: [])
        let json = String(decoding: try BrainClient.encoder.encode(entry), as: UTF8.self)
        #expect(!json.contains("people"))
    }

    @Test func entriesCarryPersonRefs() throws {
        let entry = BrainEntry(text: "x", people: [BrainPersonRef(email: "sora@voyager.vc")])
        let json = String(decoding: try BrainClient.encoder.encode(entry), as: UTF8.self)
        #expect(json.contains("\"people\":[{\"email\":\"sora@voyager.vc\"}]"))
    }

    @Test func linkSpeakerBodyNeverClaimsConsent() throws {
        let body = PeopleClient.linkSpeakerBody(name: "Sora Lee", email: " sora@voyager.vc ", meetingRef: "2026-11-05-abc",
                                                meetingAt: Date(timeIntervalSince1970: 1_793_000_000))
        #expect(body.emails == ["sora@voyager.vc"])
        #expect(body.encounter.via == "meeting")
        #expect(body.encounter.sourceRef == "meeting:2026-11-05-abc")
        let json = String(decoding: try PeopleClient.encoder.encode(body), as: UTF8.self)
        #expect(!json.contains("recordingConsent"))
    }

    @Test func linkSpeakerBodyDropsAnEmptyEmail() {
        let body = PeopleClient.linkSpeakerBody(name: "Kim", email: "  ", meetingRef: "m", meetingAt: .now)
        #expect(body.emails == nil)
    }

    @Test func decodesTheCreateOrMatchReply() throws {
        // POST /api/brain/people returns the list-summary shape (lib/people/store.ts summarize).
        let raw = """
        {"person":{"id":"6f1c2b9e-1111-4222-8333-944455556666","slug":"people/sora-lee","name":"Sora Lee","company":null,
          "role":null,"photoUrl":null,"avatar":null,"emails":["sora@voyager.vc"],"phones":[],"recordingConsent":null,
          "firstMetAt":"2026-11-05T05:00:00.000Z","lastMetAt":"2026-11-05T05:00:00.000Z","encounterCount":1,
          "lastPlace":null,"verified":true},"created":true,"conflicts":[],"suggestions":[],"encounter":null,"encounterCreated":true}
        """
        let reply = try PeopleClient.decoder.decode(PeopleClient.LinkReply.self, from: Data(raw.utf8))
        #expect(reply.created)
        #expect(reply.person.encounterCount == 1)
    }

    @Test func decodesAPageWithItsNextOffset() throws {
        let more = try PeopleClient.decoder.decode(PeopleClient.PageReply.self, from: Data(#"{"people":[],"nextOffset":100,"heardOf":[]}"#.utf8))
        #expect(more.nextOffset == 100)
        let last = try PeopleClient.decoder.decode(PeopleClient.PageReply.self, from: Data(#"{"people":[],"nextOffset":null,"heardOf":[]}"#.utf8))
        #expect(last.nextOffset == nil)
    }

    @Test func failedLinksQueueOncePerMeetingAndPerson() throws {
        let defaults = try #require(UserDefaults(suiteName: "people-queue-\(UUID().uuidString)"))
        let a = PeopleClient.linkSpeakerBody(name: "Sora", email: "s@v.vc", meetingRef: "m1", meetingAt: Date(timeIntervalSince1970: 0))
        let b = PeopleClient.linkSpeakerBody(name: "Kim", email: "k@t.im", meetingRef: "m1", meetingAt: Date(timeIntervalSince1970: 0))
        PeopleClient.enqueue(a, defaults: defaults)
        PeopleClient.enqueue(a, defaults: defaults)
        PeopleClient.enqueue(b, defaults: defaults)
        #expect(PeopleClient.pendingSpeakerLinks(defaults: defaults) == [a, b])
        PeopleClient.dequeue(a, defaults: defaults)
        #expect(PeopleClient.pendingSpeakerLinks(defaults: defaults) == [b])
    }

    @Test func decodesServerPeopleWithFractionalDates() throws {
        let raw = """
        {"people":[{"id":"6f1c2b9e-1111-4222-8333-944455556666","slug":"people/sora-lee","name":"Sora Lee",
          "company":"Voyager","role":null,"photoUrl":null,"avatar":null,"emails":["sora@voyager.vc"],"phones":[],
          "recordingConsent":null,"firstMetAt":"2026-10-21T11:30:00.000Z","lastMetAt":"2026-11-03T02:00:00.000Z",
          "encounterCount":3,"lastPlace":"Blue Bottle 성수","verified":true}],"heardOf":[]}
        """
        struct Reply: Decodable { let people: [BrainPerson] }
        let reply = try PeopleClient.decoder.decode(Reply.self, from: Data(raw.utf8))
        let p = try #require(reply.people.first)
        #expect(p.name == "Sora Lee")
        #expect(p.subtitle == "Voyager")
        #expect(p.lastMetAt != nil)
        #expect(p.recordingConsent == nil)
        #expect(p.verified)
        #expect(p.links == nil)
        #expect(p.socials == nil)
    }
}

@Suite struct PeopleDetailReadTests {
    // Mirrors personDetail() and the selected rows in lib/people/store.ts.
    private var detailJSON: String {
        """
        {
          "person": {
            "id":"6f1c2b9e-1111-4222-8333-944455556666","owner":"test-owner",
            "slug":"people/test-person","name":"Test Person","company":null,"role":null,
            "bio":null,"emails":[],"phones":[],"links":["https://example.com"],
            "socials":{"github":"example"},"photoUrl":null,"avatar":null,
            "recordingConsent":null,"firstMetAt":"2026-11-05T05:00:00.123Z",
            "lastMetAt":"2026-11-05T05:00:00.123Z","encounterCount":1,"mergedInto":null,
            "createdAt":"2026-11-05T05:00:00.123Z","updatedAt":"2026-11-05T05:00:00.123Z","verified":true
          },
          "identities":[{"kind":"email","value":"test@example.com"}],
          "encounters":[{
            "id":"encounter-1","owner":"test-owner","personId":"6f1c2b9e-1111-4222-8333-944455556666",
            "at":"2026-11-05T05:00:00.123Z","place":null,"placeLabel":"Office","lat":37.5,"lng":127.0,
            "via":"meeting","source":"meeting","sourceRef":"meeting:test","recordingConsent":false,
            "note":null,"createdAt":"2026-11-05T05:00:00.123Z"
          }],
          "page":{
            "slug":"people/test-person","title":"Test Person","summary":"Met at the office",
            "body":"Discussed a draft.","edges":[],"updatedAt":"2026-11-05T05:00:00.123Z"
          },
          "entries":[{"id":"entry-1","text":"Discussed a draft","kind":"fact","source":"meeting","createdAt":"2026-11-05T05:00:00.123Z"}],
          "commitments":{
            "open":[{"id":"commitment-1","title":"Send draft","status":"accepted","due":"next Friday","counterpart":null,"createdAt":"2026-11-05T05:00:00.123Z"}],
            "proposed":[{"id":"commitment-2","title":"Review draft","status":"proposed","due":null,"counterpart":"Test Person","createdAt":"2026-11-05T05:00:00Z"}],
            "closed":[{"id":"commitment-3","title":"Share notes","status":"verified","due":"2026-11-05","counterpart":null,"createdAt":"2026-11-05T05:00:00.123Z"}]
          },
          "suggestions":[{"personId":"other-person","name":"Test Person","slug":"people/test-person-2","company":null,"reason":"name"}]
        }
        """
    }

    @Test func decodesLinkedDetailAndPreservesTextDueDates() throws {
        let detail = try PeopleClient.decoder.decode(BrainPersonDetail.self, from: Data(detailJSON.utf8))
        #expect(detail.person.links == ["https://example.com"])
        #expect(detail.person.socials == ["github": "example"])
        #expect(detail.person.lastPlace == nil) // Detail's PersonRow does not include the list rollup.
        #expect(detail.identities.first?.kind == "email")
        let encounter = try #require(detail.encounters.first)
        #expect(encounter.place == nil)
        #expect(encounter.placeLabel == "Office")
        #expect(encounter.lat == 37.5)
        #expect(encounter.recordingConsent == false)
        #expect(encounter.sourceRef == "meeting:test")
        #expect(abs(encounter.at.timeIntervalSince1970.truncatingRemainder(dividingBy: 1) - 0.123) < 0.000001)
        #expect(detail.person.firstMetAt == encounter.at)
        #expect(detail.page?.updatedAt == encounter.at)
        #expect(detail.entries.first?.createdAt == encounter.at)
        #expect(detail.commitments.open.first?.due == "next Friday")
        #expect(detail.commitments.proposed.first?.due == nil)
        #expect(detail.commitments.closed.first?.due == "2026-11-05")
        #expect(detail.suggestions.first?.company == nil)
    }

    @Test(arguments: [false, true]) func decodesUnlinkedDetailWithNullOrMissingOptionalFields(omitFields: Bool) throws {
        var json = try #require(JSONSerialization.jsonObject(with: Data(detailJSON.utf8)) as? [String: Any])
        var person = try #require(json["person"] as? [String: Any])
        let optionalKeys = ["company", "role", "bio", "socials", "photoUrl", "avatar", "recordingConsent", "firstMetAt", "lastMetAt"]
        for key in optionalKeys {
            if omitFields { person.removeValue(forKey: key) } else { person[key] = NSNull() }
        }
        person["links"] = [String]()
        person["verified"] = false
        person["encounterCount"] = 0
        json["person"] = person
        json["identities"] = [Any]()
        json["encounters"] = [Any]()
        json["entries"] = [Any]()
        json["suggestions"] = [Any]()
        json["commitments"] = ["open": [Any](), "proposed": [Any](), "closed": [Any]()]
        if omitFields { json.removeValue(forKey: "page") } else { json["page"] = NSNull() }
        let detail = try PeopleClient.decoder.decode(BrainPersonDetail.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(!detail.person.verified)
        #expect(detail.person.socials == nil)
        #expect(detail.person.lastMetAt == nil)
        #expect(detail.person.recordingConsent == nil)
        #expect(detail.page == nil)
        #expect(detail.encounters.isEmpty)
        #expect(detail.commitments.open.isEmpty)
    }

    @Test func optionalEncounterAndCommitmentFieldsMayBeOmitted() throws {
        let encounter = try PeopleClient.decoder.decode(BrainPersonEncounter.self, from: Data(
            #"{"id":"e","at":"2026-11-05T05:00:00.123Z","via":"manual","source":"manual"}"#.utf8))
        #expect(encounter.place == nil)
        #expect(encounter.placeLabel == nil)
        #expect(encounter.sourceRef == nil)
        #expect(encounter.recordingConsent == nil)
        #expect(encounter.note == nil)
        let commitment = try PeopleClient.decoder.decode(BrainPersonCommitment.self, from: Data(
            #"{"id":"c","title":"Send draft","status":"accepted","createdAt":"2026-11-05T05:00:00.123Z"}"#.utf8))
        #expect(commitment.due == nil)
        #expect(commitment.counterpart == nil)
    }

    @Test func decodesLinkedAndUnlinkedConnectHandles() throws {
        let linked = try PeopleClient.decoder.decode(PeopleClient.ConnectHandlesReply.self, from: Data(
            #"{"handles":[{"handle":"test-person","relayOwnerId":"6f1c2b9e-1111-4222-8333-944455556666","linkedAt":"2026-11-05T05:00:00.123Z"}]}"#.utf8))
        let handle = try #require(linked.handles.first)
        #expect(handle.id == handle.relayOwnerId)
        #expect(handle.ringURL?.absoluteString == "https://hi.heyarca.app/test-person")
        #expect(handle.shareURL?.absoluteString == "https://ring.heyarca.app/c/test-person?via=link")
        #expect(abs(handle.linkedAt.timeIntervalSince1970.truncatingRemainder(dividingBy: 1) - 0.123) < 0.000001)
        let unlinked = try PeopleClient.decoder.decode(PeopleClient.ConnectHandlesReply.self, from: Data(#"{"handles":[]}"#.utf8))
        #expect(unlinked.handles.isEmpty)
    }
}

@Suite struct PeopleVCardTests {
    private func fields(_ data: Data) throws -> [(key: String, value: String)] {
        // RFC line unfolding is byte-based; a combining scalar after the space
        // must not make the fold marker part of an extended grapheme cluster.
        let bytes = Array(data)
        var unfoldedBytes: [UInt8] = []
        var index = 0
        while index < bytes.count {
            if index + 2 < bytes.count, bytes[index] == 13, bytes[index + 1] == 10,
               bytes[index + 2] == 32 || bytes[index + 2] == 9 {
                index += 3
            } else {
                unfoldedBytes.append(bytes[index])
                index += 1
            }
        }
        let unfolded = try #require(String(bytes: unfoldedBytes, encoding: .utf8))
        return unfolded.components(separatedBy: "\r\n").compactMap { line in
            guard let colon = line.firstIndex(of: ":") else { return nil }
            return (String(line[..<colon]), String(line[line.index(after: colon)...]))
        }
    }

    private func unescape(_ value: String) -> String {
        var result = ""
        var escaped = false
        for character in value {
            if escaped {
                result.append(character == "n" || character == "N" ? "\n" : character)
                escaped = false
            } else if character == "\\" {
                escaped = true
            } else {
                result.append(character)
            }
        }
        return result
    }

    @Test func exportsContactValuesWithoutSplittingNamesOrInjectingProperties() throws {
        let person = BrainPerson(
            id: "test", slug: "people/test", name: "김 테스트, Jr.; \\nickname\r\nSecond line",
            company: "Example; Labs, Inc.\\Research", role: "Engineer\rLead\nBuilder",
            emails: ["test@example.com", "comma,name@example.com\nEND:VCARD"],
            phones: ["+1 (415) 555-0100", "555;123,456\\extension"])
        let values = try fields(person.vCardData)
        func decoded(_ key: String) -> [String] {
            values.filter { $0.key == key }.map { unescape($0.value) }
        }
        #expect(decoded("FN") == [person.name.replacingOccurrences(of: "\r\n", with: "\n")])
        #expect(decoded("ORG") == [try #require(person.company)])
        #expect(decoded("TITLE") == [try #require(person.role).replacingOccurrences(of: "\r", with: "\n")])
        #expect(decoded("EMAIL") == person.emails)
        #expect(decoded("TEL") == person.phones)
        let structuredName = try #require(values.first { $0.key == "N" }?.value)
        #expect(structuredName.hasPrefix(";"))
        #expect(structuredName.hasSuffix(";;;"))
        #expect(unescape(String(structuredName.dropFirst().dropLast(3))) == decoded("FN").first)
        #expect(values.filter { $0.key == "END" }.count == 1)
        #expect(Set(values.map(\.key)) == ["BEGIN", "VERSION", "N", "FN", "ORG", "TITLE", "EMAIL", "TEL", "END"])
    }

    @Test func foldsUnicodeByUTF8OctetsWithCRLFAndRoundTrips() throws {
        let person = BrainPerson(id: "test", slug: "people/test", name: String(repeating: "김🧑🏽‍💻e\u{301},;\\", count: 20))
        let data = person.vCardData
        let text = try #require(String(data: data, encoding: .utf8))
        let lines = text.components(separatedBy: "\r\n")
        #expect(lines.last == "")
        #expect(lines.contains { $0.hasPrefix(" ") })
        for line in lines {
            #expect(line.utf8.count <= 75)
            #expect(!line.contains("\r"))
            #expect(!line.contains("\n"))
        }
        let values = try fields(data)
        let name = try #require(values.first { $0.key == "FN" })
        #expect(unescape(name.value) == person.name)
        let structuredName = try #require(values.first { $0.key == "N" }?.value)
        #expect(unescape(String(structuredName.dropFirst().dropLast(3))) == person.name)
    }

    @Test func minimalPersonExportsOnlyKnownContactFields() throws {
        let person = BrainPerson(id: "test", slug: "people/test", name: "Single Name", company: "", role: nil)
        let values = try fields(person.vCardData)
        #expect(values.map(\.key) == ["BEGIN", "VERSION", "N", "FN", "END"])
        #expect(values.first?.value == "VCARD")
        #expect(values.last?.value == "VCARD")
        #expect(values.first { $0.key == "VERSION" }?.value == "3.0")
        #expect(values.first { $0.key == "FN" }?.value == person.name)
    }
}

@Suite struct PeopleFactRefsTests {
    let speakers = [
        NamedSpeaker(name: "Sora Lee", email: "Sora@Voyager.vc"),
        NamedSpeaker(name: "김철수", email: "cs@toss.im"),
        NamedSpeaker(name: "Kim", email: ""),
    ]

    @Test func tagsOnlyThePeopleAFactNames() {
        #expect(PeopleClient.refs(forFact: "Sora wants the deck by Friday", speakers: speakers) == [BrainPersonRef(email: "sora@voyager.vc")])
        #expect(PeopleClient.refs(forFact: "김철수가 견적을 다시 보내기로 함", speakers: speakers) == [BrainPersonRef(email: "cs@toss.im")])
        #expect(PeopleClient.refs(forFact: "Pricing moves to annual plans", speakers: speakers).isEmpty)
    }

    @Test func matchesWholeWordsOnly() {
        let ann = [NamedSpeaker(name: "Ann", email: "ann@x.io")]
        #expect(PeopleClient.refs(forFact: "Pricing moves to annual plans", speakers: ann).isEmpty)
        #expect(PeopleClient.refs(forFact: "Ann will send it", speakers: ann) == [BrainPersonRef(email: "ann@x.io")])
        #expect(PeopleClient.refs(forFact: "Talked with Ann.", speakers: ann) == [BrainPersonRef(email: "ann@x.io")])
        let kim = [NamedSpeaker(name: "김철수", email: "cs@toss.im")]
        #expect(PeopleClient.refs(forFact: "김철수님이 승인함", speakers: kim) == [BrainPersonRef(email: "cs@toss.im")])
    }

    @Test func skipsSpeakersWithoutAnEmail() {
        #expect(PeopleClient.refs(forFact: "Kim will follow up", speakers: speakers).isEmpty)
    }

    @Test func tagsEveryoneNamedOnce() {
        let refs = PeopleClient.refs(forFact: "Sora Lee and 김철수 agreed; Sora owns it", speakers: speakers)
        #expect(refs == [BrainPersonRef(email: "sora@voyager.vc"), BrainPersonRef(email: "cs@toss.im")])
    }
}

@Suite struct SharedAccountBridgeTests {
    /// ARCA Connect reads this exact item; renaming any part silently breaks
    /// the account link on every device, so the contract is pinned here and
    /// in arca-connect's App/ArcaAccount.swift.
    @Test func itemContractMatchesConnectApp() {
        #expect(SharedAccountBridge.accessGroup == "Q85V836Q45.app.heyarca.shared")
        #expect(SharedAccountBridge.service == "app.heyarca.shared")
        #expect(SharedAccountBridge.account == "arca-device-token")
    }
}
