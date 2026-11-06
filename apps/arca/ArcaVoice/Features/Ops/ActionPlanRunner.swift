import Foundation
import SwiftData
import UserNotifications
import ArcaVoiceKit

/// Runs the internal steps of an inbound's action plan — calendar, to-do,
/// follow-up — right after triage, without asking. Each step is claimed
/// before its first await and only marked done after the call succeeded;
/// a ledger keyed by origin + kind means a re-triage or a retry links the
/// earlier result instead of doing it twice.
@MainActor
enum ActionPlanRunner {
    private static let ledgerKey = "planLedger"

    private struct Record: Codable {
        var ref: String?
        var link: String?
        var linked: Bool
    }

    // MARK: Entry points (each persists back to its model's planJSON)

    static func run(_ proposal: ReplyProposal, context: ModelContext) async {
        let sender = proposal.author.isEmpty ? proposal.channel : proposal.author
        let steps = await run(ActionPlan.decode(proposal.planJSON), sender: sender,
                              subject: proposal.subject ?? "", sourceLink: gmailLink(proposal),
                              context: context) {
            proposal.planJSON = ActionPlan.encode($0)
            try? context.save()
        }
        proposal.planJSON = ActionPlan.encode(steps)
        try? context.save()
    }

    static func run(_ task: TodoTask, context: ModelContext) async {
        let steps = await run(ActionPlan.decode(task.planJSON), sender: "", subject: task.title,
                              sourceLink: nil, context: context) {
            task.planJSON = ActionPlan.encode($0)
            try? context.save()
        }
        task.planJSON = ActionPlan.encode(steps)
        try? context.save()
    }

    static func run(_ proposal: ActionProposal, context: ModelContext) async {
        let steps = await run(ActionPlan.decode(proposal.planJSON), sender: proposal.sender,
                              subject: proposal.subject, sourceLink: nil, context: context) {
            proposal.planJSON = ActionPlan.encode($0)
            try? context.save()
        }
        proposal.planJSON = ActionPlan.encode(steps)
        try? context.save()
    }

    /// Marks the reply step after a send attempt (the reply itself is sent by
    /// AmbientOps.approve — this only keeps the card honest).
    static func markReply(_ proposal: ReplyProposal, sent: Bool, error: String? = nil) {
        var steps = ActionPlan.decode(proposal.planJSON)
        guard let i = steps.firstIndex(where: { $0.kind == .reply }) else { return }
        steps[i].status = .running
        if sent { steps[i].finish(ref: nil) } else { steps[i].fail(error ?? "") }
        proposal.planJSON = ActionPlan.encode(steps)
    }

    static func markReplySkipped(_ proposal: ReplyProposal) {
        var steps = ActionPlan.decode(proposal.planJSON)
        guard let i = steps.firstIndex(where: { $0.kind == .reply }) else { return }
        steps[i].status = .skipped
        proposal.planJSON = ActionPlan.encode(steps)
    }

    // MARK: Core

    private static func run(_ input: [PlanStep], sender: String, subject: String, sourceLink: String?,
                            context: ModelContext, persist: ([PlanStep]) -> Void) async -> [PlanStep] {
        var steps = input
        // The event's start, so a "bring X" to-do is due when the visit is.
        let eventStart = steps.first { $0.kind == .calendar }?.startDate
        for i in steps.indices where steps[i].isInternal {
            guard steps[i].begin() else { continue }
            persist(steps)
            if let key = steps[i].dedupeKey, let prior = ledger()[key] {
                steps[i].finish(ref: prior.ref, link: prior.link, linked: prior.linked)
                persist(steps)
                continue
            }
            switch steps[i].kind {
            case .calendar:
                await runCalendar(&steps[i], sender: sender, subject: subject, sourceLink: sourceLink)
            case .todo:
                runTodo(&steps[i], dueFallback: eventStart, context: context)
            case .followup:
                await runFollowup(&steps[i], sender: sender)
            case .reply:
                break
            }
            if steps[i].status == .done, let key = steps[i].dedupeKey {
                remember(key, Record(ref: steps[i].ref, link: steps[i].link, linked: steps[i].linked == true))
            }
            persist(steps)
        }
        return steps
    }

    private static func runCalendar(_ step: inout PlanStep, sender: String, subject: String,
                                    sourceLink: String?) async {
        let connection = CalendarConnection.shared
        await connection.refresh()
        guard connection.isConnected else { step.needConnection(); return }
        guard let start = step.startDate else {
            step.skip(L("시간이 적혀 있지 않아 캘린더엔 넣지 않았어요", "No time given, so I left the calendar alone"))
            return
        }
        let title = step.title.isEmpty ? subject : step.title
        if let existing = await CalendarEventCreator.events(onDayOf: start),
           let match = CalendarDedupe.match(in: existing, title: title, start: start, location: step.location) {
            step.finish(ref: match.id, link: match.link, linked: true)
            return
        }
        var notes: [String] = []
        if let n = step.notes, !n.isEmpty { notes.append(n) }
        if let items = step.items, !items.isEmpty {
            notes.append(L("챙길 것: \(items.joined(separator: ", "))", "Bring: \(items.joined(separator: ", "))"))
        }
        if !sender.isEmpty { notes.append(L("보낸 사람: \(sender)", "From: \(sender)")) }
        if !subject.isEmpty { notes.append(L("메일: \(subject)", "Mail: \(subject)")) }
        if let sourceLink { notes.append(sourceLink) }
        do {
            let created = try await CalendarEventCreator.createEvent(
                title: title, start: start, allDay: step.isAllDay,
                durationMinutes: step.durationMinutes ?? 60, location: step.location,
                notes: notes.joined(separator: "\n"),
                alarms: [86_400, 90 * 60])
            step.finish(ref: created.id, link: created.link)
        } catch {
            step.fail(UserFacingError.message(for: error))
        }
    }

    private static func runTodo(_ step: inout PlanStep, dueFallback: Date?, context: ModelContext) {
        let items = step.items ?? []
        let title = items.isEmpty ? step.title : L("\(items.joined(separator: "·")) 챙기기", "Bring \(items.joined(separator: ", "))")
        let task = TodoTask(title: title, detail: step.notes ?? step.title, source: "plan")
        task.dueAt = step.dueDate ?? dueFallback
        task.autonomyRationale = L("직접 챙겨야 해요.", "You'll need to bring this.")
        context.insert(task)
        do {
            try context.save()
            step.finish(ref: task.uid.uuidString)
        } catch {
            context.delete(task)
            step.fail(UserFacingError.message(for: error))
        }
    }

    private static func runFollowup(_ step: inout PlanStep, sender: String) async {
        guard var fire = step.dueDate else { step.skip(""); return }
        if PlanDate.isDateOnly(step.due) {
            fire = Calendar.current.date(bySettingHour: 9, minute: 0, second: 0, of: fire) ?? fire
        }
        guard fire > .now else {
            step.skip(L("다시 알려드릴 날이 이미 지났어요", "The follow-up date has already passed"))
            return
        }
        let center = UNUserNotificationCenter.current()
        let granted = (try? await center.requestAuthorization(options: [.alert, .sound])) ?? false
        guard granted else { step.needConnection(); return }
        let content = UNMutableNotificationContent()
        content.title = step.title.isEmpty ? L("회신 확인", "Follow up") : step.title
        content.body = sender.isEmpty
            ? L("아직 답이 없어요. 다시 연락해볼까요?", "Still no answer. Want to nudge them?")
            : L("\(sender)에게서 아직 답이 없어요. 다시 연락해볼까요?", "Still no answer from \(sender). Want to nudge them?")
        content.sound = .default
        let comps = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute], from: fire)
        let id = "plan-followup-\(step.dedupeKey ?? UUID().uuidString)"
        let request = UNNotificationRequest(identifier: id, content: content,
                                            trigger: UNCalendarNotificationTrigger(dateMatching: comps, repeats: false))
        do {
            try await center.add(request)
            step.finish(ref: id)
        } catch {
            step.fail(UserFacingError.message(for: error))
        }
    }

    // MARK: Ledger

    private static func ledger() -> [String: Record] {
        guard let data = UserDefaults.standard.data(forKey: ledgerKey),
              let map = try? JSONDecoder().decode([String: Record].self, from: data) else { return [:] }
        return map
    }

    private static func remember(_ key: String, _ record: Record) {
        var map = ledger()
        map[key] = record
        // ponytail: never trimmed; a few hundred bytes per inbound. Cap it if it grows.
        if let data = try? JSONEncoder().encode(map) {
            UserDefaults.standard.set(data, forKey: ledgerKey)
        }
    }

    private static func gmailLink(_ proposal: ReplyProposal) -> String? {
        guard proposal.sourceRaw == "gmail", !proposal.threadTs.isEmpty else { return nil }
        return "https://mail.google.com/mail/u/0/#all/\(proposal.threadTs)"
    }
}

#if DEBUG
extension ActionPlanRunner {
    /// `-arcaSeedPlan` (Debug builds only): files a Hanmi-style inbound the
    /// way triage would — reply card + calendar / to-do / follow-up plan —
    /// and runs it for real against the Simulator's calendar, plus a folded
    /// "sent" card and a card whose calendar isn't connected, so every plan
    /// state can be screenshotted without a Gmail account.
    static func seedIfRequested(context: ModelContext) {
        guard ProcessInfo.processInfo.arguments.contains("-arcaSeedPlan") else { return }
        let origin = ActionPlan.origin(source: "gmail", thread: "seed-hanmi-\(Int(Date.now.timeIntervalSince1970))", body: "")
        let hanmi = ReplyProposal(
            source: "gmail", channel: "susan.song@hanmi.com", threadTs: "",
            author: "susan.song@hanmi.com",
            original: "박민성 대표님, 안녕하세요. 11월 2일 한미은행 서울사무소 방문 일정이 아래와 같이 예약 확인되어 안내드립니다. 일시: 11월 2일(월) 오전 10시, 장소: 한미은행 서울사무소. 신분증과 휴대폰을 지참해주세요. 담당: 김기용 사무소장",
            draft: "김기용 사무소장님께,\n\n안녕하세요. 11월 2일(월) 오전 10시 한미은행 서울사무소 방문 일정 확인 감사합니다. 해당 일정으로 참석하도록 하겠습니다.\n\n감사합니다.")
        hanmi.subject = "RE: [The Zone Bio] Business Checking Account 개설 준비"
        hanmi.question = "한미은행에 방문 일정 확인 답장을 보낼까요?"
        let followup = PlanStep(kind: .followup, title: "한미은행 회신 확인", due: "2026-10-28")
        let internalSteps = [
            PlanStep(kind: .calendar, title: "한미은행 서울사무소 방문", start: "2026-11-02T10:00",
                     durationMinutes: 60, location: "한미은행 서울사무소",
                     notes: "담당: 김기용 사무소장 · 신분증, 휴대폰 지참"),
            PlanStep(kind: .todo, title: "방문 준비물 챙기기", items: ["신분증", "휴대폰"]),
            PlanStep(kind: .reply),
        ]
        hanmi.planJSON = ActionPlan.encode(ActionPlan.stamped(internalSteps, origin: origin))
        context.insert(hanmi)

        // Folded after 보내기.
        let sent = ReplyProposal(source: "gmail", channel: "jiyoon@zer01ne.com", author: "제로원 임유미",
                                 original: "IR Day 발표 순서 확정 안내", draft: "확인했습니다.")
        var sentCal = PlanStep(kind: .calendar, title: "ZER01NE IR Day 발표", start: "2026-10-30T10:20")
        sentCal.begin(); sentCal.finish(ref: "seed")
        var sentReply = PlanStep(kind: .reply)
        sentReply.begin(); sentReply.finish(ref: nil)
        sent.planJSON = ActionPlan.encode([sentCal, sentReply])
        sent.stateRaw = "sent"
        sent.sentAt = .now.addingTimeInterval(-600)
        sent.createdAt = .now.addingTimeInterval(-7200)
        context.insert(sent)

        // A calendar step that couldn't run: not connected / failed.
        let pending = ReplyProposal(source: "gmail", channel: "ops@kotra.or.kr", author: "KOTRA 실리콘밸리",
                                    original: "11월 5일(목) 오후 3시 화상 미팅 가능 여부 회신 부탁드립니다.",
                                    draft: "11월 5일 오후 3시 가능합니다.")
        pending.question = "KOTRA에 11월 5일 미팅 가능하다고 답장할까요?"
        pending.createdAt = .now.addingTimeInterval(-3600)
        var needs = PlanStep(kind: .calendar, title: "KOTRA 화상 미팅", start: "2026-11-05T15:00")
        needs.begin(); needs.needConnection()
        var failed = PlanStep(kind: .todo, title: "회사 소개서 최신본 준비")
        failed.begin(); failed.fail("seed")
        pending.planJSON = ActionPlan.encode([needs, failed, PlanStep(kind: .reply)])
        context.insert(pending)
        try? context.save()

        Task { @MainActor in
            await run(hanmi, context: context)
            // The follow-up is a promise ("다시 알려드릴게요"), shown as ○; the
            // Simulator can't pre-grant notifications, so it isn't scheduled here.
            var steps = ActionPlan.decode(hanmi.planJSON)
            steps.append(ActionPlan.stamped([followup], origin: origin)[0])
            hanmi.planJSON = ActionPlan.encode(steps)
            try? context.save()
        }
    }
}
#endif
