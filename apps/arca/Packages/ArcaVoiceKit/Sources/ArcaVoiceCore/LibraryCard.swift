import Foundation

/// What a Library card shows at a glance: the meeting's rough topic, a short
/// "who said what, and where it landed" line, and the people in it.
///
/// Everything here is local and deterministic — keyword rules, not a model
/// call — so a list of hundreds of recordings renders without a network trip
/// and the same recording always gets the same icon.
public enum LibraryCard {
    /// A meeting's rough subject. Order is the tie-break when two topics score
    /// the same: the more specific business topics come first.
    public enum Topic: String, CaseIterable, Sendable {
        case investment
        case hardware
        case engineering
        case product
        case customer
        case operations
        case strategy
        case personal
        case general

        /// SF Symbol drawn as a line glyph on the card's orange tile.
        public var symbol: String {
            switch self {
            case .strategy: "flag"
            case .product: "paintbrush.pointed"
            case .engineering: "chevron.left.forwardslash.chevron.right"
            case .investment: "chart.line.uptrend.xyaxis"
            case .customer: "person.2"
            case .hardware: "cpu"
            case .operations: "creditcard"
            case .personal: "note.text"
            case .general: "waveform"
            }
        }

        public var label: String {
            switch self {
            case .strategy: L("전략·방향", "Strategy")
            case .product: L("제품·디자인", "Product & design")
            case .engineering: L("개발", "Engineering")
            case .investment: L("투자·IR", "Investment & IR")
            case .customer: L("고객·세일즈", "Customers & sales")
            case .hardware: L("하드웨어", "Hardware")
            case .operations: L("운영·정산", "Operations & billing")
            case .personal: L("개인 메모", "Personal note")
            case .general: L("기록", "Recording")
            }
        }

        /// Lowercased substrings. Korean words are matched as substrings, so
        /// "투자사" and "투자자" both hit "투자".
        var keywords: [String] {
            switch self {
            case .strategy:
                ["전략", "로드맵", "우선순위", "피벗", "목표", "okr", "분기 계획", "사업 계획",
                 "strategy", "roadmap", "vision", "priority", "priorities", "pivot", "planning", "offsite", "direction"]
            case .product:
                ["제품", "디자인", "기획", "ux", "ui", "화면", "프로토타입", "피그마", "사용성", "와이어",
                 "product", "design", "figma", "prototype", "mockup", "feature", "usability", "spec"]
            case .engineering:
                ["개발", "버그", "배포", "서버", "api", "앱 빌드", "릴리스", "테스트플라이트", "리팩", "인프라", "깃허브",
                 "engineering", "code", "bug", "deploy", "backend", "frontend", "release", "testflight",
                 "refactor", "infra", "github", "pull request", "sprint", "standup"]
            case .investment:
                ["투자", "ir", "시드 라운드", "시리즈", "밸류", "주주", "벤처", "펀딩", "지분", "엔젤", "텀싯",
                 "investor", "investment", "fundraising", "fundraise", "seed", "series a", "valuation", "vc", "term sheet",
                 "cap table", "pitch", "investor call"]
            case .customer:
                ["고객", "세일즈", "계약", "제안서", "파트너", "도입", "데모", "견적", "클라이언트", "고객 인터뷰",
                 "customer", "client", "sales", "deal", "contract", "proposal", "partner", "demo", "quote",
                 "onboarding call", "customer interview"]
            case .hardware:
                ["하드웨어", "기기", "펌웨어", "회로", "pcb", "배터리", "센서", "양산", "부품", "목업", "금형", "칩",
                 "hardware", "firmware", "circuit", "battery", "sensor", "manufacturing",
                 "enclosure", "prototype board"]
            case .operations:
                ["운영", "정산", "세금", "회계", "급여", "채용", "비용", "예산", "청구", "결제", "계산서", "법무",
                 "operations", "billing", "invoice", "payroll", "accounting", "tax", "budget", "expense",
                 "hiring", "recruiting", "legal", "settlement", "reimbursement"]
            case .personal:
                ["일기", "회고", "아이디어", "운동", "독서",
                 "memo", "journal", "diary", "thought", "reflection", "idea", "personal", "day wrap", "note to self"]
            case .general:
                []
            }
        }
    }

    /// Picks the topic whose keywords appear most, title hits counting double.
    /// Require a title hit or two gist hits rather than guessing from one incidental word.
    public static func topic(title: String, summary: String?) -> Topic {
        topic(title: title, gist: lead(fromSummary: summary))
    }

    public static func topic(title: String, gist: String?) -> Topic {
        let title = title.lowercased()
        let summary = (gist ?? "").lowercased()
        let titleRange = NSRange(title.startIndex..., in: title)
        let summaryRange = NSRange(summary.startIndex..., in: summary)
        var best: (topic: Topic, score: Int) = (.general, 0)
        for (topic, matchers) in topicMatchers {
            var score = 0
            for matcher in matchers {
                if matcher.matches(title, in: titleRange) { score += 2 }
                if matcher.matches(summary, in: summaryRange) { score += 1 }
            }
            if score > best.score { best = (topic, score) }
        }
        return best.score >= 2 ? best.topic : .general
    }

    private enum KeywordMatcher: Sendable {
        case substring(String)
        case word(NSRegularExpression)

        init(_ keyword: String) {
            guard keyword.allSatisfy(\.isASCII) else { self = .substring(keyword); return }
            // Latin keywords match complete words, including a simple plural "s".
            let pattern = #"(?<![\p{L}\p{N}_])"# + NSRegularExpression.escapedPattern(for: keyword)
                + #"s?(?![\p{L}\p{N}_])"#
            self = .word(try! NSRegularExpression(pattern: pattern))
        }

        func matches(_ text: String, in range: NSRange) -> Bool {
            switch self {
            case .substring(let keyword): text.contains(keyword)
            case .word(let regex): regex.firstMatch(in: text, range: range) != nil
            }
        }
    }

    private static let topicMatchers = Topic.allCases.filter { $0 != .general }.map { topic in
        (topic, topic.keywords.map(KeywordMatcher.init))
    }

    // MARK: - Summary line

    /// One or two short sentences from the summary's opening — the
    /// summarizer writes a TL;DR first, so that paragraph already says who met
    /// and how it ended. Headings, section labels and bullets are skipped;
    /// markdown emphasis is removed. nil when the summary has no prose.
    public static func lead(fromSummary markdown: String?, maxLength: Int = 140) -> String? {
        guard let markdown, maxLength > 0 else { return nil }
        let paragraph = proseOutsideFences(markdown)
            .components(separatedBy: "\n\n")
            .lazy
            .compactMap(proseLine)
            .first
        guard let paragraph else { return nil }
        let sentences = splitSentences(paragraph)
        guard var line = sentences.first else { return nil }
        // The opener usually says who met and about what; the next sentence
        // says where it landed. Keep both when they fit the card's lines.
        if sentences.count > 1 { line += " " + sentences[1] }
        if line.count > maxLength {
            line = String(line.prefix(maxLength - 1)).trimmingCharacters(in: .whitespaces) + "…"
        }
        return line
    }

    /// The paragraph's text as one line, or nil for a heading, section label
    /// or list — those are structure, not the gist.
    private static func proseLine(_ block: String) -> String? {
        let lines = block.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        guard let first = lines.first else { return nil }
        if first.hasPrefix("#") || first.hasPrefix(">") || first.hasPrefix("|") { return nil }
        if first.hasPrefix("- ") || first.hasPrefix("* ") || first.hasPrefix("+ ") || first.hasPrefix("• ")
            || first.range(of: #"^\d+[.)]\s"#, options: .regularExpression) != nil {
            return nil
        }
        if first.range(of: #"^([-*_])(?:\s*\1){2,}$"#, options: .regularExpression) != nil { return nil }
        // "**결정 사항**" alone on its line is a section label.
        if first.hasPrefix("**"), first.hasSuffix("**"), lines.count > 1 || first.count < 40 { return nil }
        let joined = lines.joined(separator: " ")
        let plain = plainMarkdown(joined)
        return plain.isEmpty ? nil : plain
    }

    // Match escapes, code spans and link destinations before looking at prose delimiters.
    private static let inlinePreviewTokens = try! NSRegularExpression(pattern:
        #"\\.|(`++).*?(?<!`)\1(?!`)|`++|<[^\s>]+>|\]\((?:\\.|[^()\s\\]|\([^()\s]*\))*"#
        + #"|(?<=\d(?:\h?(?:[%만억조원년월일주분초명개건회]|개월|시간|[만억조]원))?)\h*~(?!~)\h*(?=[+-]?\d)"#
        + #"|(?<!\*)\*{2,3}(?!\*)|(?<!_)_{2,3}(?!_)"#)

    private static func plainMarkdown(_ source: String) -> String {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        var open = Set<Substring>()
        var edits: [(range: NSRange, replacement: String)] = []
        var boundary = ""
        for match in inlinePreviewTokens.matches(in: source, range: NSRange(source.startIndex..., in: source)) {
            guard let range = Range(match.range, in: source) else { continue }
            let token = source[range]
            if token.trimmingCharacters(in: .whitespaces).hasPrefix("~") {
                // Foundation can pair two single range separators as strikethrough.
                edits.append((match.range, token.replacingOccurrences(of: "~", with: #"\~"#)))
            } else if token.hasPrefix("**") || token.hasPrefix("__") {
                let before = source[..<range.lowerBound].last ?? " "
                let after = source[range.upperBound...].first ?? " "
                let beforePunctuation = before.isPunctuation || before.isSymbol
                let afterPunctuation = after.isPunctuation || after.isSymbol
                let leftFlanking = !after.isWhitespace && (!afterPunctuation || before.isWhitespace || beforePunctuation)
                let rightFlanking = !before.isWhitespace && (!beforePunctuation || after.isWhitespace || afterPunctuation)
                let underscore = token.hasPrefix("_")
                let canClose = rightFlanking && (!underscore || !leftFlanking || afterPunctuation)
                let hangul = after.unicodeScalars.first.map { (0xAC00...0xD7A3).contains($0.value)
                    || (0x1100...0x11FF).contains($0.value) } ?? false
                if open.contains(token), canClose || (!before.isWhitespace && hangul) {
                    open.remove(token)
                    if !canClose {
                        // A temporary Markdown space lets strong emphasis close directly before a particle.
                        if boundary.isEmpty {
                            let native = try? AttributedString(markdown: source, options: options)
                            let thinSpaces = native?.characters.filter { $0 == "\u{2009}" }.count
                                ?? source.filter { $0 == "\u{2009}" }.count
                            boundary = String(repeating: "\u{2009}", count: thinSpaces + 1)
                        }
                        edits.append((NSRange(location: NSMaxRange(match.range), length: 0), boundary))
                    }
                } else if leftFlanking && (!underscore || !rightFlanking || beforePunctuation) {
                    open.insert(token)
                }
            }
        }
        let normalized = NSMutableString(string: source)
        for (range, replacement) in edits.reversed() { normalized.replaceCharacters(in: range, with: replacement) }
        guard let parsed = try? AttributedString(markdown: normalized as String, options: options) else { return source }
        let plain = String(parsed.characters)
        return boundary.isEmpty ? plain : plain.replacingOccurrences(of: boundary, with: "")
    }

    private static func proseOutsideFences(_ markdown: String) -> String {
        var fence: (marker: Character, count: Int)?
        var lines: [String] = []
        for line in markdown.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n") {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            let marker = trimmed.first
            let count = trimmed.prefix { $0 == marker }.count
            if let open = fence {
                if marker == open.marker, count >= open.count,
                   trimmed.dropFirst(count).trimmingCharacters(in: .whitespaces).isEmpty {
                    fence = nil
                }
                continue
            }
            if let marker, (marker == "`" || marker == "~"), count >= 3,
               marker != "`" || !trimmed.dropFirst(count).contains("`") {
                fence = (marker, count)
                lines.append("")
            } else {
                lines.append(line)
            }
        }
        return lines.joined(separator: "\n")
    }

    private static func splitSentences(_ text: String) -> [String] {
        var out: [String] = []
        var current = ""
        var previous: Character?
        for char in text {
            if char.isWhitespace, let previous, ".!?。".contains(previous), !current.isEmpty {
                out.append(current)
                current = ""
            } else if !(current.isEmpty && char.isWhitespace) {
                current.append(char)
            }
            previous = char
        }
        if !current.isEmpty { out.append(current) }
        return out
    }

    // MARK: - Title

    /// Remove capture-generated prefixes, not an emoji the user chose.
    public static func displayTitle(_ title: String) -> String {
        for prefix in ["📸 ", "🔗 "] where title.hasPrefix(prefix) {
            let rest = String(title.dropFirst(prefix.count)).trimmingCharacters(in: .whitespaces)
            return rest.isEmpty ? title : rest
        }
        return title
    }

    public enum Capture: Sendable {
        case screenshot, sharedLink
        public var symbol: String { self == .screenshot ? "photo" : "link" }
        public var label: String { self == .screenshot ? L("스크린샷", "Screenshot") : L("공유 링크", "Shared link") }
    }

    public static func capture(title: String, isScreenshot: Bool, isShared: Bool) -> Capture? {
        if (isScreenshot || isShared), title.hasPrefix("🔗 ") { return .sharedLink }
        if isScreenshot { return .screenshot }
        return nil
    }

    // MARK: - People

    /// Someone to draw on the card.
    public struct Person: Equatable, Sendable, Identifiable {
        public var name: String
        public var email: String?
        public var photoURL: String?
        /// Stable seed for the initials circle's color.
        public var colorKey: String
        public var id: String { colorKey }

    }

    /// The minimum the card needs from a known person (people notes, Connect).
    public struct KnownPerson: Equatable, Sendable {
        public var id: String
        public var name: String
        public var emails: [String]
        public var photoURL: String?

        public init(id: String, name: String, emails: [String] = [], photoURL: String? = nil) {
            self.id = id
            self.name = name
            self.emails = emails
            self.photoURL = photoURL
        }
    }

    /// Who was in the meeting: the expected participants first (they carry
    /// emails), then named speakers in the order they first spoke. The owner
    /// and generic labels ("Me", "Speaker 2", "화자 1") are left out — a card
    /// full of "S" circles says nothing about who was there.
    public static func people(participants: [MeetingParticipant], speakerKeys: [String],
                              ownerName: String, known: [KnownPerson], ownerEmails: [String] = []) -> [Person] {
        people(participants: participants, speakerKeys: speakerKeys, ownerName: ownerName, index: PeopleIndex(known), ownerEmails: ownerEmails)
    }

    public static func people(participants: [MeetingParticipant], speakerKeys: [String],
                              ownerName: String, index: PeopleIndex, ownerEmails: [String] = []) -> [Person] {
        let ownerEmails = Set(ownerEmails.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }.filter { !$0.isEmpty })
        var seen = Set<String>()
        var out: [Person] = []
        func add(name rawName: String, email: String?) {
            let name = rawName.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty, !isGenericSpeaker(name), !sameName(name, ownerName) else { return }
            let match = index.match(name: name, email: email)
            if let email, ownerEmails.contains(email.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()) { return }
            if let match, match.emails.contains(where: { ownerEmails.contains($0.lowercased()) }) { return }
            // A known person's id, so "Rowan Kim" from the invite and "Rowan"
            // from the transcript are one face.
            let key = match?.id ?? normalized(name)
            guard !seen.contains(key), !seen.contains(normalized(name)) else { return }
            if let email, out.contains(where: { $0.email?.lowercased() == email.lowercased() }) { return }
            seen.formUnion([key, normalized(name)])
            out.append(Person(name: name, email: email, photoURL: match?.photoURL, colorKey: key))
        }
        for participant in participants { add(name: participant.name, email: participant.email) }
        for key in speakerKeys { add(name: key, email: nil) }
        return out
    }

    public struct PeopleIndex: Sendable {
        public let id = UUID()
        private var emails: [String: KnownPerson] = [:]
        private var names: [String: [KnownPerson]] = [:]

        public init(_ known: [KnownPerson]) {
            for person in known {
                for email in person.emails {
                    if emails[email.lowercased()] == nil { emails[email.lowercased()] = person }
                }
                let name = normalized(person.name)
                var keys = Set(person.name.split(whereSeparator: \.isWhitespace)
                    .map { normalized(String($0)) }.filter { $0.count >= 2 })
                if name.count >= 3, name.unicodeScalars.allSatisfy({ (0xAC00...0xD7A3).contains($0.value) }) {
                    keys.insert(String(name.dropFirst()))
                }
                if !name.isEmpty { keys.insert(name) }
                for key in keys { names[key, default: []].append(person) }
            }
        }

        public func match(name: String, email: String?) -> KnownPerson? {
            if let email, let person = emails[email.lowercased()] { return person }
            guard let matches = names[normalized(name)], matches.count == 1 else { return nil }
            return matches[0]
        }
    }

    public static func match(name: String, email: String?, in known: [KnownPerson]) -> KnownPerson? {
        PeopleIndex(known).match(name: name, email: email)
    }

    static func isGenericSpeaker(_ name: String) -> Bool {
        let lowered = name.lowercased()
        if ["me", "나", "other", "others", "them", "guest", "상대", "상대방", "unknown", "unknown speaker", "microphone", "system", "mixed", "fictional speaker"].contains(lowered) {
            return true
        }
        return lowered.range(of: #"^(speaker|화자|참석자|guest)\s*(\d+|[a-z])$"#, options: .regularExpression) != nil
    }

    private static func sameName(_ a: String, _ b: String) -> Bool {
        let b = normalized(b)
        return !b.isEmpty && normalized(a) == b
    }

    private static func normalized(_ name: String) -> String {
        name.lowercased().filter { !$0.isWhitespace && $0 != "." }
    }
}
