import Foundation
import ArcaVoiceKit
import Observation

/// An approval a Mac thread waits on, as `pendingApprovals` sends it (desktop_chat/approvals.rs).
/// `threadId` names a sub-agent thread that owns the request; `parentId` comes with the cross-thread list.
struct RelayApproval: Codable, Identifiable, Hashable {
    struct Option: Codable, Hashable {
        let decision: String
        let label: String?
        var warning: String?
    }
    let requestId: String
    var kind: String?
    var appName: String?
    var prompt: String?
    var reason: String?
    var options: [Option]?
    var threadId: String?
    var threadTitle: String?
    var parentId: String?
    var parentTitle: String?
    var id: String { requestId }

    /// What the card offers: the Mac's own options, or T3's defaults when it names none.
    var choices: [Option] {
        if let options, !options.isEmpty { return options }
        return [Option(decision: "accept", label: nil), Option(decision: "acceptForSession", label: nil),
                Option(decision: "decline", label: nil)]
    }

    static func label(_ option: Option) -> String {
        if let label = option.label?.trimmingCharacters(in: .whitespacesAndNewlines), !label.isEmpty { return label }
        switch option.decision {
        case "accept": return L("허용", "Allow")
        case "acceptForSession": return L("이번 대화에서 계속 허용", "Allow for this chat")
        case "decline": return L("거절", "Decline")
        case "cancel": return L("취소", "Cancel")
        default: return option.decision
        }
    }

    static func isDecline(_ decision: String) -> Bool { decision == "decline" || decision == "cancel" }

    /// One line saying what Arca wants to do.
    var headline: String {
        let text = [prompt, reason].compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }.first { !$0.isEmpty }
        if let text { return text }
        switch kind {
        case "command": return L("명령을 실행하려고 해요", "Wants to run a command")
        case "file-change": return L("파일을 바꾸려고 해요", "Wants to change files")
        default: return L("허락이 필요해요", "Needs your permission")
        }
    }
}

/// What a thread card draws, with the desktop's rules (threadCards.ts).
enum PhoneCard {
    enum Pill: String { case waiting, working, starting, failed, plan, done }

    static func pill(_ status: String?) -> Pill? {
        switch status {
        case "approval", "input": .waiting
        case "working": .working
        case "connecting": .starting
        case "failed": .failed
        case "plan": .plan
        case "completed": .done
        default: nil
        }
    }

    static func title(_ pill: Pill) -> String {
        switch pill {
        case .waiting: L("대기", "Waiting")
        case .working: L("작업 중", "Working")
        case .starting: L("시작 중", "Starting")
        case .failed: L("실패", "Failed")
        case .plan: L("계획", "Plan")
        case .done: L("완료", "Done")
        }
    }

    /// Monogram colors for projects without an icon (AUTO_PALETTE).
    static let palette: [UInt32] = [0xb9652f, 0x2f8a68, 0x3a6fb8, 0x7457c0, 0xb4486b, 0x3d8a99, 0x8a6a2f, 0x56658a, 0xa2502f, 0x4c8a3c]

    /// FNV-1a over UTF-16 units, like `iconColor`: the same project id picks the same color on both screens.
    static func color(_ projectId: String) -> UInt32 {
        var hash: UInt32 = 0x811c9dc5
        for unit in projectId.utf16 { hash = (hash ^ UInt32(unit)) &* 0x01000193 }
        return palette[Int(hash % UInt32(palette.count))]
    }

    private static func hangul(_ word: Substring) -> Bool {
        guard let v = word.unicodeScalars.first?.value else { return false }
        return (0xAC00...0xD7A3).contains(v) || (0x1100...0x11FF).contains(v) || (0x3130...0x318F).contains(v)
            || (0xA960...0xA97F).contains(v) || (0xD7B0...0xD7FF).contains(v)
    }

    /// One or two letters for a project name, like `monogram`.
    static func monogram(_ title: String) -> String {
        let separators = CharacterSet.whitespacesAndNewlines.union(CharacterSet(charactersIn: "-_./\\"))
        let words = title.precomposedStringWithCanonicalMapping.components(separatedBy: separators)
            .map { Substring($0.unicodeScalars.filter { CharacterSet.letters.union(.decimalDigits).contains($0) }.map(String.init).joined()) }
            .filter { !$0.isEmpty }
        let stop: Set<String> = ["the", "a", "an"]
        let named = words.count > 1 ? words.filter { !stop.contains($0.lowercased()) } : words
        let pick = named.isEmpty ? words : named
        guard let first = pick.first else { return "#" }
        if hangul(first) { return String(first.prefix(1)) }
        if pick.count > 1, !hangul(pick[1]) { return (String(first.prefix(1)) + String(pick[1].prefix(1))).uppercased() }
        return String(first.prefix(2)).uppercased()
    }

    /// "방금", "7분", "5시간", "3일", "2주" (English: now, 7m, 5h, 3d, 2w), like `shortAgo`.
    static func ago(from: Date, now: Date = .now) -> String {
        let minutes = Int((now.timeIntervalSince(from) / 60).rounded(.down))
        switch minutes {
        case ..<1: return L("방금", "now")
        case ..<60: return L("\(minutes)분", "\(minutes)m")
        case ..<1440: return L("\(minutes / 60)시간", "\(minutes / 60)h")
        case ..<20160: return L("\(minutes / 1440)일", "\(minutes / 1440)d")
        default: return L("\(minutes / 10080)주", "\(minutes / 10080)w")
        }
    }

    /// The provider's official mark in Assets ("Brand-<slug>"), like `markFor`; nil draws nothing.
    static func mark(_ provider: String?, model: String?) -> String? {
        let key = (provider ?? model ?? "").lowercased()
        if key.contains("claude") || key.contains("anthropic") { return "claude" }
        if key.contains("openai") || key.contains("codex") || key.contains("gpt") { return "openai" }
        return nil
    }

    static func date(_ iso: String?) -> Date? {
        guard let iso else { return nil }
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions.insert(.withFractionalSeconds)
        return fractional.date(from: iso) ?? ISO8601DateFormatter().date(from: iso)
    }
}

/// Messages typed for a Mac thread while the Mac could not take them. They leave only once the Mac
/// says it stored them (`accepted`); the item id is the message id, so a retry after a lost ack is
/// deduplicated by the engine. A `thread` of nil asks the Mac for a new thread first.
struct PhoneOutbox: Codable, Equatable {
    struct Item: Codable, Equatable, Identifiable {
        let id: String
        var thread: String?
        let text: String
        let createdAt: Date
        /// The new chat it was typed into: items of one draft share the one thread made for the first.
        var draft: String? = nil
    }

    var items: [Item] = []

    static let key = "phoneMacOutbox.v1"

    static func load(defaults: UserDefaults = .standard) -> PhoneOutbox {
        guard let raw = AccountDefaults.string(key, defaults: defaults),
              let value = try? JSONDecoder().decode(PhoneOutbox.self, from: Data(raw.utf8)) else { return PhoneOutbox() }
        return value
    }

    func save(defaults: UserDefaults = .standard) {
        guard let data = try? JSONEncoder().encode(self) else { return }
        AccountDefaults.set(items.isEmpty ? nil : String(decoding: data, as: UTF8.self), for: Self.key, defaults: defaults)
    }

    @discardableResult
    mutating func enqueue(_ text: String, thread: String?, draft: String? = nil, now: Date = .now) -> Item? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        let item = Item(id: UUID().uuidString.lowercased(), thread: thread, text: trimmed, createdAt: now,
                        draft: thread == nil ? draft : nil)
        items.append(item)
        return item
    }

    func waiting(in thread: String?) -> [Item] { items.filter { $0.thread == thread } }

}

/// The outbox the app shares: observable for the UI, saved after every change.
@MainActor @Observable
final class PhoneOutboxQueue {
    private(set) var box: PhoneOutbox
    private(set) var flushing = false
    @ObservationIgnored private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        box = PhoneOutbox.load(defaults: defaults)
    }

    var items: [PhoneOutbox.Item] { box.items }

    @discardableResult
    func enqueue(_ text: String, thread: String?, draft: String? = nil) -> PhoneOutbox.Item? {
        let item = box.enqueue(text, thread: thread, draft: draft)
        box.save(defaults: defaults)
        return item
    }

    /// Reloads after an account switch.
    func reload() { box = PhoneOutbox.load(defaults: defaults) }

    /// Sends every item in order. `create` makes a Mac thread for an item without one; later items
    /// typed into the same new chat (same `draft`) go to that thread too. `send` must return only
    /// after the Mac accepted the message. Stops at the first
    /// failure so order holds, and saves after every step, so a crash never sends twice or loses one.
    /// Returns the number sent; a second call while one runs returns 0.
    @discardableResult
    func flush(create: (String) async throws -> String, send: (PhoneOutbox.Item, String) async throws -> Void) async -> Int {
        guard !flushing else { return 0 }
        flushing = true
        defer { flushing = false }
        var sent = 0
        while let item = box.items.first {
            do {
                var thread = item.thread
                if thread == nil {
                    let created = try await create(String(item.text.prefix(80)))
                    thread = created
                    for i in box.items.indices where box.items[i].id == item.id
                        || (item.draft != nil && box.items[i].draft == item.draft && box.items[i].thread == nil) {
                        box.items[i].thread = created
                    }
                    box.save(defaults: defaults)
                }
                var current = item
                current.thread = thread
                try await send(current, thread!)
                box.items.removeAll { $0.id == item.id }
                box.save(defaults: defaults)
                sent += 1
            } catch {
                break
            }
        }
        return sent
    }
}
