import XCTest
#if canImport(AppKit)
import AppKit
#endif
@testable import ArcaVoiceCore
#if os(macOS)
import Store
import SwiftData
#endif

final class LibraryCardTests: XCTestCase {
    #if canImport(AppKit)
    func testEveryTopicHasAnAvailableSymbol() {
        for topic in LibraryCard.Topic.allCases {
            XCTAssertNotNil(NSImage(systemSymbolName: topic.symbol, accessibilityDescription: nil), topic.rawValue)
        }
    }
    #endif

    #if os(macOS)
    @MainActor
    func testCardCacheRefreshesSessionAndPeopleIndependently() throws {
        let container = try ModelContainer(for: RecordingSession.self, configurations: ModelConfiguration(isStoredInMemoryOnly: true))
        let session = RecordingSession(title: "Design meeting", source: .macMeeting)
        container.mainContext.insert(session)
        session.segments = [
            StoredSegment(text: "Later", start: 20, end: 21, channel: .microphone, speakerKey: "Rowan", isFinal: true),
            StoredSegment(text: "First", start: 0, end: 1, channel: .microphone, speakerKey: "Juniper", isFinal: true),
            StoredSegment(text: "Earlier", start: 10, end: 11, channel: .microphone, speakerKey: "Rowan", isFinal: true),
        ]
        let cache = LibraryCardCache()
        let empty = LibraryCard.PeopleIndex([])
        let first = cache.card(for: session, index: empty, ownerName: "Owner")
        XCTAssertEqual(first.people.map(\.name), ["Juniper", "Rowan"])
        session.title = "Changed title"
        XCTAssertEqual(cache.card(for: session, index: empty, ownerName: "Owner").title, first.title)
        let known = LibraryCard.PeopleIndex([.init(id: "rowan", name: "Rowan", photoURL: "https://example.com/photo")])
        let refreshed = cache.card(for: session, index: known, ownerName: "Owner")
        XCTAssertEqual(refreshed.title, first.title)
        XCTAssertEqual(refreshed.people.last?.photoURL, "https://example.com/photo")
        session.touch()
        XCTAssertEqual(cache.card(for: session, index: known, ownerName: "Owner").title, "Changed title")
        cache.retain(sessionIDs: [])
        session.title = "After eviction"
        XCTAssertEqual(cache.card(for: session, index: known, ownerName: "Owner").title, "After eviction")
    }

    @MainActor
    func testCardCachePrioritizesSpeakersWithoutGuessingAmbiguousInvitee() throws {
        let container = try ModelContainer(for: RecordingSession.self, configurations: ModelConfiguration(isStoredInMemoryOnly: true))
        let session = RecordingSession(title: "Design meeting", source: .macMeeting)
        container.mainContext.insert(session)
        session.participants = [
            .init(name: "Invite Only"),
            .init(name: "Alex Quinn", email: "invite@example.com"),
            .init(name: "Rowan Kim", email: "rowan@example.com"),
        ]
        session.segments = [
            StoredSegment(text: "First", start: 0, end: 1, channel: .microphone, speakerKey: "Rowan", isFinal: true),
            StoredSegment(text: "Second", start: 1, end: 2, channel: .microphone, speakerKey: "Alex Quinn", isFinal: true),
            StoredSegment(text: "Third", start: 2, end: 3, channel: .microphone, speakerKey: "Taylor Lake", isFinal: true),
        ]
        let cache = LibraryCardCache()
        let namesakes: [LibraryCard.KnownPerson] = [
            .init(id: "unrelated-alex", name: "Alex Quinn", emails: ["other@example.com"], photoURL: "https://example.com/other.jpg"),
            .init(id: "invited-alex", name: "Alex Quinn", emails: ["invite@example.com"], photoURL: "https://example.com/invite.jpg"),
        ]
        for photoURL in [nil, "https://example.com/rowan.jpg"] as [String?] {
            let rowan = LibraryCard.KnownPerson(id: "rowan-kim", name: "Rowan Kim", emails: ["rowan@example.com"], photoURL: photoURL)
            let index = LibraryCard.PeopleIndex(namesakes + [rowan])
            let people = cache.card(for: session, index: index, ownerName: "Owner").people
            XCTAssertEqual(people.map(\.name), ["Rowan Kim", "Taylor Lake", "Invite Only", "Alex Quinn"])
            XCTAssertEqual(people.first?.email, "rowan@example.com")
            XCTAssertEqual(people.first?.photoURL, photoURL)
            XCTAssertEqual(people.last?.id, "invited-alex")
            XCTAssertEqual(people.last?.email, "invite@example.com")
            XCTAssertEqual(people.last?.photoURL, "https://example.com/invite.jpg")
        }
    }

    @MainActor
    func testCardCacheSeparatesAMatchingSpeakerFromAnInviteWithAConflictingAddress() throws {
        let container = try ModelContainer(for: RecordingSession.self, configurations: ModelConfiguration(isStoredInMemoryOnly: true))
        let session = RecordingSession(title: "Design meeting", source: .macMeeting)
        container.mainContext.insert(session)
        session.participants = [.init(name: "Rowan Kim", email: "unrelated@example.invalid", origin: .calendar)]
        session.segments = [
            StoredSegment(text: "Hello", start: 0, end: 1, channel: .microphone, speakerKey: "Rowan Kim", isFinal: true),
        ]
        let cache = LibraryCardCache()
        for photo in ["https://example.invalid/initial.jpg", "https://example.invalid/refreshed.jpg"] {
            let index = LibraryCard.PeopleIndex([
                .init(id: "r", name: "Rowan Kim", emails: ["known@example.invalid"], photoURL: photo),
            ])
            let people = cache.card(for: session, index: index, ownerName: "Owner").people
            XCTAssertEqual(people.map(\.name), ["Rowan Kim", "Rowan Kim"])
            XCTAssertEqual(Set(people.map(\.id)).count, 2)
            XCTAssertEqual(people.first?.id, "r")
            XCTAssertEqual(people.first?.photoURL, photo)
            XCTAssertNil(people.first?.email)
            XCTAssertEqual(people.last?.email, "unrelated@example.invalid")
            XCTAssertNil(people.last?.photoURL, "The invite falls back to initials, not the namesake’s portrait")
        }
    }
    #endif

    func testTopicIgnoresDetailsAfterTheGist() {
        XCTAssertEqual(LibraryCard.topic(title: "Weekly check-in", summary: "We met today.\n\n## Details\n\nInvestors discussed the seed valuation and cap table."), .general)
    }

    // MARK: Topic

    func testTopicFollowsTitleAndSummaryKeywords() {
        XCTAssertEqual(LibraryCard.topic(title: "투자사 미팅", summary: "시드 라운드 밸류를 논의했어요."), .investment)
        XCTAssertEqual(LibraryCard.topic(title: "Weekly standup", summary: "Fixed the deploy bug."), .engineering)
        XCTAssertEqual(LibraryCard.topic(title: "펌웨어 점검", summary: "배터리 센서 이슈"), .hardware)
        XCTAssertEqual(LibraryCard.topic(title: "Design review", summary: "Figma mockups for onboarding."), .product)
        XCTAssertEqual(LibraryCard.topic(title: "고객사 데모", summary: "계약 조건 합의"), .customer)
        XCTAssertEqual(LibraryCard.topic(title: "11월 정산", summary: "세금계산서 발행"), .operations)
        XCTAssertEqual(LibraryCard.topic(title: "내년 로드맵", summary: nil), .strategy)
        XCTAssertEqual(LibraryCard.topic(title: "Day wrap-up", summary: "A short journal entry."), .personal)
    }

    func testTitleOutweighsSummary() {
        // The summary leans engineering once; the title says investment.
        XCTAssertEqual(LibraryCard.topic(title: "Investor call", summary: "We talked about the code."), .investment)
    }

    func testUnknownIsGeneralAndShortLatinKeywordsNeedWordBoundaries() {
        XCTAssertEqual(LibraryCard.topic(title: "녹음 11월 6일 08:56", summary: nil), .general)
        // "build" holds "ui", "their" holds "ir" — neither is a product or IR meeting.
        XCTAssertEqual(LibraryCard.topic(title: "Their build", summary: nil), .general)
        XCTAssertEqual(LibraryCard.topic(title: "IR deck", summary: nil), .investment)
    }

    func testTopicAvoidsIncidentalWordsAndSupportsPlurals() {
        for phrase in ["specific", "respect", "perspective", "ideal", "Memory usage", "메모리", "인사이트",
                       "3영업일", "생각한다고", "하루 만에", "개인정보", "시드니", "비전공자", "그 방향으로",
                       "QR코드", "revision", "On-device component", "Demographic"] {
            XCTAssertEqual(LibraryCard.topic(title: phrase, summary: nil), .general, phrase)
            XCTAssertEqual(LibraryCard.topic(title: "Weekly check-in", summary: phrase), .general, phrase)
        }
        XCTAssertEqual(LibraryCard.topic(title: "채용 인터뷰", summary: nil), .operations)
        XCTAssertEqual(LibraryCard.topic(title: "Fixed two bugs.", summary: nil), .engineering)
        XCTAssertEqual(LibraryCard.topic(title: "Reviewed the APIs.", summary: nil), .engineering)
        XCTAssertEqual(LibraryCard.topic(title: "Weekly check-in", summary: "Fixed bugs and reviewed APIs."), .engineering)
        XCTAssertEqual(LibraryCard.topic(title: "Weekly check-in", summary: "A customer joined."), .general)
        for title in ["가API나", "API2", "API_spec"] {
            XCTAssertEqual(LibraryCard.topic(title: title, summary: nil), .general, title)
        }
        XCTAssertEqual(LibraryCard.topic(title: "[BUG] (FIGMA)", summary: nil), .engineering) // Tie goes to engineering.
    }

    func testLatinTopicKeywordsAllowAttachedKoreanParticlesAtWordBoundaries() {
        XCTAssertEqual(LibraryCard.topic(title: "API를 검토", gist: nil), .engineering)
        XCTAssertEqual(LibraryCard.topic(title: "IR을 검토", gist: nil), .investment)
        XCTAssertEqual(LibraryCard.topic(title: "strategy를 검토", gist: nil), .strategy)
        XCTAssertEqual(LibraryCard.topic(title: "주간 점검", gist: "APIs를 살펴보고 bug에서 원인을 찾았어요."), .engineering)
        for title in ["specific을", "ideal을", "API2를", "가API를", "API를검토", "API_를"] {
            XCTAssertEqual(LibraryCard.topic(title: title, gist: nil), .general, title)
        }
    }

    // MARK: Summary line

    func testLeadTakesTheOpeningProseAndSkipsStructure() {
        let summary = """
        **김 대표**와 **민**이 계약서를 검토했어요. 금요일까지 수정본을 보내기로 했어요.

        ## 주제별 상세

        - 단가 협의
        """
        // Who met, then where it landed.
        XCTAssertEqual(LibraryCard.lead(fromSummary: summary), "김 대표와 민이 계약서를 검토했어요. 금요일까지 수정본을 보내기로 했어요.")
        // Keep the start of the second sentence when it overflows the card.
        XCTAssertEqual(LibraryCard.lead(fromSummary: "투자사와 시드 라운드 조건을 논의했어요. 다음 주 텀싯을 받기로 했어요.", maxLength: 30),
                       "투자사와 시드 라운드 조건을 논의했어요. 다음 주 텀…")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "# Title\n\n- only bullets"), nil)
        XCTAssertEqual(LibraryCard.lead(fromSummary: "**Decisions**\n- Ship it\n\nKim and Min met. They agreed to ship Friday."),
                       "Kim and Min met. They agreed to ship Friday.")
        XCTAssertNil(LibraryCard.lead(fromSummary: nil))
    }

    func testCodeIsNotAGistAndInlineCodeRemainsLiteral() {
        XCTAssertNil(LibraryCard.lead(fromSummary: "```swift\nlet marker = \"**literal**\"\n```"))
        XCTAssertNil(LibraryCard.lead(fromSummary: "~~~swift\nlet x = 1\n\nlet y = 2\n~~~"))
        XCTAssertNil(LibraryCard.lead(fromSummary: "```swift\nunfinished\n\ncode"))
        XCTAssertEqual(LibraryCard.lead(fromSummary: "```swift\nlet x = 1\n```\n\nReal prose."), "Real prose.")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "Keep `**literal**` and `a_b` unchanged."), "Keep **literal** and a_b unchanged.")
    }

    func testGistKeepsRangesAndBoldBeforeHangulParticles() {
        XCTAssertEqual(LibraryCard.lead(fromSummary: "매출이 **20%**로 올랐어요. **김 대표(Acme)**와 검토했어요."),
                       "매출이 20%로 올랐어요. 김 대표(Acme)와 검토했어요.")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "__초안__을 검토하고 ***30%***로 정했어요."),
                       "초안을 검토하고 30%로 정했어요.")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "10~20명이 참석했고 30~40분 진행했어요."),
                       "10~20명이 참석했고 30~40분 진행했어요.")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "회의는 3~4주 뒤로 잡았어요. 예산은 100~200만 원이에요."),
                       "회의는 3~4주 뒤로 잡았어요. 예산은 100~200만 원이에요.")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "**10% ~ 20%**가 목표예요. ~~Old~~ Revised."),
                       "10% ~ 20%가 목표예요. Old Revised.")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "A&thinsp;B &amp; C의 비율은 **20%**로 정했어요."),
                       "A\u{2009}B & C의 비율은 20%로 정했어요.")
    }

    func testGistKeepsNumericRangesAndApproximationsWithoutGuessingUnits() {
        for prose in ["투자액은 1억~2억, 매출은 3억~4억 원이에요.",
                      "예상 비용은 10만 원~20만 원, 추가 비용은 3만 원~5만 원이에요.",
                      "배송은 3일~5일이고 사용 기간은 1년~2년이에요.",
                      "부품은 5달러~10달러, 배송은 20달러~30달러예요.",
                      "샘플은 5kg~10kg이고 파일은 20MB~30MB예요.",
                      "약 ~5개가 필요하고, ~10개까지 준비해요.",
                      "~10개를 먼저 검토했어요.",
                      "오차는 -1 ~ +2이고 보정은 -٣~ -٢예요."] {
            XCTAssertEqual(LibraryCard.lead(fromSummary: prose), prose, prose)
        }
    }

    func testNumericTildePolicyLeavesCodeLinksEscapesAndStrikethroughIntact() {
        let literal = #"`1억~2억, 3억~4억 ~~삭제~~`와 5억\~6억을 기재했어요."#
        XCTAssertEqual(LibraryCard.lead(fromSummary: literal), "1억~2억, 3억~4억 ~~삭제~~와 5억~6억을 기재했어요.")
        let link = "[안내](https://example.com/1억~2억)와 <https://example.com/3일~5일>을 남기고 ~~삭제~~했어요."
        XCTAssertEqual(LibraryCard.lead(fromSummary: link), "안내와 https://example.com/3일~5일을 남기고 삭제했어요.")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "기존 1억~~2억~~은 지웠어요."), "기존 1억2억은 지웠어요.")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "개정판은 ~~2024~~2025년에 나왔어요."), "개정판은 20242025년에 나왔어요.")
    }

    func testGistLeavesInlineAndEscapedLiteralsAlone() {
        let markdown = #"```let x = "**20%**로"```를 사용했어요. `10~20`과 `30~40`은 예시예요."#
        XCTAssertEqual(LibraryCard.lead(fromSummary: markdown),
                       #"let x = "**20%**로"를 사용했어요. 10~20과 30~40은 예시예요."#)
        XCTAssertEqual(LibraryCard.lead(fromSummary: #"\*\*20%\*\*로 표기하고 [정책](https://example.com/a_(b))을 확인해요."#),
                       "**20%**로 표기하고 정책을 확인해요.")
    }

    func testGistSkipsListsAndDividersButKeepsDigitFirstProse() {
        let prose = "3명이 모여 11월 출시 일정을 정했어요. 다음 주에 다시 확인해요."
        XCTAssertEqual(LibraryCard.lead(fromSummary: prose), prose)
        for structure in ["1. Task", "1) Task", "• Task", "---", "***", "___"] {
            XCTAssertEqual(LibraryCard.lead(fromSummary: structure + "\n\n" + prose), prose, structure)
        }
        XCTAssertEqual(LibraryCard.lead(fromSummary: "[Reference](https://example.com/a_(b)) explains it."), "Reference explains it.")
        XCTAssertEqual(LibraryCard.lead(fromSummary: "Heading\r\n\r\nAnother paragraph."), "Heading")
        XCTAssertNil(LibraryCard.lead(fromSummary: "# Heading\nText"))
        XCTAssertNil(LibraryCard.lead(fromSummary: "**Heading**\nText"))
        XCTAssertNil(LibraryCard.lead(fromSummary: "- bullet\n- bullet"))
        let second = "요약입니다. " + String(repeating: "긴 문장이 이어집니다 ", count: 20)
        let lead = LibraryCard.lead(fromSummary: second, maxLength: 40)
        XCTAssertTrue(lead?.hasPrefix("요약입니다. 긴 문장") == true)
        XCTAssertEqual(lead?.last, "…")
        XCTAssertLessThanOrEqual(lead?.count ?? 0, 40)
    }

    func testLeadIsBounded() {
        let long = String(repeating: "가", count: 400)
        let lead = LibraryCard.lead(fromSummary: long, maxLength: 140)
        XCTAssertEqual(lead?.count, 140)
        XCTAssertEqual(lead?.last, "…")
    }

    func testDisplayTitleDropsALeadingEmoji() {
        XCTAssertEqual(LibraryCard.displayTitle("📸 영수증 정리"), "영수증 정리")
        XCTAssertEqual(LibraryCard.displayTitle("🔗 Link"), "Link")
        XCTAssertEqual(LibraryCard.displayTitle("Q4 plan"), "Q4 plan")
        XCTAssertEqual(LibraryCard.displayTitle("2026 계획"), "2026 계획")
        XCTAssertEqual(LibraryCard.displayTitle("🔥 Launch day"), "🔥 Launch day")
        XCTAssertEqual(LibraryCard.displayTitle("📸Photo"), "📸Photo")
        XCTAssertEqual(LibraryCard.capture(title: "📸 Receipt", isScreenshot: true, isShared: false), .screenshot)
        XCTAssertEqual(LibraryCard.capture(title: "🔗 Reference", isScreenshot: true, isShared: false), .sharedLink)
        XCTAssertEqual(LibraryCard.capture(title: "🔗 Reference", isScreenshot: false, isShared: true), .sharedLink)
        XCTAssertNil(LibraryCard.capture(title: "🔥 Launch day", isScreenshot: false, isShared: false))
    }

    // MARK: People

    func testPeopleMergeParticipantsAndSpeakersAndDropOwnerAndGenericLabels() {
        let known = [
            LibraryCard.KnownPerson(id: "p-kim", name: "김지수", emails: ["jisu@example.com"], photoURL: "https://example.com/kim.jpg"),
            LibraryCard.KnownPerson(id: "p-park", name: "박민성", photoURL: "https://example.com/park.jpg"),
        ]
        let people = LibraryCard.people(
            participants: [MeetingParticipant(name: "Jisu", email: "jisu@example.com")],
            speakerKeys: ["Me", "민성", "화자 2", "Speaker 3", "Jisu", "준호", "Owner", "김지수"],
            ownerName: "Owner", known: known)
        // "김지수" is the same known person as the invite's Jisu — one face, not two.
        XCTAssertEqual(people.map(\.name), ["Jisu", "민성", "준호"])
        XCTAssertEqual(people[0].photoURL, "https://example.com/kim.jpg", "matched by email")
        XCTAssertEqual(people[1].photoURL, "https://example.com/park.jpg", "unique given-name match")
        XCTAssertNil(people[2].photoURL, "unknown person falls back to initials")
    }

    func testShortNamesDoNotMatchInsideAnotherName() {
        let known: [LibraryCard.KnownPerson] = [
            .init(id: "sam", name: "Samantha Lee"), .init(id: "jo", name: "John Smith"),
            .init(id: "ann", name: "Anna Park"), .init(id: "jisu", name: "지수현"),
        ]
        let index = LibraryCard.PeopleIndex(known)
        for name in ["Sam", "Jo", "Ann", "지수", "amantha", "mith"] {
            XCTAssertNil(index.match(name: name, email: nil), name)
        }
        XCTAssertEqual(index.match(name: "John", email: nil)?.id, "jo")
        XCTAssertEqual(index.match(name: "Lee", email: nil)?.id, "sam", "a complete word is allowed")
        XCTAssertEqual(LibraryCard.match(name: "지수", email: nil, in: [.init(id: "kim", name: "김지수")])?.id, "kim")
    }

    func testOwnerEmailAndGenericLabelsAreExcluded() {
        let known: [LibraryCard.KnownPerson] = [.init(id: "owner", name: "Junho Yeo", emails: ["owner@example.com"])]
        let people = LibraryCard.people(
            participants: [.init(name: "Junho Yeo", email: "OWNER@example.com")],
            speakerKeys: ["Junho", "Guest", "Others", "Them", "상대방", "Unknown speaker", "Speaker A", "Avery"],
            ownerName: "준호", known: known, ownerEmails: ["owner@example.com"])
        XCTAssertEqual(people.map(\.name), ["Avery"])
    }

    func testAmbiguousFullNamesUseInitialsUnlessTheEmailMatches() {
        let known: [LibraryCard.KnownPerson] = [
            .init(id: "a", name: "김민수", emails: ["first@example.com"], photoURL: "https://example.com/first.jpg"),
            .init(id: "b", name: "김 민수", emails: ["second@example.com"], photoURL: "https://example.com/second.jpg"),
            .init(id: "c", name: "Kim Min"), .init(id: "d", name: "KIM.MIN"),
            .init(id: "e", name: "Kim"),
        ]
        let index = LibraryCard.PeopleIndex(known)
        XCTAssertNil(index.match(name: "김민수", email: nil))
        XCTAssertNil(index.match(name: "김민수", email: "unknown@example.com"))
        XCTAssertNil(index.match(name: "Kim Min", email: nil))
        XCTAssertNil(index.match(name: "Kim", email: nil))
        XCTAssertEqual(index.match(name: "김민수", email: "SECOND@example.com")?.id, "b")
        let people = LibraryCard.people(participants: [], speakerKeys: ["김민수"], ownerName: "Owner", index: index)
        XCTAssertEqual(people.map(\.name), ["김민수"])
        XCTAssertNil(people.first?.photoURL)
    }

    func testNoEmailDirectorySuggestionDoesNotEstablishWhichInviteeSpoke() {
        let photo = "https://example.invalid/rowan.jpg"
        let index = LibraryCard.PeopleIndex([.init(id: "r", name: "Rowan Kim", photoURL: photo)])
        let first = MeetingParticipant(name: "Rowan Kim", email: "first@example.invalid")
        let second = MeetingParticipant(name: "Rowan Kim", email: "second@example.invalid")
        let singleInvite = LibraryCard.people(participants: [first], speakerKeys: ["Rowan Kim"],
                                              ownerName: "Owner", index: index, speakersFirst: true)
        XCTAssertEqual(singleInvite.map(\.email), [nil, first.email])
        XCTAssertEqual(singleInvite.map(\.photoURL), [nil, photo])

        let competingInvites = LibraryCard.people(participants: [first, second], speakerKeys: ["Rowan Kim"],
                                                  ownerName: "Owner", index: index, speakersFirst: true)
        XCTAssertEqual(competingInvites.map(\.email), [nil, first.email, second.email])
        XCTAssertTrue(competingInvites.allSatisfy { $0.photoURL == nil })
        XCTAssertEqual(Set(competingInvites.map(\.id)).count, competingInvites.count)
    }

    func testAmbiguousGivenNameDoesNotGuess() {
        let known = [LibraryCard.KnownPerson(id: "a", name: "박민성"), LibraryCard.KnownPerson(id: "b", name: "김민성")]
        XCTAssertNil(LibraryCard.match(name: "민성", email: nil, in: known))
        XCTAssertEqual(LibraryCard.match(name: "김민성", email: nil, in: known)?.id, "b")
    }

}
