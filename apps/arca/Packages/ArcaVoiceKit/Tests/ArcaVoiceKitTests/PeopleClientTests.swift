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
