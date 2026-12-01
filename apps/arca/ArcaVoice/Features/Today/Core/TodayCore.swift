import Foundation
#if canImport(ArcaVoiceKit)
import ArcaVoiceKit
#endif

/// The Today screen's rules, kept free of SwiftUI and SwiftData so they can be
/// checked on their own (`apps/arca/TodayChecks`).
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
    /// Key facts for deciding without opening anything (Mac decision area).
    var facts: [TodayFact] = []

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
                facts: TodayFacts.make(to: reply.to, attachment: reply.attachment)))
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
                                       due: task.dueAt)))
        }
        for proposal in inputs.proposals {
            items.append(TodayItem(
                id: "proposal:\(proposal.id)", source: .proposal(proposal.id),
                title: TodayText.headline(proposal.summary.isEmpty ? proposal.question : proposal.summary),
                buttonTitle: proposal.isCalendar ? L("캘린더에 넣기", "Add to calendar") : L("할 일에 넣기", "Add to tasks"),
                action: .approve, object: proposal.isCalendar ? .calendar : .documents, rank: 30, dueAt: proposal.start,
                facts: TodayFacts.make(when: proposal.start)))
        }
        for (index, card) in inputs.now.enumerated() where card.kind != "calm" {
            let title = TodayText.headline(card.title)
            // The local queue already holds the same thing.
            if items.contains(where: { $0.title == title }) { continue }
            let urgent = card.kind == "flight" || card.kind == "deadline"
            items.append(TodayItem(
                id: "now:\(index):\(card.title)", source: .now(index: index),
                title: title,
                buttonTitle: TodayText.nowButton(card.kind),
                action: .open(TodayText.route(card.deeplink, kind: card.kind)),
                object: TodayText.object(for: card.title, fallback: TodayText.object(forKind: card.kind)),
                // The Mac mini already ranked these; keep its order behind cards that are ready to approve.
                rank: (urgent ? 1 : 40) + index, dueAt: card.dueAt, stamp: TodayText.stampWord(card.title),
                facts: TodayFacts.make(due: card.dueAt)))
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
    enum Phase: Sendable, Equatable {
        case showing
        case working
        case failed(String)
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
    }

    private(set) var items: [TodayItem]
    private(set) var index = 0
    private(set) var handled: [String] = []
    private(set) var handedOff: [String] = []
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
        case .working, .allDone: return nil
        }
    }

    /// Records what the source said happened to the card that was tapped.
    mutating func finish(_ outcome: Outcome) {
        guard phase == .working, let item = current else { return }
        switch outcome {
        case .verified, .handedOff:
            if outcome == .verified { handled.append(item.id) } else { handedOff.append(item.id) }
            index += 1
            phase = index < items.count ? .showing : .allDone(handled: handled.count, handedOff: handedOff.count)
        case .failed(let reason):
            phase = .failed(reason)
        }
    }

    /// Puts the card at the back without counting it as done.
    mutating func later() {
        guard current != nil, phase != .working, remaining > 1 else { return }
        items.append(items.remove(at: index))
        phase = .showing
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
