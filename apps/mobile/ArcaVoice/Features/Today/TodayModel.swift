import Foundation
import SwiftData
import SwiftUI
import ArcaVoiceKit

/// Gathers Today's cards from systems that already exist, read-only, and runs
/// a tapped card through that system's own approval path:
///
/// - `ReplyProposal` (mail/Slack triage): `AmbientOps.approve`, which claims
///   the proposal before sending and marks it `sent` only on success.
/// - `TodoTask` in `.needsUser`: `TaskDesk.approve`, which marks `.done` only
///   with delivery evidence.
/// - `ActionProposal` (calendar/task from mail): `ProposalEngine.accept`,
///   which writes to EventKit and marks `accepted` only on success.
/// - `GET /api/arca/now` (ranked on the Mac mini by `now_card.py`): read only;
///   the button opens the place it belongs and is never counted as done.
@MainActor
@Observable
final class TodayModel {
    private(set) var flow = TodayFlow(items: [])
    private(set) var load: TodayLoad = .loading
    private var nowStatus: TodayLoad.NowStatus = .loading
    private var nowCards: [TodayInputs.Now] = []
    private var lastLocal = TodayInputs()

    /// Test seam: replaces the network read. Returns the HTTP status and body.
    @ObservationIgnored var fetchNow: @Sendable () async -> (Int, Data)? = TodayModel.liveFetchNow
    /// Test seam: replaces the existing approval paths.
    @ObservationIgnored var runner: TodayRunner = .live

    var face: TodayFace { TodayFace.make(flow: flow, load: load) }
    /// The decision sheet (phone). UI state only; opening it never runs anything.
    var sheetOpen = false

    func openSheet() { flow.preselect(); sheetOpen = true }
    func closeSheet() { sheetOpen = false }
    func choose(_ id: String) { flow.choose(id) }

    /// True when the stores hold a card Today would show (the same filters as
    /// `rebuild`). Hosts use it to open Today by themselves only when it has work.
    static func hasWaiting(tasks: [TodoTask], replies: [ReplyProposal], proposals: [ActionProposal]) -> Bool {
        replies.contains { $0.stateRaw == "proposed" || $0.stateRaw == "failed" }
            || proposals.contains { $0.stateRaw == "proposed" }
            || tasks.contains { $0.state == .needsUser && TaskDesk.isExternal($0.actionKind)
                && !$0.isMacMiniHandoff && !ActionsTaskInfo.hasUnconfirmedDelivery($0) }
    }

    /// Rebuilds from the stores. Keeps the current card and its phase when
    /// nothing about the queue changed, so a refresh never resets a tap.
    func rebuild(tasks: [TodoTask], replies: [ReplyProposal], proposals: [ActionProposal]) {
        var inputs = TodayInputs()
        inputs.replies = replies
            .filter { $0.stateRaw == "proposed" || $0.stateRaw == "failed" }
            .sorted { $0.createdAt > $1.createdAt }
            .map { .init(id: $0.uid, author: $0.author, question: $0.question, failed: $0.stateRaw == "failed",
                         to: $0.sourceRaw == "gmail" ? $0.channel : nil, attachment: $0.attachmentName) }
        inputs.tasks = tasks
            .filter { $0.state == .needsUser && TaskDesk.isExternal($0.actionKind) && !ActionsTaskInfo.hasUnconfirmedDelivery($0) }
            .sorted { $0.updatedAt > $1.updatedAt }
            .map { .init(id: $0.uid, title: $0.title, isSend: $0.actionKind == .send, dueAt: $0.dueAt,
                         macMini: $0.isMacMiniHandoff, draft: $0.resultMarkdown) }
        inputs.proposals = proposals
            .filter { $0.stateRaw == "proposed" }
            .sorted { $0.createdAt > $1.createdAt }
            .map { .init(id: $0.uid, isCalendar: $0.kindRaw == "calendar", question: $0.question, summary: $0.summary,
                         start: ($0.payload["start"] as? String).flatMap(TodayModel.parseISO),
                         alternatives: ($0.payload["alternatives"] as? [String]) ?? []) }
        lastLocal = inputs
        apply()
    }

    private func apply() {
        var inputs = lastLocal
        inputs.now = nowCards
        let items = TodayQueue.build(inputs)
        let localCount = inputs.replies.count + inputs.tasks.filter { !$0.macMini }.count + inputs.proposals.count
        load = TodayLoad.resolve(local: localCount, now: nowStatus)
        // Mid-decision (working, failed, unconfirmed, or an option chosen): don't rebuild
        // under the user. The refresh runs again after the card is resolved.
        if flow.isBusy { return }
        // Mid-session: never resurrect a card already handled or handed off.
        let seen = Set(flow.handled + flow.handedOff)
        let fresh = items.filter { !seen.contains($0.id) }
        if fresh.map(\.id) == flow.items.dropFirst(flow.index).map(\.id) { return }
        if !seen.isEmpty, fresh.isEmpty { return }   // stay on the all-done screen
        // Keep the session's confirmed and handed-off cards so done icons and counts survive.
        flow = flow.replacingRemaining(with: fresh)
    }

    /// Reads the Mac mini's ranking. Network faults never clear local cards.
    func refreshNow() async {
        guard let (status, data) = await fetchNow() else {
            if nowCards.isEmpty { nowStatus = .unreachable }
            apply(); return
        }
        switch status {
        case 200:
            if let card = NowCard.decode(data) {
                let all = [TodayInputs.Now(title: card.title, kind: card.kind, dueAt: card.dueAt, deeplink: card.deeplink)]
                    + card.next.map { TodayInputs.Now(title: $0.title, kind: $0.kind, dueAt: $0.dueAt, deeplink: nil) }
                nowCards = all.filter { $0.kind != "calm" }
                nowStatus = nowCards.isEmpty ? .calm : .cards(nowCards.count)
            } else if nowCards.isEmpty {
                nowStatus = .unreachable
            }
        case 401, 403:
            nowCards = []; nowStatus = .notLinked
        case 404:
            // A missing route is not a verified calm day.
            if nowCards.isEmpty { nowStatus = .unreachable }
        default:
            if nowCards.isEmpty { nowStatus = .unreachable }
        }
        apply()
    }

    nonisolated static func parseISO(_ s: String) -> Date? {
        let f = ISO8601DateFormatter()
        if let d = f.date(from: s) { return d }
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f.date(from: s)
    }

    nonisolated static func liveFetchNow() async -> (Int, Data)? {
        guard let token = ArcaCloudAccount.storedToken else { return (401, Data()) }
        var request = URLRequest(url: ArcaConfig.cloudEndpoint("api/arca/now"))
        request.setValue(token, forHTTPHeaderField: "x-arca-device")
        request.cachePolicy = .reloadIgnoringLocalCacheData
        request.timeoutInterval = 12
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              let http = response as? HTTPURLResponse else { return nil }
        return (http.statusCode, data)
    }

    // MARK: Taps

    /// The primary button. The only path that can approve anything.
    func primary(context: ModelContext, open: @escaping (String) -> Void) async {
        switch face.kind {
        case .notLinked:
            open("settings")
            return
        case .offline:
            nowStatus = .loading; apply()
            await refreshNow()
            return
        case .card:
            break
        case .done:
            open("tasks")   // read-only: the summary is the existing task list
            return
        default:
            return
        }
        if case .failed(let reason) = flow.phase, let fix = TodayText.fixRoute(for: reason) {
            open(fix)
            // The card stays; after the fix, the next tap retries it.
            flow.clearFailure()
            return
        }
        if case .unconfirmed = flow.phase {
            // Never resend: open the task list to check what went out.
            open("tasks")
            flow.handOffCurrent()
            apply()
            return
        }
        let chosen = flow.current?.options.first { $0.id == flow.chosen }
        guard var item = flow.tap() else { return }
        // The runner sees only the option the user picked (if any).
        item.options = chosen.map { [$0] } ?? []
        let outcome = await runner.run(item, context, open)
        // The sheet closes either way: success moves on, failure shows the problem on the card.
        sheetOpen = false
        flow.finish(outcome)
        // Store changes that landed while the card was working were skipped; pick them up now.
        apply()
    }

    func later() { flow.later() }

    /// Render and test fixtures.
    func seed(_ items: [TodayItem], load: TodayLoad = .ready) {
        flow = TodayFlow(items: items); self.load = load
    }
    func seedPhase(_ change: (inout TodayFlow) -> Void) { change(&flow) }
}

/// Runs one tapped card through its existing system. Swappable for tests.
struct TodayRunner {
    var run: @MainActor (TodayItem, ModelContext, @escaping (String) -> Void) async -> TodayFlow.Outcome

    static let live = TodayRunner { item, context, open in
        switch (item.source, item.action) {
        case (_, .open(let route)):
            open(route)
            return .handedOff
        case (.reply(let id), .approve):
            guard let p = try? context.fetch(FetchDescriptor<ReplyProposal>(predicate: #Predicate { $0.uid == id })).first
            else { return .failed(L("이미 처리됐어요", "Already handled")) }
            await AmbientOps.shared.approve(p, context: context)
            if p.stateRaw == "sent" { return .verified }
            return .failed(short(AmbientOps.shared.failureReasons[p.uid]) ?? L("보내지 못했어요", "Couldn't send"))
        case (.task(let id), .approve):
            guard let t = try? context.fetch(FetchDescriptor<TodoTask>(predicate: #Predicate { $0.uid == id })).first
            else { return .failed(L("이미 처리됐어요", "Already handled")) }
            guard let desk = TaskEngine.shared.desk else { return .failed(L("보낼 연결이 없어요", "No way to send")) }
            await desk.approve(t)
            if t.state == .done { return .verified }
            // Delivery may have gone out without evidence: never offer a blind resend here.
            return ActionsTaskInfo.hasUnconfirmedDelivery(t)
                ? .unconfirmed(L("보냈는지 확인이 필요해요", "Check whether it went out"))
                : .failed(L("보내지 못했어요", "Couldn't send"))
        case (.proposal(let id), .approve):
            guard let p = try? context.fetch(FetchDescriptor<ActionProposal>(predicate: #Predicate { $0.uid == id })).first
            else { return .failed(L("이미 처리됐어요", "Already handled")) }
            // The user picked another proposed time: use it for this accept only. The
            // engine reads `start` + `durationMinutes`, so the length is kept.
            let original = p.payloadJSON
            if let start = item.options.first?.value {
                var payload = p.payload
                payload["start"] = start
                if let data = try? JSONSerialization.data(withJSONObject: payload), let json = String(data: data, encoding: .utf8) {
                    p.payloadJSON = json
                }
            }
            await ProposalEngine.shared.accept(p, context: context)
            if p.stateRaw == "accepted" { return .verified }
            p.payloadJSON = original
            try? context.save()
            return .failed(short(p.note) ?? L("넣지 못했어요", "Couldn't add it"))
        case (.now, .approve):
            return .failed(L("여기서는 열기만 해요", "Open it to handle"))
        }
    }

    /// Problem lines stay one short line.
    static func short(_ s: String?) -> String? {
        guard let s, !s.isEmpty else { return nil }
        let first = s.components(separatedBy: CharacterSet(charactersIn: ".\n—")).first ?? s
        return first.split(whereSeparator: \.isWhitespace).prefix(6).joined(separator: " ")
    }
}
