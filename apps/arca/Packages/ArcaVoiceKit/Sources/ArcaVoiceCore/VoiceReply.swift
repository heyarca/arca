import Foundation

/// What the "Arca에게 말하기" shortcut says back. The chat itself runs in
/// `ChatSession`; this holds the pure parts: picking the reply out of the
/// turns that followed the spoken message, trimming it to something worth
/// hearing, and giving up after a deadline.
public enum VoiceReply {
    public static let taskAck = "맡겼어요. 끝나면 알려드릴게요."
    public static let approvalAck = "결재가 필요해요. 밖으로 나가는 일이라 초안만 만들어 할 일에 올려둘게요. 승인해야 보내요."
    public static let timeoutReply = "접수했어요. 답은 채팅에 남겨둘게요."

    /// One assistant turn after the spoken message, as the shortcut sees it.
    public struct Turn: Sendable, Equatable {
        public var text: String
        public var hasTask: Bool
        public var pending: Bool
        public init(text: String, hasTask: Bool = false, pending: Bool = false) {
            self.text = text; self.hasTask = hasTask; self.pending = pending
        }
    }

    // ponytail: keyword match; a false positive only turns the ask into a draft awaiting 승인. Swap for a classifier if they pile up.
    private static let outward = try! NSRegularExpression(
        pattern: "(보내|발송|전송|송금|이체|결제|게시|배포|포스팅|\\b(send|pay|publish|post|tweet|deploy)\\b)",
        options: [.caseInsensitive])

    /// Sends, payments, posts, deploys: never run straight from voice.
    public static func isOutward(_ text: String) -> Bool {
        outward.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)) != nil
    }

    /// nil while the answer is still coming. A task card answers with the
    /// fixed acknowledgement; a plain answer is trimmed for speech.
    public static func reply(after turns: [Turn]) -> String? {
        if let task = turns.first(where: { $0.hasTask }) {
            return task.text == approvalAck ? approvalAck : taskAck
        }
        guard !turns.contains(where: \.pending) else { return nil }
        return turns.lazy.map { speakable($0.text) }.first { !$0.isEmpty }
    }

    /// Markdown out, first one or two sentences, at most `maxChars`.
    public static func speakable(_ text: String, maxChars: Int = 140) -> String {
        var s = text.replacingOccurrences(of: "\\[([^\\]]*)\\]\\([^)]*\\)", with: "$1", options: .regularExpression)
        s = s.replacingOccurrences(of: "(?m)^\\s*([#>]+|[-*•]|\\d+\\.)\\s*", with: "", options: .regularExpression)
        s = s.replacingOccurrences(of: "[*_`~]", with: "", options: .regularExpression)
        s = s.replacingOccurrences(of: "\\s+", with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespaces)
        var sentences: [String] = []
        s.enumerateSubstrings(in: s.startIndex..., options: .bySentences) { sub, _, _, stop in
            if let sub = sub?.trimmingCharacters(in: .whitespaces), !sub.isEmpty { sentences.append(sub) }
            if sentences.count == 2 { stop = true }
        }
        let out = sentences.isEmpty ? s : sentences.joined(separator: " ")
        return out.count > maxChars ? String(out.prefix(maxChars)) + "…" : out
    }

    /// When a hands-free turn (island Talk, no app on screen) stops listening:
    /// a short pause after words, nothing said for a while, or a hard cap.
    public static func listeningDone(heard: String, startedAt: Date, lastChangeAt: Date, now: Date,
                                     pause: TimeInterval = 1.6, silence: TimeInterval = 7,
                                     cap: TimeInterval = 30) -> Bool {
        let said = !heard.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if now.timeIntervalSince(startedAt) >= cap { return true }
        return said ? now.timeIntervalSince(lastChangeAt) >= pause
                    : now.timeIntervalSince(startedAt) >= silence
    }

    /// Polls `check` until it returns a value, the caller is canceled or `timeout` passes.
    public static func waitFor<T>(timeout: Duration, every step: Duration,
                                  _ check: () async -> T?) async -> T? {
        let clock = ContinuousClock()
        let end = clock.now + timeout
        while !Task.isCancelled {
            let value = await check()
            guard !Task.isCancelled else { return nil }
            if let value { return value }
            if clock.now >= end { return nil }
            do { try await clock.sleep(until: min(end, clock.now + step)) }
            catch { return nil }
        }
        return nil
    }
}
