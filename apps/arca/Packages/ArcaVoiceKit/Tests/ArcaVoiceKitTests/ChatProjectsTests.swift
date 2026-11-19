import Foundation
import Testing
@testable import ArcaVoiceCore
@testable import Intelligence

private let t0 = Date(timeIntervalSince1970: 1_800_000_000)
private func at(_ seconds: Double) -> Date { t0.addingTimeInterval(seconds) }

/// Chat projects: what a user decision survives — automatic grouping, the
/// other device, a rename racing a rename, two projects of the same name.
@Suite struct ChatProjectsTests {
    @Test func persistedConsentIsDestinationBoundAndCanBeRevoked() throws {
        let now = Date(timeIntervalSince1970: 1_700_000_000)
        let consent = ChatProjectSyncConsent(repository: "example/relay", enabled: true, changedAt: now)
        let decoded = try JSONDecoder().decode(ChatProjectSyncConsent.self, from: JSONEncoder().encode(consent))
        #expect(decoded.changedAt == now)
        #expect(decoded.allows(repository: "example/relay"))
        #expect(!decoded.allows(repository: "example/other"))
        #expect(!ChatProjectSyncConsent(repository: "example/relay", enabled: false).allows(repository: "example/relay"))
    }

    @Test func relayOnlyAddsMetadataForAlreadySharedChats() throws {
        var local = ChatProjectsState()
        local.adoptLegacy(conversationId: "local", projectName: "Local legacy group")
        local.setTitle("local", to: "Private old chat", source: .auto, device: "mac")
        let allowed = try local.createProject(named: "Group for shared chats", id: "shared-group", device: "mac")
        local.place("shared", in: allowed.id, source: .auto, device: "mac")
        local.setTitle("shared", to: "Shared conversation", source: .auto, device: "mac")
        var remote = ChatProjectsState()
        remote.setTitle("remote", to: "Already on the relay", source: .manual, device: "phone")
        let result = local.relayProjection(conversationIDs: ["shared"], preserving: remote)
        #expect(result.liveProjects.map(\.id) == [allowed.id])
        #expect(result.titles["local"] == nil)
        #expect(result.placements["local"] == nil)
        #expect(result.project(for: "shared") == allowed)
        #expect(result.titles["shared"] == local.titles["shared"])
        #expect(result.titles["remote"] == remote.titles["remote"])
    }


    // MARK: - Manual overrides

    @Test func autoPlacementNeverReplacesManual() throws {
        var state = ChatProjectsState()
        let travel = try state.createProject(named: "여행", id: "p1", now: at(0), device: "iphone")
        let work = try state.createProject(named: "업무", id: "p2", now: at(0), device: "iphone")
        let ok1 = state.place("c1", in: travel.id, source: .manual, now: at(1), device: "iphone")
        #expect(ok1)
        // Later and automatic: refused.
        let ok2 = state.place("c1", in: work.id, source: .auto, now: at(100), device: "mac")
        #expect(!ok2)
        #expect(state.project(for: "c1")?.id == "p1")
    }

    @Test func ignoredChatStaysUngroupedAndIsNeverAskedAgain() {
        var state = ChatProjectsState()
        _ = try? state.createProject(named: "여행", id: "p1", now: at(0), device: "iphone")
        state.ignore("c1", now: at(1), device: "iphone")
        let ok3 = state.place("c1", in: "p1", source: .auto, now: at(2), device: "mac")
        #expect(!ok3)
        #expect(state.project(for: "c1") == nil)
        #expect(state.isIgnored("c1"))
        #expect(!ChatProjectPrompt.shouldOffer(conversationId: "c1", userTurns: 1, hasReply: true,
                                               state: state, dismissed: []))
    }

    @Test func manualTitleBeatsGeneratedTitle() {
        var state = ChatProjectsState()
        let ok4 = state.setTitle("c1", to: "제주 항공권 환불", source: .manual, now: at(0), device: "iphone")
        #expect(ok4)
        let ok5 = state.setTitle("c1", to: "Model title", source: .auto, now: at(10), device: "mac")
        #expect(!ok5)
        #expect(state.titles["c1"]?.title == "제주 항공권 환불")
    }

    @Test func manualOverrideSurvivesMergeFromDeviceWithNewerAutoGuess() throws {
        var phone = ChatProjectsState()
        try phone.createProject(named: "여행", id: "p1", now: at(0), device: "iphone")
        try phone.createProject(named: "업무", id: "p2", now: at(0), device: "iphone")
        var mac = phone
        phone.place("c1", in: "p1", source: .manual, now: at(5), device: "iphone")
        mac.place("c1", in: "p2", source: .auto, now: at(50), device: "mac")
        #expect(phone.merged(with: mac).project(for: "c1")?.id == "p1")
        #expect(mac.merged(with: phone).project(for: "c1")?.id == "p1")
    }

    // MARK: - Duplicates and collisions

    @Test func creatingADuplicateNameIsRefusedCaseAndWidthInsensitive() throws {
        var state = ChatProjectsState()
        try state.createProject(named: "Design", id: "p1", now: at(0), device: "mac")
        #expect(throws: ChatProjectError.duplicate(existingId: "p1")) {
            try state.createProject(named: "  ｄｅｓｉｇｎ ", now: at(1), device: "mac")
        }
        #expect(throws: ChatProjectError.emptyName) {
            try state.createProject(named: "   ", now: at(1), device: "mac")
        }
    }

    @Test func renameIntoAnExistingNameIsRefused() throws {
        var state = ChatProjectsState()
        try state.createProject(named: "여행", id: "p1", now: at(0), device: "mac")
        try state.createProject(named: "업무", id: "p2", now: at(0), device: "mac")
        #expect(throws: ChatProjectError.duplicate(existingId: "p1")) {
            try state.renameProject("p2", to: "여행", now: at(1), device: "mac")
        }
        // Renaming to its own name in a different case is fine.
        try state.renameProject("p1", to: "여행 ", now: at(2), device: "mac")
    }

    @Test func sameNameCreatedOfflineOnTwoDevicesCollapsesIntoTheOlder() throws {
        var phone = ChatProjectsState()
        var mac = ChatProjectsState()
        try phone.createProject(named: "제주 여행", id: "phone-p", now: at(10), device: "iphone")
        try mac.createProject(named: "제주  여행", id: "mac-p", now: at(20), device: "mac")
        phone.place("c-phone", in: "phone-p", source: .manual, now: at(11), device: "iphone")
        mac.place("c-mac", in: "mac-p", source: .manual, now: at(21), device: "mac")

        let a = phone.merged(with: mac)
        let b = mac.merged(with: phone)
        #expect(a == b)
        #expect(a.liveProjects.map(\.id) == ["phone-p"])
        // Nothing removed: the younger project is an alias, its chat follows.
        #expect(a.projects["mac-p"]?.mergedInto == "phone-p")
        #expect(a.project(for: "c-mac")?.id == "phone-p")
        #expect(a.project(for: "c-phone")?.id == "phone-p")
    }

    @Test func placingIntoAMergedProjectFollowsTheAlias() throws {
        var state = ChatProjectsState()
        try state.createProject(named: "A", id: "keep", now: at(0), device: "mac")
        state.projects["gone"] = ChatProject(id: "gone", name: "a", createdAt: at(5), updatedAt: at(5),
                                             editedBy: "iphone", mergedInto: "keep")
        let ok6 = state.place("c1", in: "gone", source: .manual, now: at(6), device: "iphone")
        #expect(ok6)
        #expect(state.placements["c1"]?.projectId == "keep")
    }

    @Test func aliasCycleDoesNotHang() {
        var state = ChatProjectsState()
        state.projects["a"] = ChatProject(id: "a", name: "A", createdAt: t0, updatedAt: t0, editedBy: "x", mergedInto: "b")
        state.projects["b"] = ChatProject(id: "b", name: "B", createdAt: t0, updatedAt: t0, editedBy: "x", mergedInto: "a")
        #expect(state.resolve("a") == nil)
    }

    // MARK: - Sync and rename semantics

    @Test func laterRenameWinsOnBothDevices() throws {
        var base = ChatProjectsState()
        try base.createProject(named: "여행", id: "p1", now: at(0), device: "iphone")
        var phone = base, mac = base
        try phone.renameProject("p1", to: "제주 여행", now: at(10), device: "iphone")
        try mac.renameProject("p1", to: "부산 여행", now: at(20), device: "mac")
        #expect(phone.merged(with: mac).projects["p1"]?.name == "부산 여행")
        #expect(mac.merged(with: phone).projects["p1"]?.name == "부산 여행")
        #expect(phone.merged(with: mac).projects["p1"]?.createdAt == at(0))
    }

    @Test func renameTieIsDeterministic() throws {
        var base = ChatProjectsState()
        try base.createProject(named: "x", id: "p1", now: at(0), device: "iphone")
        var phone = base, mac = base
        try phone.renameProject("p1", to: "Phone name", now: at(10), device: "iphone")
        try mac.renameProject("p1", to: "Mac name", now: at(10), device: "mac")
        let a = phone.merged(with: mac), b = mac.merged(with: phone)
        #expect(a == b)
        #expect(a.projects["p1"]?.name == "Mac name") // "mac" > "iphone"
    }

    @Test func renameIntoSameNameAcrossDevicesCollapses() throws {
        var base = ChatProjectsState()
        try base.createProject(named: "Alpha", id: "p1", now: at(0), device: "mac")
        try base.createProject(named: "Beta", id: "p2", now: at(1), device: "mac")
        var phone = base, mac = base
        try phone.renameProject("p2", to: "Gamma", now: at(5), device: "iphone")
        try mac.renameProject("p1", to: "Gamma", now: at(6), device: "mac")
        let merged = phone.merged(with: mac)
        #expect(merged.liveProjects.map(\.name) == ["Gamma"])
        #expect(merged.liveProjects.first?.id == "p1")
        #expect(merged == mac.merged(with: phone))
    }

    @Test func mergeIsIdempotentAndKeepsEveryRecord() throws {
        var phone = ChatProjectsState()
        try phone.createProject(named: "One", id: "p1", now: at(0), device: "iphone")
        phone.place("c1", in: "p1", source: .auto, now: at(1), device: "iphone")
        phone.setTitle("c1", to: "Title", source: .auto, now: at(1), device: "iphone")
        var mac = ChatProjectsState()
        try mac.createProject(named: "Two", id: "p2", now: at(0), device: "mac")
        mac.ignore("c2", now: at(2), device: "mac")
        let once = phone.merged(with: mac)
        #expect(once.merged(with: mac) == once)
        #expect(once.merged(with: once) == once)
        #expect(Set(once.projects.keys) == ["p1", "p2"])
        #expect(Set(once.placements.keys) == ["c1", "c2"])
        #expect(once.titles["c1"]?.title == "Title")
    }

    @Test func offlineEditsRoundTripThroughDiskBytes() throws {
        var state = ChatProjectsState()
        try state.createProject(named: "오프라인", id: "p1", now: at(0), device: "iphone")
        state.place("c1", in: "p1", source: .manual, now: at(1), device: "iphone")
        state.setTitle("c1", to: "비행기 안에서", source: .manual, now: at(1), device: "iphone")
        let bytes = try state.encoded()
        #expect(try ChatProjectsState.decoded(from: bytes) == state)
        // Stable bytes: re-encoding the decoded value is byte-identical.
        #expect(try ChatProjectsState.decoded(from: bytes).encoded() == bytes)
    }

    @Test func olderFileWithMissingFieldsStillOpens() throws {
        let state = try ChatProjectsState.decoded(from: Data(#"{"projects":{}}"#.utf8))
        #expect(state.placements.isEmpty && state.titles.isEmpty)
    }

    @Test func unmovedRemovalIsAManualDecisionToo() throws {
        var state = ChatProjectsState()
        try state.createProject(named: "P", id: "p1", now: at(0), device: "mac")
        state.place("c1", in: "p1", source: .manual, now: at(1), device: "mac")
        state.place("c1", in: nil, source: .manual, now: at(2), device: "mac")
        #expect(state.project(for: "c1") == nil)
        let ok7 = state.place("c1", in: "p1", source: .auto, now: at(3), device: "iphone")
        #expect(!ok7)
    }

    // MARK: - Legacy projectName

    @Test func legacyProjectNamesAgreeAcrossDevicesWithoutTalking() {
        var phone = ChatProjectsState(), mac = ChatProjectsState()
        phone.adoptLegacy(conversationId: "c1", projectName: "Juniper")
        mac.adoptLegacy(conversationId: "c2", projectName: "juniper ")
        let merged = phone.merged(with: mac)
        #expect(merged.liveProjects.count == 1)
        #expect(merged.project(for: "c1")?.id == merged.project(for: "c2")?.id)
    }

    @Test func legacyNameNeverOverridesADecision() throws {
        var state = ChatProjectsState()
        state.ignore("c1", now: at(0), device: "iphone")
        state.adoptLegacy(conversationId: "c1", projectName: "Old")
        #expect(state.isIgnored("c1"))
        // And any real decision on another device beats the epoch-dated adoption.
        var other = ChatProjectsState()
        other.adoptLegacy(conversationId: "c2", projectName: "Old")
        var mac = ChatProjectsState()
        try mac.createProject(named: "New", id: "p-new", now: at(5), device: "mac")
        mac.place("c2", in: "p-new", source: .manual, now: at(5), device: "mac")
        #expect(other.merged(with: mac).project(for: "c2")?.id == "p-new")
    }
}

@Suite struct ChatGroupingTests {
    @Test func koreanTitlesDropFillersAndKeepLanguage() {
        #expect(ChatTitleMaker.title(firstUserText: "아카야 제주항공 무료취소 문의 좀 알려줘") == "제주항공 무료취소 문의 좀")
        #expect(ChatTitleMaker.title(firstUserText: "나사렛국제병원 예약 문의해 주세요.") == "나사렛국제병원 예약 문의")
        #expect(ChatTitleMaker.title(firstUserText: "can you draft the investor update?") == "Draft the investor update")
        #expect(ChatTitleMaker.title(firstUserText: "   ", fallback: nil) == nil)
        let long = ChatTitleMaker.title(firstUserText: String(repeating: "가", count: 80))!
        #expect(long.count == ChatTitleMaker.maxCharacters)
    }

    @Test func titleUsesFirstSentenceOnly() {
        #expect(ChatTitleMaker.title(firstUserText: "SK텔링크 환불 건. 어제 통화했는데 아직 소식이 없어요") == "SK텔링크 환불 건")
    }

    @Test func similarKoreanChatSuggestsExistingProjectDespiteParticles() {
        let projects = [
            ChatTopicMatcher.ProjectProfile(id: "air", name: "제주항공",
                                            memberTexts: ["제주항공 무료취소 문의", "제주항공 링크 요청 재통화"]),
            ChatTopicMatcher.ProjectProfile(id: "hosp", name: "병원 예약",
                                            memberTexts: ["나사렛국제병원 예약 문의"]),
        ]
        let suggestion = ChatTopicMatcher.suggest(text: "제주항공에 환불 다시 전화해줘", title: "제주항공 환불 재통화",
                                                  projects: projects)
        guard case .existing(let id, _, let score) = suggestion else {
            Issue.record("expected existing, got \(String(describing: suggestion))"); return
        }
        #expect(id == "air")
        #expect(score >= ChatTopicMatcher.existingThreshold)
    }

    @Test func unrelatedChatSuggestsANewProjectNamedFromTheTitle() {
        let projects = [ChatTopicMatcher.ProjectProfile(id: "air", name: "제주항공", memberTexts: ["제주항공 무료취소"])]
        let suggestion = ChatTopicMatcher.suggest(text: "Draft the Q3 investor update", title: "Q3 investor update",
                                                  projects: projects)
        #expect(suggestion == .newProject(name: "Q3 investor"))
    }

    /// Found on the simulator: "What does Jeju Air charge…" proposed «does Jeju».
    @Test func englishQuestionWordsNeverNameAProject() {
        #expect(ChatTopicMatcher.projectName(from: "What does Jeju Air charge for extra baggage") == "Jeju Air")
        #expect(ChatTopicMatcher.projectName(from: "How much should we raise") == "raise")
    }

    @Test func englishChatMatchesProjectByItsChats() {
        let projects = [ChatTopicMatcher.ProjectProfile(id: "air", name: "Jeju Air", memberTexts: [
            "Ask Jeju Air about free cancellation", "Call Jeju Air back about the link"])]
        let suggestion = ChatTopicMatcher.suggest(
            text: "What does Jeju Air charge for extra baggage?\nDomestic flights charge per kg over 15 kg.",
            title: "What does Jeju Air charge for extra baggage", projects: projects)
        guard case .existing(let id, _, _) = suggestion else {
            Issue.record("expected existing, got \(String(describing: suggestion))"); return
        }
        #expect(id == "air")
    }

    @Test func emptyChatHasNoSuggestion() {
        #expect(ChatTopicMatcher.suggest(text: "?!", title: nil, projects: []) == nil)
    }

    @Test func promptOnlyInFirstExchangesAndNeverAfterADecision() {
        var state = ChatProjectsState()
        #expect(!ChatProjectPrompt.shouldOffer(conversationId: "c", userTurns: 1, hasReply: false, state: state, dismissed: []))
        #expect(ChatProjectPrompt.shouldOffer(conversationId: "c", userTurns: 1, hasReply: true, state: state, dismissed: []))
        #expect(ChatProjectPrompt.shouldOffer(conversationId: "c", userTurns: 2, hasReply: true, state: state, dismissed: []))
        #expect(!ChatProjectPrompt.shouldOffer(conversationId: "c", userTurns: 3, hasReply: true, state: state, dismissed: []))
        #expect(!ChatProjectPrompt.shouldOffer(conversationId: "c", userTurns: 1, hasReply: true, state: state, dismissed: ["c"]))
        // An automatic placement doesn't silence it — the user still confirms.
        _ = try? state.createProject(named: "P", id: "p", now: t0, device: "mac")
        state.place("c", in: "p", source: .auto, now: t0, device: "mac")
        #expect(ChatProjectPrompt.shouldOffer(conversationId: "c", userTurns: 1, hasReply: true, state: state, dismissed: []))
        state.place("c", in: "p", source: .manual, now: t0, device: "mac")
        #expect(!ChatProjectPrompt.shouldOffer(conversationId: "c", userTurns: 1, hasReply: true, state: state, dismissed: []))
    }

    @Test func promptCopyInBothLanguages() {
        let s = ChatTopicMatcher.Suggestion.existing(projectId: "p", name: "제주항공", score: 0.5)
        #expect(ChatProjectPrompt.question(for: s, korean: true) == "이 대화 제주항공 프로젝트에 넣을까요?")
        #expect(ChatProjectPrompt.question(for: s, korean: false) == "Add this chat to the 제주항공 project?")
        let parts = ChatProjectPrompt.questionParts(for: s, korean: true)
        #expect(parts.name == "제주항공" && !(parts.lead + parts.trail).contains("«"))
    }
}

@Suite struct ChatSidebarIndexTests {
    private func source(_ id: String, _ text: String, _ seconds: Double, legacy: String? = nil) -> ChatSidebarIndex.Source {
        .init(id: id, firstUserText: text, userTexts: [text], lastText: "reply to \(text)",
              lastAt: at(seconds), turnCount: 2, legacyProjectName: legacy)
    }

    @Test func groupsByProjectWithCountsLastActivityAndUngroupedRecents() throws {
        var state = ChatProjectsState()
        try state.createProject(named: "제주항공", id: "air", now: at(0), device: "iphone")
        try state.createProject(named: "Empty", id: "empty", now: at(0), device: "iphone")
        state.place("c1", in: "air", source: .manual, now: at(0), device: "iphone")
        state.place("c2", in: "air", source: .auto, now: at(0), device: "iphone")
        let index = ChatSidebarIndex(sources: [
            source("c1", "제주항공 무료취소 문의", 10),
            source("c2", "제주항공 링크 재통화", 30),
            source("c3", "병원 예약", 20),
            source("c4", "SK 환불", 40),
        ], state: state, untitled: "Untitled")
        #expect(index.projects.map(\.id) == ["air", "empty"])
        #expect(index.projects[0].count == 2)
        #expect(index.projects[0].lastActivity == at(30))
        #expect(index.projects[0].conversations.map(\.id) == ["c2", "c1"])
        #expect(index.ungrouped.map(\.id) == ["c4", "c3"])
        #expect(index.projects[1].count == 0)
    }

    @Test func searchMatchesTitlesProjectNamesAndUserTurnsCaseInsensitively() throws {
        var state = ChatProjectsState()
        try state.createProject(named: "Investors", id: "inv", now: at(0), device: "mac")
        state.place("c1", in: "inv", source: .manual, now: at(0), device: "mac")
        let index = ChatSidebarIndex(sources: [
            source("c1", "Q3 update draft", 10),
            source("c2", "제주항공 무료취소 문의", 20),
            .init(id: "c3", firstUserText: "hello", userTexts: ["hello", "the BUDGET sheet"], lastText: "ok",
                  lastAt: at(5), turnCount: 4),
        ], state: state, untitled: "Untitled")
        #expect(index.filtered("investors").projects.first?.count == 1)
        #expect(index.filtered("무료취소").ungrouped.map(\.id) == ["c2"])
        #expect(index.filtered("budget").ungrouped.map(\.id) == ["c3"])
        #expect(index.filtered("nothing-here").isEmpty)
        #expect(index.filtered("  ") == index)
    }

    @Test func manualTitleShowsInsteadOfGenerated() {
        var state = ChatProjectsState()
        state.setTitle("c1", to: "My name for it", source: .manual, now: at(0), device: "mac")
        let index = ChatSidebarIndex(sources: [source("c1", "can you draft something", 1)],
                                     state: state, untitled: "Untitled")
        #expect(index.ungrouped.first?.title == "My name for it")
    }

    /// The point of the index: a keystroke is a filter over prebuilt rows.
    @Test func filteringThousandsOfConversationsIsFast() {
        let sources = (0..<3_000).map { source("c\($0)", "conversation number \($0) about topic \($0 % 37)", Double($0)) }
        let index = ChatSidebarIndex(sources: sources, state: ChatProjectsState(), untitled: "Untitled")
        let clock = ContinuousClock()
        let elapsed = clock.measure {
            for query in ["t", "to", "top", "topi", "topic", "topic 1", "topic 12"] { _ = index.filtered(query) }
        }
        #expect(elapsed < .milliseconds(500))
    }
}

@Suite struct ChatTopicNamerTests {
    private func reply(_ input: String) -> Data {
        Data(#"{"content":[{"type":"tool_use","name":"file_chat","input":\#(input)}]}"#.utf8)
    }

    @Test func parsesTitleAndExistingProject() async throws {
        let namer = ChatTopicNamer { _ in reply(#"{"title":"제주항공 환불 재통화","project":1}"#) }
        let result = try await namer.name(conversation: "User: …", projects: ["병원", "제주항공"])
        #expect(result == .init(title: "제주항공 환불 재통화", projectIndex: 1, newProjectName: nil))
    }

    @Test func outOfRangeProjectBecomesNewProjectSuggestion() async throws {
        let namer = ChatTopicNamer { _ in reply(#"{"title":"\"Q3 update\"","project":7,"newProject":"Investors"}"#) }
        let result = try await namer.name(conversation: "User: …", projects: ["A"])
        #expect(result == .init(title: "Q3 update", projectIndex: nil, newProjectName: "Investors"))
    }

    @Test func garbageIsNil() async throws {
        let namer = ChatTopicNamer { _ in Data("nope".utf8) }
        #expect(try await namer.name(conversation: "x", projects: []) == nil)
    }

    @Test func requestUsesTheFastModelAndForcedTool() async throws {
        let seen = Captured()
        let namer = ChatTopicNamer { body in
            await seen.set(body["model"] as? String, (body["tool_choice"] as? [String: Any])?["name"] as? String)
            return reply(#"{"title":"T"}"#)
        }
        _ = try await namer.name(conversation: "x", projects: [])
        #expect(await seen.model == ChatRouter.model)
        #expect(await seen.tool == "file_chat")
    }

    private actor Captured {
        var model: String?
        var tool: String?
        func set(_ m: String?, _ t: String?) { model = m; tool = t }
    }
}
