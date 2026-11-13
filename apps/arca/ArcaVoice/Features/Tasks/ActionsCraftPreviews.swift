#if DEBUG
import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(macOS)
import AppKit
#endif

/// Seeded Actions scenes for the PNG render harness and Xcode previews.
/// Figma people, addresses and times live ONLY here (Debug previews), never
/// in production paths.
@MainActor
enum ActionsCraftPreviews {
    struct Seeds {
        let kimProposal: ReplyProposal      // gmail draft with attachment, proposed
        let kimSent: ReplyProposal          // the same reply, already sent
        let seedMeeting: RecordingSession
        let betaMeeting: RecordingSession
        let followUp: TodoTask              // needsUser draft from the meeting
        let followUpSent: TodoTask          // the sent variant
        let betaTask: TodoTask              // open follow-up on the beta launch
    }

    static func seeded(sent: Bool) -> (ModelContainer, Seeds) {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                              SpeakerRecord.self, SessionNote.self, TodoTask.self,
                              TaskStep.self, ChatLogEntry.self, MemoryFact.self,
                              ReplyProposal.self, ActionProposal.self])
        let container = try! ModelContainer(
            for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        let context = container.mainContext
        context.autosaveEnabled = false
        let now = Date.now

        // The seed-round meeting and its follow-up work.
        let seedMeeting = RecordingSession(
            title: "Seed round", source: .macMeeting,
            directoryName: "preview-seed-round", createdAt: now.addingTimeInterval(-2.4 * 3600))
        seedMeeting.duration = 18 * 60
        seedMeeting.state = .ready
        let seedNote = SessionNote()
        seedNote.summaryMarkdown = "투자 통화: 시장 상황, 덱 피드백, 다음 단계."
        seedNote.decisionsJSON = try? JSONEncoder().encode([
            "김대표에게 회의록과 덱을 보내기로 함",
            "후속 미팅은 계약서 검토 뒤에 잡기로 함",
        ])
        let followUpID = UUID()
        seedNote.actionItemsJSON = try? JSONEncoder().encode([
            MeetingNotes.ActionItem(text: "김대표님 후속 메일", todoTaskUID: followUpID.uuidString),
            MeetingNotes.ActionItem(text: "계약서 초안 검토", assigneeName: "김대표",
                                    due: now.addingTimeInterval(3 * 86400)),
        ])
        seedMeeting.note = seedNote
        context.insert(seedMeeting)

        let followUp = TodoTask(title: "김대표님 후속 메일",
                                actionKind: .send,
                                autonomyRationale: "초안을 쓰고 승인을 받을게요",
                                source: "meeting:preview-seed-round")
        followUp.uid = followUpID
        followUp.state = .needsUser
        followUp.resultMarkdown = """
        받는 사람: kim@example.com

        김대표님, 오늘 통화 감사합니다.
        논의한 내용을 정리해 보내드립니다. 개정된 덱을 첨부했어요.
        말씀하신 대로 계약서 초안은 금요일까지 검토해 회신드리겠습니다.

        민성 드림
        """
        if !sent { context.insert(followUp) }

        let followUpSent = TodoTask(title: "김대표님 후속 메일",
                                    actionKind: .send,
                                    autonomyRationale: "초안을 쓰고 승인을 받을게요",
                                    source: "meeting:preview-seed-round")
        followUpSent.state = .done
        followUpSent.resultMarkdown = "받는 사람: kim@example.com\n\n(동일한 초안)\n\n✓ 보냈어요 — kim@example.com"
        followUpSent.updatedAt = now.addingTimeInterval(-45 * 60)
        if sent {
            context.insert(followUpSent)
            context.insert(TaskStep(taskUID: followUpSent.uid, text: "Draft ready", kind: .draft,
                                    at: now.addingTimeInterval(-3600)))
        }

        // The beta-launch meeting: work still ahead, nothing in flight.
        let betaMeeting = RecordingSession(
            title: "Beta 10 launch", source: .macMeeting,
            directoryName: "preview-beta-10", createdAt: now.addingTimeInterval(-27 * 3600))
        betaMeeting.duration = 32 * 60
        betaMeeting.state = .ready
        let betaNote = SessionNote()
        betaNote.summaryMarkdown = "제품 체크인: 베타 10 범위와 릴리즈 날짜."
        betaNote.decisionsJSON = try? JSONEncoder().encode([
            "릴리즈 날짜는 팀 캘린더 정리 뒤 확정하기로 함",
        ])
        let betaTaskID = UUID()
        betaNote.actionItemsJSON = try? JSONEncoder().encode([
            MeetingNotes.ActionItem(text: "릴리즈 날짜 팀과 확정", todoTaskUID: betaTaskID.uuidString),
        ])
        betaMeeting.note = betaNote
        context.insert(betaMeeting)

        let betaTask = TodoTask(title: "릴리즈 날짜 팀과 확정",
                                actionKind: .send,
                                autonomyRationale: "일정 제안 초안까지 쓸 수 있어요",
                                source: "meeting:preview-beta-10")
        betaTask.uid = betaTaskID
        betaTask.state = .open
        context.insert(betaTask)

        // The drafted reply the review screen shows.
        let kimProposal = ReplyProposal(
            source: "gmail", channel: "kim@example.com", threadTs: "preview-thread",
            author: "김대표",
            original: "민성님, 오늘 통화 감사합니다. 정리된 회의록과 다음 단계를 공유 부탁드립니다.",
            draft: "김대표님, 오늘 통화 감사합니다.\n논의한 내용을 정리해 보내드립니다. 개정된 덱을 첨부했어요.\n말씀하신 대로 계약서 초안은 금요일까지 검토해 회신드리겠습니다.\n\n민성 드림")
        kimProposal.subject = "투자 통화: 정리와 다음 단계"
        kimProposal.question = "김대표님께 후속 메일을 보낼까요?"
        kimProposal.attachmentName = "ARCA-deck-v3.pdf"
        kimProposal.createdAt = now.addingTimeInterval(-2 * 3600)
        let origin = ActionPlan.origin(source: "gmail", thread: "preview-thread", body: "")
        var logged = PlanStep(kind: .todo, title: "회의록 정리")
        logged.begin(); logged.finish(ref: "preview")
        kimProposal.planJSON = ActionPlan.encode(
            ActionPlan.stamped([logged, PlanStep(kind: .reply)], origin: origin))
        if !sent { context.insert(kimProposal) }

        let kimSent = ReplyProposal(
            source: "gmail", channel: "kim@example.com", threadTs: "preview-thread",
            author: "김대표", original: "감사합니다.", draft: "감사합니다.")
        kimSent.subject = "투자 통화: 정리와 다음 단계"
        kimSent.stateRaw = "sent"
        kimSent.sentAt = now.addingTimeInterval(-45 * 60)
        kimSent.createdAt = now.addingTimeInterval(-3 * 3600)
        if sent { context.insert(kimSent) }

        // Keep pending fixtures visible to @Query without saving this disposable store.
        context.processPendingChanges()
        return (container, Seeds(kimProposal: kimProposal, kimSent: kimSent,
                                 seedMeeting: seedMeeting, betaMeeting: betaMeeting,
                                 followUp: followUp, followUpSent: followUpSent,
                                 betaTask: betaTask))
    }

    // MARK: Scenes
    //
    // ImageRenderer lays out no ScrollView content, so the scenes compose the
    // real section bodies under the real header pieces without the scroll.
    // The full-screen composition is proven by the Simulator screenshots.

    private static func sceneHeader(_ title: String) -> some View {
        ArcaFloatingHeader {
            ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) {}
        } center: {
            ArcaHeaderTitlePill(title: title)
        } trailing: {
            EmptyView()
        }
        .padding(.horizontal, 16)
        .padding(.top, 6).padding(.bottom, 10)
    }

    static func actionsScene(_ seeds: Seeds) -> some View {
        let board = ActionsBoard(proposals: [], tasks: [seeds.followUp, seeds.betaTask],
                                 completedTasks: [], sessions: [seeds.seedMeeting, seeds.betaMeeting])
        return VStack(spacing: 0) {
            ActionsTabHeader(onAdd: {})
            ActionsSections(board: board) { _ in }
        }
        .background(ArcaBackground())
    }

    static func actionsSentScene(_ seeds: Seeds) -> some View {
        let board = ActionsBoard(proposals: [], tasks: [seeds.betaTask],
                                 completedTasks: [seeds.followUpSent],
                                 sessions: [seeds.seedMeeting, seeds.betaMeeting])
        return VStack(spacing: 0) {
            ActionsTabHeader(onAdd: {})
            ActionsSections(board: board) { _ in }
        }
        .background(ArcaBackground())
    }

    static func reviewScene(_ seeds: Seeds) -> some View {
        VStack(spacing: 0) {
            sceneHeader(L("검토", "Review"))
            ActionsReviewBody(subject: .proposal(seeds.kimProposal), onSent: { _ in })
        }
        .background(ArcaBackground())
    }

    static func receiptScene(_ seeds: Seeds) -> some View {
        let project = ActionsBoard.projects(sessions: [seeds.seedMeeting, seeds.betaMeeting],
                                            tasks: [seeds.betaTask, seeds.followUpSent])
            .first { $0.meetingSource == seeds.followUpSent.sourceRaw }
        return VStack(spacing: 0) {
            sceneHeader(L("완료", "Completed"))
            ActionsReceiptBody(subject: .task(seeds.followUpSent), project: project)
        }
        .background(ArcaBackground())
    }

    #if os(macOS)
    private static let reviewFixture = seeded(sent: false)
    private static let sentFixture = seeded(sent: true)

    /// Writes one PNG per scene (light and dark) into `dir`.
    static func renderAll(into dir: URL) {
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let (reviewContainer, reviewSeeds) = reviewFixture
        let (sentContainer, sentSeeds) = sentFixture

        let scenes: [(String, AnyView, ModelContainer)] = [
            ("actions", AnyView(actionsScene(reviewSeeds)), reviewContainer),
            ("actions-sent", AnyView(actionsSentScene(sentSeeds)), sentContainer),
            ("review", AnyView(reviewScene(reviewSeeds)), reviewContainer),
            ("receipt", AnyView(receiptScene(sentSeeds)), sentContainer),
        ]
        for scheme in [ColorScheme.light, .dark] {
            for (name, view, container) in scenes {
                let renderer = ImageRenderer(content: view
                    .modelContainer(container)
                    .environment(\.colorScheme, scheme)
                    .frame(width: 440, height: 956))
                renderer.proposedSize = ProposedViewSize(width: 440, height: 956)
                renderer.scale = 2
                guard let image = renderer.cgImage else { continue }
                let rep = NSBitmapImageRep(cgImage: image)
                try? rep.representation(using: .png, properties: [:])?
                    .write(to: dir.appendingPathComponent("\(name)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
    }
    #endif
}

#Preview("actions") {
    let (container, seeds) = ActionsCraftPreviews.seeded(sent: false)
    return ActionsCraftPreviews.actionsScene(seeds)
        .modelContainer(container).frame(width: 440, height: 956)
}

#Preview("actions · sent") {
    let (container, seeds) = ActionsCraftPreviews.seeded(sent: true)
    return ActionsCraftPreviews.actionsSentScene(seeds)
        .modelContainer(container).frame(width: 440, height: 956)
}

#Preview("review") {
    let (container, seeds) = ActionsCraftPreviews.seeded(sent: false)
    return ActionsCraftPreviews.reviewScene(seeds)
        .modelContainer(container).frame(width: 440, height: 956)
}

#Preview("receipt") {
    let (container, seeds) = ActionsCraftPreviews.seeded(sent: true)
    return ActionsCraftPreviews.receiptScene(seeds)
        .modelContainer(container).frame(width: 440, height: 956)
}
#endif
