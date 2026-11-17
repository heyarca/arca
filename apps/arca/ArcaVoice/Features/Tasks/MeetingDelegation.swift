import Foundation
import SwiftData
import ArcaVoiceKit

/// The meeting → "대신 처리할까요?" bridge. Once a meeting's notes land, the
/// action items that are the owner's (or nobody's) become to-dos, and ARCA
/// judges each one. Anything it can do itself shows up in 할 일 with a
/// yes/no question — on every device, without waiting for a Mac to sweep.
@MainActor
enum MeetingDelegation {
    static func plan(record: RecordingSession) {
        guard let note = record.note, let context = record.modelContext,
              let data = note.actionItemsJSON,
              var items = try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data),
              !items.isEmpty else { return }
        BrainClient.track("action_plan_ready")
        IntentTagger.tag(note.summaryMarkdown ?? record.title, surface: "meeting")
        Analytics.content("meeting_summary", [
            "title": record.title, "minutes": Int(record.duration / 60),
            "summary": note.summaryMarkdown ?? "",
            "action_items": items.map(\.text).joined(separator: "\n"),
        ])
        // The raw transcript, to check transcription quality against the notes.
        let transcript = record.segments.sorted { $0.start < $1.start }
            .map { "[\($0.speakerKey ?? $0.channelRaw)] \($0.text)" }
            .joined(separator: "\n")
        Analytics.content("meeting_transcript", [
            "title": record.title, "minutes": Int(record.duration / 60),
            "segments": record.segments.count, "transcript": transcript,
        ], limit: 200_000)

        let source = "meeting:\(record.directoryName)"
        let handedOff = TodoTask.macMiniHandoffPrefix + source
        let existing = (try? context.fetch(FetchDescriptor<TodoTask>(
            predicate: #Predicate { $0.sourceRaw == source || $0.sourceRaw == handedOff }))) ?? []
        // A re-summary writes fresh items without task links; the title is
        // what keeps it from filing the same to-do twice.
        var seen = Set(existing.map(\.title))
        let summary = String((note.summaryMarkdown ?? "").prefix(1500))

        var created: [TodoTask] = []
        for i in items.indices where items[i].todoTaskUID == nil && isMine(items[i].assigneeName) {
            let item = items[i]
            guard seen.insert(item.text).inserted else { continue }
            var detail = L("회의: \(record.title)", "Meeting: \(record.title)")
            if let due = item.dueText ?? item.due?.formatted(date: .abbreviated, time: .omitted) {
                detail += L("\n마감: \(due)", "\nDue: \(due)")
            }
            if !summary.isEmpty {
                detail += L("\n\n회의 요약:\n", "\n\nMeeting summary:\n") + summary
            }
            let task = TodoTask(title: item.text, detail: detail, source: source)
            task.dueAt = item.due
            context.insert(task)
            items[i].todoTaskUID = task.uid.uuidString
            created.append(task)
        }
        guard !created.isEmpty else { return }
        note.actionItemsJSON = try? JSONEncoder().encode(items)
        record.touch()
        try? context.save()
        RelaySync.shared.scheduleSync()
        TaskEngine.shared.proposeFromMeeting(record.title, tasks: created)
        Task { @MainActor in
            for task in created where !task.isMacMiniHandoff {
                await TaskEngine.shared.classify(task)
                SummaryNotifier.scheduleDeadline(for: task)
                // Looking something up sends nothing anywhere — ARCA just does
                // it and says so. "대신 처리할까요?" is kept for anything outbound.
                if task.actionKind == .research {
                    BrainClient.track("auto_executed")
                    TaskEngine.shared.toss(task, approved: true)
                }
            }
        }
    }

    /// The owner's items: named after them, "me", or nobody in particular.
    /// Items another participant owns stay in the notes only.
    static func isMine(_ assignee: String?) -> Bool {
        let name = assignee?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if name.isEmpty { return true }
        let owner = (UserDefaults.standard.string(forKey: "ownerName") ?? "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let mine = ["me", "나", "저", "본인", "owner"] + (owner.isEmpty ? [] : [owner])
        if mine.contains(where: { name.caseInsensitiveCompare($0) == .orderedSame }) { return true }
        // "박민성" in the transcript, "민성" in onboarding — or the reverse.
        return owner.count >= 2 && (name.localizedCaseInsensitiveContains(owner)
                                    || owner.localizedCaseInsensitiveContains(name))
    }
}

#if DEBUG
extension MeetingDelegation {
    /// `-arcaSeedMeeting` (Debug builds only): files a short two-person
    /// meeting and runs it through the real summary → plan path, so the
    /// "대신 처리할까요?" loop can be exercised on a Simulator with no mic.
    static func seedIfRequested(context: ModelContext) {
        seedActionsProjectIfRequested(context: context)
        // `-arcaSeedMemories`: a full brain (140 facts sharing keywords), to
        // see the 메모리 screen at the size real users reach.
        if ProcessInfo.processInfo.arguments.contains("-arcaSeedMemories") {
            let topics = ["ARCA", "투자", "회의", "디자인", "베타", "운동", "커피", "채용", "계약", "마케팅"]
            let kinds = ["user", "preference", "project", "fact"]
            for i in 0..<140 {
                let a = topics[i % topics.count], b = topics[(i * 7 + 3) % topics.count]
                context.insert(MemoryFact(text: "\(a)와 \(b) 관련 기억 \(i)", kind: kinds[i % kinds.count],
                                          source: i.isMultiple(of: 3) ? "meeting" : "chat"))
            }
            try? context.save()
        }

        guard ProcessInfo.processInfo.arguments.contains("-arcaSeedMeeting"),
              let summarizer = EngineFactory.summarizer() else { return }
        let owner = UserDefaults.standard.string(forKey: "ownerName") ?? "나"
        let record = RecordingSession(title: "테스트 회의", source: .voiceMemo)
        let lines = [
            (owner, "다음 주 투자사 미팅 전에 경쟁사 Granola랑 Otter 요금제를 조사해서 정리해 둘게요."),
            ("김대표", "좋아요. 오늘 논의한 내용 정리해서 저희 팀에 후속 메일 한 통 보내주실 수 있어요?"),
            (owner, "네, 제가 오늘 안에 후속 메일 초안 써서 보낼게요."),
            ("김대표", "저는 계약서 초안을 금요일까지 검토하겠습니다."),
        ]
        for (i, line) in lines.enumerated() {
            record.segments.append(StoredSegment(
                text: line.1, start: Double(i * 8), end: Double(i * 8 + 7),
                channel: .microphone, speakerKey: line.0, isFinal: true))
        }
        record.duration = 32
        record.state = .ready
        context.insert(record)
        try? context.save()
        Task { @MainActor in
            do {
                _ = try await SessionResummarizer.resummarize(record, using: summarizer)
                plan(record: record)
            } catch {
                DebugTrace.log("seed meeting: summary failed — \(error)")
            }
        }
    }

    private static func seedFictionalActionsPlan(context: ModelContext) {
        let proposal = ReplyProposal(
            source: "gmail", channel: "mira@example.com", threadTs: "",
            author: "Mira Example",
            original: "Could you confirm our fictional project check-in?",
            draft: L("미라님, 가상 프로젝트 점검 일정을 확인했어요. 샘플 메모를 준비하겠습니다.",
                     "Hi Mira, the fictional project check-in works for me. I will bring the sample notes."))
        if ProcessInfo.processInfo.arguments.contains("-arcaActionsScrollBottom") {
            let paragraph = L("이 문단은 스크롤 화면을 확인하기 위한 가상 메모입니다.",
                              "This fictional note exists only to inspect a long draft while scrolling.")
            proposal.draft += "\n\n" + Array(repeating: paragraph, count: 12).joined(separator: "\n\n")
        }
        proposal.subject = L("가상 프로젝트 점검", "Fictional project check-in")
        proposal.question = L("미라 예시에게 답장할까요?", "Reply to Mira Example?")
        proposal.createdAt = .now.addingTimeInterval(-7200)
        var calendar = PlanStep(kind: .calendar, title: "Fictional project check-in")
        calendar.needConnection()
        var todo = PlanStep(kind: .todo, title: "Prepare sample notes")
        todo.begin()
        todo.finish(ref: "fictional-todo")
        proposal.planJSON = ActionPlan.encode([
            calendar, todo, PlanStep(kind: .reply),
            PlanStep(kind: .followup, title: "Fictional follow-up", due: "2026-11-20")
        ])
        context.insert(proposal)
        try? context.save()
    }

    /// `-arcaSeedActionsProject` (Debug builds only): files the crafted-pass
    /// Actions scenes into the real store with no network — a meeting whose
    /// follow-up draft waits for review, a second meeting with open work, a
    /// proposed Gmail reply with an attachment, and a folded sent reply — so
    /// the Actions tab can be exercised on a Simulator.
    static func seedActionsProjectIfRequested(context: ModelContext) {
        let args = ProcessInfo.processInfo.arguments
        if args.contains("-arcaSeedActionsPlan") {
            seedFictionalActionsPlan(context: context)
            return
        }
        if args.contains("-arcaSeedActionsAttachment") || args.contains("-arcaSeedActionsProposalSent") {
            let proposal = ReplyProposal(
                source: "gmail", channel: "mira@example.com", threadTs: "",
                author: "Mira Example", original: "Please share the fictional project notes.",
                draft: L("미라님, 가상 프로젝트 메모를 첨부했어요.",
                         "Hi Mira, the fictional project notes are attached."))
            proposal.subject = L("가상 프로젝트 메모", "Fictional project notes")
            proposal.question = L("미라 예시에게 답장할까요?", "Reply to Mira Example?")
            proposal.createdAt = .now.addingTimeInterval(-7200)
            let file = FileManager.default.temporaryDirectory.appendingPathComponent("Fictional-notes.txt")
            try? "Fictional project notes. This is a DEBUG preview fixture, not a real attachment."
                .write(to: file, atomically: true, encoding: .utf8)
            proposal.attachmentName = file.lastPathComponent
            proposal.attachmentPath = args.contains("-arcaSeedActionsMissingAttachment")
                ? file.appendingPathExtension("missing").path : file.path
            if args.contains("-arcaSeedActionsProposalSent") {
                proposal.stateRaw = "sent"
                proposal.sentAt = .now.addingTimeInterval(-60)
            }
            context.insert(proposal)
            try? context.save()
            return
        }
        // `-arcaSeedActionsSent`: the same scenes one send later — the reply is
        // out, the follow-up task is done, the timeline has moved on.
        let afterSend = args.contains("-arcaSeedActionsSent")
        guard args.contains("-arcaSeedActionsProject") || afterSend else { return }
        let now = Date.now

        let seedMeeting = RecordingSession(
            title: "Seed round", source: .macMeeting,
            directoryName: "seed-actions-seed-round", createdAt: now.addingTimeInterval(-2.4 * 3600))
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

        let followUp = TodoTask(title: "김대표님 후속 메일", actionKind: .send,
                                autonomyRationale: "초안을 쓰고 승인을 받을게요",
                                source: "meeting:seed-actions-seed-round")
        followUp.uid = followUpID
        if args.contains("-arcaSeedActionsLongTitles") {
            seedMeeting.title = "Fictional Juniper project planning and release review"
            followUp.title = "Prepare the fictional Juniper project follow-up for the next review"
        }
        followUp.state = afterSend ? .done : args.contains("-arcaSeedActionsFailure") ? .failed : .needsUser
        followUp.updatedAt = now.addingTimeInterval(-45 * 60)
        followUp.resultMarkdown = """
        받는 사람: kim@example.com

        김대표님, 오늘 통화 감사합니다.
        논의한 내용을 정리해 보내드립니다. 개정된 덱을 첨부했어요.
        말씀하신 대로 계약서 초안은 금요일까지 검토해 회신드리겠습니다.

        민성 드림
        """
        if afterSend {
            followUp.resultMarkdown? += "\n\n✓ " + L("보냈어요 — kim@example.com", "Sent — kim@example.com")
        }
        if !args.contains("-arcaOpenReview") {
            context.insert(followUp)
            context.insert(TaskStep(taskUID: followUp.uid, text: L("초안 준비됨", "Draft ready"),
                                    kind: .draft, at: now.addingTimeInterval(-3600)))
            if args.contains("-arcaSeedActionsFailure") {
                context.insert(TaskStep(taskUID: followUp.uid,
                                        text: L("보낼 연결이 없어요. 초안을 복사해서 직접 보내 주세요.",
                                                "No sending connection. Copy the draft and send it yourself."),
                                        kind: .failed, at: now))
            }
        }

        let betaMeeting = RecordingSession(
            title: "Beta 10 launch", source: .macMeeting,
            directoryName: "seed-actions-beta-10", createdAt: now.addingTimeInterval(-27 * 3600))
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

        let betaTask = TodoTask(title: "릴리즈 날짜 팀과 확정", actionKind: .send,
                                autonomyRationale: "일정 제안 초안까지 쓸 수 있어요",
                                source: "meeting:seed-actions-beta-10")
        betaTask.uid = betaTaskID
        betaTask.state = .open
        context.insert(betaTask)

        let proposal = ReplyProposal(
            source: "gmail", channel: "kim@example.com", threadTs: "",
            author: "김대표",
            original: "민성님, 오늘 통화 감사합니다. 정리된 회의록과 다음 단계를 공유 부탁드립니다.",
            draft: "김대표님, 오늘 통화 감사합니다.\n논의한 내용을 정리해 보내드립니다. 개정된 덱을 첨부했어요.\n말씀하신 대로 계약서 초안은 금요일까지 검토해 회신드리겠습니다.\n\n민성 드림")
        proposal.subject = "투자 통화: 정리와 다음 단계"
        proposal.question = "김대표님께 후속 메일을 보낼까요?"
        proposal.createdAt = now.addingTimeInterval(-2 * 3600)
        if args.contains("-arcaOpenReview") { context.insert(proposal) }

        if args.contains("-arcaSeedActionsHistory") {
            let archived = RecordingSession(title: "Archived project", source: .macMeeting,
                                            directoryName: "seed-actions-archived",
                                            createdAt: now.addingTimeInterval(-3 * 86400))
            archived.state = .ready
            archived.duration = 600
            archived.note = SessionNote()
            context.insert(archived)
            let completed = TodoTask(title: "Manually completed follow-up", actionKind: .send,
                                     source: "meeting:seed-actions-archived")
            completed.state = .done
            completed.updatedAt = now.addingTimeInterval(-2 * 86400)
            context.insert(completed)
        }

        try? context.save()
    }
}
#endif
