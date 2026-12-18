import Foundation
#if canImport(ArcaVoiceKit)
import ArcaVoiceKit
#endif

/// The Today screen's rules, kept free of SwiftUI and SwiftData so they can be
/// checked on their own (`apps/mobile/TodayChecks`).
///
/// Today never owns work. Every card points back at something an existing
/// system already holds: an approval-gated reply or task, a calendar
/// proposal, or the Mac mini's `GET /api/arca/now` ranking. The screen only
/// orders them, shows one at a time, and records what a tap actually did.
enum TodayObject: String, Sendable, Equatable, CaseIterable {
    /// A message waiting to go out.
    case letter
    /// A bill, invoice or money decision.
    case card
    /// Something with a time on it.
    case calendar
    /// Anything to read or file.
    case documents
}

/// Which existing system a card came from. The action button routes back to
/// that system's own approval path; Today never sends by itself.
enum TodaySource: Sendable, Equatable {
    /// `ReplyProposal`: AmbientOps.approve after an explicit tap.
    case reply(UUID)
    /// `TodoTask` in `.needsUser`: TaskDesk.approve after an explicit tap.
    case task(UUID)
    /// `ActionProposal`: ProposalEngine.accept after an explicit tap.
    case proposal(UUID)
    /// The Mac mini's Now card or its `next` items. Read-only here: the
    /// action opens the place where it can be handled.
    case now(index: Int)
}

/// What the primary button does. Only `.approve` changes anything outside
/// the app, and it is only ever invoked through `TodayFlow.tap`.
enum TodayAction: Sendable, Equatable {
    case approve
    case open(String)
}

/// The small black chip above the hero: one icon and one word.
enum TodayChip: String, Sendable, Equatable {
    case invite, clash, claim, reply, summary

    var word: String {
        switch self {
        case .invite: return L("초대", "Invite")
        case .clash: return L("겹침", "Clash")
        case .claim: return L("청구", "Claim")
        case .reply: return L("답장", "Reply")
        case .summary: return L("요약", "Summary")
        }
    }
}

/// One pre-chosen choice in the sheet. Choosing it only rewrites the button
/// label; the action still runs through the card's own approval path on tap.
struct TodayOption: Sendable, Equatable, Identifiable {
    var id: String
    /// Small line on top ("수 12월 2일").
    var small: String
    /// Big line ("2:30").
    var big: String
    /// The button label once this option is chosen ("수 2:30으로 보내기").
    var action: String
    /// What the approval path uses when this option is chosen (an ISO start time).
    var value: String? = nil
    /// Short parts for the hero object: weekday, day number, short time ("화", "1", "10:00").
    var parts: [String] = []
}

struct TodayDetail: Sendable, Equatable {
    var symbol: String
    var text: String
}

/// One labelled fact on the decision area: recipient, attachment, amount, deadline.
struct TodayFact: Sendable, Equatable {
    enum Kind: String, Sendable { case to, attachment, amount, due, when }
    var kind: Kind
    var value: String

    var label: String {
        switch kind {
        case .to: return L("받는 사람", "To")
        case .attachment: return L("첨부", "Attachment")
        case .amount: return L("금액", "Amount")
        case .due: return L("마감", "Due")
        case .when: return L("일시", "When")
        }
    }
}

struct TodayItem: Sendable, Equatable, Identifiable {
    var id: String
    var source: TodaySource
    /// The one message: a headline of at most six visible words.
    var title: String
    /// The prepared decision, said on the one button.
    var buttonTitle: String
    var action: TodayAction
    var object: TodayObject
    /// Lower comes first.
    var rank: Int
    var dueAt: Date?
    /// One word printed on the prop as its wink ("답장", "청구", "마감").
    var stamp: String? = nil
    /// Key facts for deciding without opening anything (sheet / Mac decision area).
    var facts: [TodayFact] = []
    var chip: TodayChip = .summary
    /// The header's second line: what to do now ("보험 청구부터 보내요").
    var lead: String = ""
    /// One caption line under the hero, and its small sub line.
    var caption: String = ""
    var sub: String = ""
    /// Words printed on the hero object (document names, times). Display only.
    var labels: [String] = []
    /// The sheet's pre-chosen options. Empty = the sheet shows the facts.
    var options: [TodayOption] = []
    /// The option Arca recommends; the sheet opens with it selected.
    var preferred: String? = nil
    /// Up to three small detail rows under the caption: (SF symbol, short text).
    var details: [TodayDetail] = []

    var needsApproval: Bool { action == .approve }
}

/// Inputs gathered from existing stores. Plain values so the ranking can be
/// tested without a model container.
struct TodayInputs: Sendable {
    struct Reply: Sendable {
        var id: UUID
        var author: String
        var question: String?
        var failed: Bool
        var to: String? = nil
        var attachment: String? = nil
    }
    struct Task: Sendable {
        var id: UUID
        var title: String
        var isSend: Bool
        var dueAt: Date?
        var macMini: Bool
        /// The draft text, only scanned for a recipient and an amount.
        var draft: String? = nil
    }
    struct Proposal: Sendable {
        var id: UUID
        var isCalendar: Bool
        var question: String
        var summary: String
        var start: Date? = nil
        /// Alternative ISO start times the source proposed (none from the engine yet).
        var alternatives: [String] = []
    }
    struct Now: Sendable {
        var title: String
        var kind: String
        var dueAt: Date?
        var deeplink: String?
    }

    var replies: [Reply] = []
    var tasks: [Task] = []
    var proposals: [Proposal] = []
    /// Index 0 is the Mac mini's top card, then its `next` items.
    var now: [Now] = []
}

enum TodayQueue {
    /// Most cards the screen ever lines up. One is shown at a time.
    static let limit = 5

    static func build(_ inputs: TodayInputs) -> [TodayItem] {
        var items: [TodayItem] = []
        for reply in inputs.replies {
            let who = TodayText.shortName(reply.author)
            items.append(TodayItem(
                id: "reply:\(reply.id)", source: .reply(reply.id),
                title: TodayText.ready(L("\(who)님 답장", "Reply to \(who)")),
                buttonTitle: reply.failed ? L("다시 보내기", "Send again") : L("답장 보내기", "Send reply"),
                action: .approve, object: .letter, rank: 10, dueAt: nil, stamp: L("답장", "Reply"),
                facts: TodayFacts.make(to: reply.to, attachment: reply.attachment),
                chip: .reply, lead: TodayText.lead(L("\(who)님 답장부터 보내요", "Reply to \(who) first")),
                caption: who, sub: L("답장 초안이 준비됐어요", "A reply draft is ready"),
                labels: [who]))
        }
        for task in inputs.tasks where !task.macMini {
            items.append(TodayItem(
                id: "task:\(task.id)", source: .task(task.id),
                title: TodayText.ready(task.title),
                buttonTitle: task.isSend ? L("이대로 보내기", "Send as drafted") : L("이대로 진행", "Go ahead"),
                action: .approve,
                object: TodayText.object(for: task.title, fallback: task.isSend ? .letter : .documents),
                rank: task.dueAt == nil ? 20 : 5, dueAt: task.dueAt, stamp: TodayText.stampWord(task.title),
                facts: TodayFacts.make(to: TodayFacts.email(in: task.draft), amount: TodayFacts.amount(in: task.title + " " + (task.draft ?? "")),
                                       due: task.dueAt),
                chip: TodayText.chip(for: task.title, send: task.isSend),
                lead: TodayText.lead(TodayText.first(task.title)),
                caption: TodayText.headline(task.title), sub: L("초안이 준비됐어요", "The draft is ready")))
        }
        for proposal in inputs.proposals {
            items.append(TodayItem(
                id: "proposal:\(proposal.id)", source: .proposal(proposal.id),
                title: TodayText.headline(proposal.summary.isEmpty ? proposal.question : proposal.summary),
                buttonTitle: proposal.isCalendar ? L("캘린더에 넣기", "Add to calendar") : L("할 일에 넣기", "Add to tasks"),
                action: .approve, object: proposal.isCalendar ? .calendar : .documents, rank: 30, dueAt: proposal.start,
                facts: TodayFacts.make(when: proposal.start),
                chip: .invite,
                lead: TodayText.lead(L("일정 하나 넣어요", "Add one event")),
                caption: TodayText.headline(proposal.summary.isEmpty ? proposal.question : proposal.summary),
                sub: proposal.start.map { TodayFacts.day($0, time: true) } ?? "",
                options: TodayFacts.slots(proposal.alternatives)))
        }
        let localKeys = Set(inputs.replies.map { TodayText.key(L("\(TodayText.shortName($0.author))님 답장", "Reply to \(TodayText.shortName($0.author))")) }
                            + inputs.tasks.map { TodayText.key($0.title) }
                            + inputs.proposals.map { TodayText.key($0.summary.isEmpty ? $0.question : $0.summary) })
        for (index, card) in inputs.now.enumerated() where card.kind != "calm" {
            let title = TodayText.headline(card.title)
            // The local queue already holds the same thing (matched on the undecorated headline).
            let key = TodayText.key(card.title)
            if !key.isEmpty, localKeys.contains(key) { continue }
            let urgent = card.kind == "flight" || card.kind == "deadline"
            items.append(TodayItem(
                id: "now:\(index):\(card.title)", source: .now(index: index),
                title: title,
                buttonTitle: TodayText.nowButton(card.kind),
                action: .open(TodayText.route(card.deeplink, kind: card.kind)),
                object: TodayText.object(for: card.title, fallback: TodayText.object(forKind: card.kind)),
                // The Mac mini already ranked these; keep its order behind cards that are ready to approve.
                rank: (urgent ? 1 : 40) + index, dueAt: card.dueAt, stamp: TodayText.stampWord(card.title),
                facts: TodayFacts.make(due: card.dueAt),
                chip: card.kind == "reply" ? .reply : TodayText.chip(for: card.title, send: false),
                lead: TodayText.lead(L("이것부터 봐요", "Look at this first")),
                caption: title, sub: TodayText.nowSub(card.kind)))
        }
        return Array(items.enumerated().sorted { a, b in
            a.element.rank != b.element.rank ? a.element.rank < b.element.rank : a.offset < b.offset
        }.map(\.element).prefix(limit))
    }
}

/// What the sources said, so the screen never shows a fake empty day.
enum TodayLoad: Sendable, Equatable {
    case loading
    /// Cards available.
    case ready
    /// Nothing waiting and the Now card answered. Only this may say all done.
    case clear
    /// Nothing local and the Now card could not be fetched.
    case offline
    /// The Now card was refused (device not linked) and nothing local waits.
    case notLinked

    static func resolve(local: Int, now: NowStatus) -> TodayLoad {
        if local > 0 { return .ready }
        switch now {
        case .loading: return .loading
        case .cards(let n): return n > 0 ? .ready : .clear
        case .calm: return .clear
        case .unreachable: return .offline
        case .notLinked: return .notLinked
        }
    }

    enum NowStatus: Sendable, Equatable {
        case loading
        /// Non-calm cards available.
        case cards(Int)
        /// The Mac mini said nothing is urgent.
        case calm
        case unreachable
        case notLinked
    }
}

/// One tap at a time. A card only counts as done when its source reports a
/// verified outcome; failures keep it on screen with the reason.
struct TodayFlow: Sendable, Equatable {
    /// The option chosen in the sheet for the current card. Display only: it
    /// rewrites the button; the tap still runs the card's own approval path.
    private(set) var chosen: String?

    enum Phase: Sendable, Equatable {
        case showing
        case working
        case failed(String)
        /// Delivery unknown: the card stays, a tap only hands it off to be checked.
        case unconfirmed(String)
        /// The queue ran out. `handled` counts only source-confirmed cards.
        case allDone(handled: Int, handedOff: Int)
    }

    enum Outcome: Sendable, Equatable {
        /// The source confirmed the action (sent, accepted, opened).
        case verified
        /// The card was opened elsewhere (chat, calendar). Moves on, never counted as done.
        case handedOff
        /// The source reported a problem. Never counted as done.
        case failed(String)
        /// It may have gone out without evidence. Never counted as done and never
        /// retried from Today: the card's button only opens the task to check.
        case unconfirmed(String)
    }

    private(set) var items: [TodayItem]
    private(set) var index = 0
    private(set) var handled: [String] = []
    private(set) var handedOff: [String] = []
    /// Cards put back with "later", in that order; a refresh keeps them at the back.
    private(set) var postponed: [String] = []
    private(set) var phase: Phase = .showing

    init(items: [TodayItem]) {
        self.items = items
        if items.isEmpty { phase = .allDone(handled: 0, handedOff: 0) }
    }

    var current: TodayItem? {
        if case .allDone = phase { return nil }
        return items.indices.contains(index) ? items[index] : nil
    }

    var remaining: Int { max(0, items.count - index) }

    /// The only entry point that may lead to an approval. Returns the card the
    /// caller should run through its source's existing path, or nil when the
    /// tap must be ignored (already working, or nothing showing).
    mutating func tap() -> TodayItem? {
        guard let item = current else { return nil }
        switch phase {
        case .showing, .failed: phase = .working; return item
        case .working, .allDone, .unconfirmed: return nil
        }
    }

    /// Selects Arca's recommended option if nothing is chosen yet (sheet open).
    mutating func preselect() {
        guard chosen == nil, let item = current, !item.options.isEmpty else { return }
        chosen = item.preferred.flatMap { p in item.options.first { $0.id == p }?.id } ?? item.options.first?.id
    }

    /// Chooses one of the current card's pre-chosen options. Never runs anything.
    mutating func choose(_ id: String) {
        guard let item = current, item.options.contains(where: { $0.id == id }), phase != .working else { return }
        chosen = id
    }

    /// The button label: the chosen option's concrete action, or the card's default.
    var buttonTitle: String? {
        guard let item = current else { return nil }
        return item.options.first { $0.id == chosen }?.action ?? item.buttonTitle
    }

    /// Records what the source said happened to the card that was tapped.
    mutating func finish(_ outcome: Outcome) {
        guard phase == .working, let item = current else { return }
        switch outcome {
        case .verified, .handedOff:
            if outcome == .verified { handled.append(item.id) } else { handedOff.append(item.id) }
            index += 1
            chosen = nil
            phase = index < items.count ? .showing : .allDone(handled: handled.count, handedOff: handedOff.count)
        case .failed(let reason):
            phase = .failed(reason)
        case .unconfirmed(let reason):
            phase = .unconfirmed(reason)
        }
    }

    /// The user opened an unconfirmed card's task to check it: it moves on,
    /// not counted as done.
    mutating func handOffCurrent() {
        guard let item = current else { return }
        handedOff.append(item.id)
        index += 1
        chosen = nil
        phase = index < items.count ? .showing : .allDone(handled: handled.count, handedOff: handedOff.count)
    }

    /// After the user opened the fix (settings), the card may be retried with a fresh tap.
    mutating func clearFailure() {
        if case .failed = phase { phase = .showing }
    }

    /// True while a card is mid-decision: a refresh must not rebuild the queue.
    var isBusy: Bool {
        switch phase {
        case .working, .failed, .unconfirmed: return true
        default: return chosen != nil
        }
    }

    /// The same session with a new set of waiting cards (store refresh).
    /// Confirmed and handed-off cards, and their done icons, are kept.
    func replacingRemaining(with fresh: [TodayItem]) -> TodayFlow {
        let kept = items.filter { handled.contains($0.id) || handedOff.contains($0.id) }
        // Postponed cards stay at the back, in the order they were put there.
        let front = fresh.filter { !postponed.contains($0.id) }
        let back = postponed.compactMap { id in fresh.first { $0.id == id } }
        var next = TodayFlow(items: kept + front + back)
        next.handled = handled
        next.handedOff = handedOff
        next.postponed = postponed.filter { id in fresh.contains { $0.id == id } }
        next.index = kept.count
        next.phase = fresh.isEmpty ? .allDone(handled: handled.count, handedOff: handedOff.count) : .showing
        return next
    }

    /// Puts the card at the back without counting it as done.
    mutating func later() {
        guard current != nil, phase != .working, remaining > 1 else { return }
        let moved = items.remove(at: index)
        items.append(moved)
        postponed.removeAll { $0 == moved.id }
        postponed.append(moved.id)
        phase = .showing
        chosen = nil
    }
}

/// Copy helpers. The word-count rule is enforced here, in one place.
enum TodayText {
    static let maxTitleWords = 6

    /// Visible words: whitespace-separated runs that contain a letter or digit.
    static func words(_ s: String) -> Int {
        s.split(whereSeparator: \.isWhitespace).filter { $0.contains { $0.isLetter || $0.isNumber } }.count
    }

    /// Trims a source title to at most six words, dropping the bookkeeping
    /// that often trails plan items.
    static func headline(_ raw: String) -> String {
        var s = raw.replacingOccurrences(of: "**", with: "")
        for cut in [" — ", " – ", " - ", ": ", " (", "(", "[", " · ", "\n", ", "] {
            if let r = s.range(of: cut), r.lowerBound > s.startIndex { s = String(s[..<r.lowerBound]) }
        }
        let parts = s.split(whereSeparator: \.isWhitespace)
        return parts.prefix(maxTitleWords).joined(separator: " ")
            .trimmingCharacters(in: CharacterSet.punctuationCharacters.union(.whitespaces))
    }

    /// A comparison key: the headline without spaces, punctuation or honorifics.
    static func key(_ raw: String) -> String {
        headline(raw).lowercased().replacingOccurrences(of: "님", with: "")
            .filter { $0.isLetter || $0.isNumber }
    }

    /// The header's second line, capped at six words like every big line.
    static func lead(_ raw: String) -> String {
        raw.split(whereSeparator: \.isWhitespace).prefix(maxTitleWords).joined(separator: " ")
    }

    /// "보험 청구 발송" → "보험 청구부터 보내요": the first noun plus what to do.
    static func first(_ raw: String) -> String {
        let h = headline(raw)
        let t = h.lowercased()
        let who = h.split(whereSeparator: \.isWhitespace).first.map(String.init) ?? h
        if t.contains("청구") { return L("\(who) 청구부터 보내요", "Send the \(who) claim first") }
        if ["답장", "회신", "reply"].contains(where: t.contains) { return L("\(who) 답장부터 보내요", "Reply to \(who) first") }
        if ["요청", "물어", "ask"].contains(where: t.contains) { return L("\(who) 요청부터 보내요", "Send the \(who) request first") }
        if ["신청", "apply"].contains(where: t.contains) { return L("\(who) 신청부터 해요", "Do the \(who) application first") }
        return L("\(who)부터 처리해요", "Start with \(who)")
    }

    static func chip(for title: String, send: Bool) -> TodayChip {
        let t = title.lowercased()
        if ["청구", "claim", "결제", "invoice", "납부"].contains(where: t.contains) { return .claim }
        if ["답장", "회신", "reply"].contains(where: t.contains) { return .reply }
        if ["미팅", "회의", "일정", "점심", "meeting"].contains(where: t.contains) { return .invite }
        return send ? .reply : .summary
    }

    static func nowSub(_ kind: String) -> String {
        switch kind {
        case "reply": return L("답장할 차례예요", "Your turn to reply")
        case "deadline": return L("오늘 마감이에요", "Due today")
        case "flight": return L("곧 출발해요", "Leaving soon")
        default: return L("Mac mini가 골라 줬어요", "Picked by your Mac mini")
        }
    }

    /// The prop's one-word wink, taken from what the item is about.
    static func stampWord(_ title: String) -> String? {
        let t = title.lowercased()
        for (keys, word) in [(["청구", "claim"], L("청구", "Claim")), (["마감", "deadline", "due"], L("마감", "Due")),
                             (["결제", "납부", "pay", "invoice"], L("결제", "Pay")), (["답장", "회신", "reply"], L("답장", "Reply")),
                             (["신청", "apply", "application"], L("신청", "Apply"))] where keys.contains(where: t.contains) {
            return word
        }
        return nil
    }

    /// A prepared item as a 해요체 message: "<what> 준비됐어요", still six words or fewer.
    static func ready(_ raw: String) -> String {
        let what = headline(raw).split(whereSeparator: \.isWhitespace).prefix(maxTitleWords - 1).joined(separator: " ")
        return L("\(what) 준비됐어요", "\(what) is ready")
    }

    /// The fix a failure points to, when the reason names a missing connection.
    static func fixRoute(for reason: String) -> String? {
        let r = reason.lowercased()
        return ["연결", "끊", "connect", "gmail", "slack", "로그인", "sign in"].contains(where: r.contains) ? "settings" : nil
    }

    static func shortName(_ raw: String) -> String {
        let name = raw.components(separatedBy: "<").first?.trimmingCharacters(in: .whitespaces) ?? ""
        let s = name.isEmpty ? raw.trimmingCharacters(in: CharacterSet(charactersIn: "<> ")) : name
        let first = s.split(whereSeparator: \.isWhitespace).prefix(2).joined(separator: " ")
        return first.hasSuffix("님") ? String(first.dropLast()) : first
    }


    static func object(forKind kind: String) -> TodayObject {
        switch kind {
        case "flight", "deadline": return .calendar
        case "reply": return .letter
        case "approval": return .card
        default: return .documents
        }
    }

    /// A money word wins over the kind: an approval to pay reads as a card.
    static func object(for title: String, fallback: TodayObject) -> TodayObject {
        let t = title.lowercased()
        if ["결제", "인보이스", "송금", "납부", "invoice", "payment", "$", "₩", "฿", "세금계산서"].contains(where: t.contains) {
            return .card
        }
        if ["미팅", "회의", "일정", "점심", "마감", "meeting", "lunch", "deadline"].contains(where: t.contains) { return .calendar }
        if ["답장", "회신", "메일", "reply", "email"].contains(where: t.contains) { return .letter }
        return fallback
    }


    static func nowButton(_ kind: String) -> String {
        switch kind {
        case "reply": return L("대화 열기", "Open chat")
        case "approval": return L("결재 보기", "See approval")
        default: return L("열어 보기", "Open it")
        }
    }

    /// Only routes the app already understands.
    static func route(_ deeplink: String?, kind: String) -> String {
        let known = ["chat", "tasks", "actions", "library", "profile"]
        if let deeplink, let host = URL(string: deeplink)?.host, known.contains(host) { return host }
        return kind == "reply" ? "chat" : "tasks"
    }
}

/// Pulls decision facts out of fields the sources already hold. Never guesses:
/// a fact only appears when the text plainly contains it.
enum TodayFacts {
    static func make(to: String? = nil, attachment: String? = nil, amount: String? = nil,
                     due: Date? = nil, when: Date? = nil) -> [TodayFact] {
        var out: [TodayFact] = []
        if let to, !to.isEmpty { out.append(.init(kind: .to, value: to)) }
        if let attachment, !attachment.isEmpty { out.append(.init(kind: .attachment, value: attachment)) }
        if let amount { out.append(.init(kind: .amount, value: amount)) }
        if let due { out.append(.init(kind: .due, value: day(due))) }
        if let when { out.append(.init(kind: .when, value: day(when, time: true))) }
        return out
    }

    /// Sheet options from ISO start times: "수 12월 2일" over "2:30", button "수 2:30으로 넣기".
    static func slots(_ isos: [String]) -> [TodayOption] {
        let parse = ISO8601DateFormatter()
        let local = ISO8601DateFormatter(); local.formatOptions = [.withFullDate, .withTime, .withColonSeparatorInTime]
        local.timeZone = .current
        return isos.prefix(3).enumerated().compactMap { i, iso in
            guard let d = parse.date(from: iso) ?? local.date(from: iso) else { return nil }
            let dayF = DateFormatter(); dayF.locale = Locale(identifier: L("ko_KR", "en_US")); dayF.setLocalizedDateFormatFromTemplate("EEE MMMd")
            let timeF = DateFormatter(); timeF.locale = Locale(identifier: L("ko_KR", "en_US")); timeF.setLocalizedDateFormatFromTemplate("h:mm")
            let wd = DateFormatter(); wd.locale = Locale(identifier: L("ko_KR", "en_US")); wd.setLocalizedDateFormatFromTemplate("EEE")
            let t = timeF.string(from: d)
            let short = DateFormatter(); short.locale = Locale(identifier: "en_US_POSIX"); short.dateFormat = "h:mm"
            let day = String(Calendar(identifier: .gregorian).component(.day, from: d))
            return TodayOption(id: "slot\(i)", small: dayF.string(from: d), big: t,
                               action: L("\(wd.string(from: d)) \(t)으로 넣기", "Add \(wd.string(from: d)) \(t)"), value: iso,
                               parts: [wd.string(from: d), day, short.string(from: d)])
        }
    }

    static func email(in text: String?) -> String? {
        guard let text, let r = text.range(of: #"[A-Z0-9a-z._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}"#, options: .regularExpression)
        else { return nil }
        return String(text[r])
    }

    /// "$25.18", "฿90,314", "₩42,000", "12,000원". The first plain money token only.
    static func amount(in text: String) -> String? {
        for pattern in [#"[$₩฿€£]\s?[0-9][0-9,]*(\.[0-9]+)?"#, #"[0-9][0-9,]*(\.[0-9]+)?\s?(원|달러|바트)"#] {
            if let r = text.range(of: pattern, options: .regularExpression) { return String(text[r]) }
        }
        return nil
    }

    static func day(_ d: Date, time: Bool = false) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: L("ko_KR", "en_US"))
        f.timeZone = .current
        f.setLocalizedDateFormatFromTemplate(time ? "MMMdEEEjm" : "MMMdEEE")
        return f.string(from: d)
    }
}
