import ArcaVoiceCore
import Foundation

/// Writes the notes on this device: nothing is sent and nothing is billed.
///
/// The small model reads about a page at a time and points at the lines that
/// matter. Code does the rest, because a model this small gets it wrong: a
/// sentence it copied is shown as it was said, with the name of whoever said it;
/// a number nobody said is dropped; a decision needs a line that settles
/// something and a task a line that promises it. Finished work, delays and
/// introductions are found by their words alone. The model keeps missing them.
/// There is no summary on top: in 46 made-up talks its two sentences were wrong
/// more often than any other part of the notes, and nothing was only in them.
public struct OnDeviceSummarizer: Summarizer {
    private let model: any NoteModel
    private let pauses: [Duration]

    /// - Parameter pauses: how long to wait before each further try while the
    ///   model is busy.
    init(model: any NoteModel, pauses: [Duration] = [.seconds(1), .seconds(4)]) {
        self.model = model
        self.pauses = pauses
    }

    public func summarize(_ transcript: AttributedTranscript, userNotes: String?,
                          style: NoteStyle) async throws -> MeetingNotes {
        let lines = Self.lines(of: transcript)
        let korean = ClaudeSummarizer.outputLanguage(for: transcript) == "Korean"
        let pages = Self.pages(lines)
        let limits = Limits(pages: pages.count)
        var read: [Page] = []
        for page in pages {
            try Task.checkCancellation()
            read.append(try await self.page(page, of: lines, limits: limits, korean: korean))
        }
        // Without a single answer these would be notes nobody wrote.
        if !read.isEmpty, !read.contains(where: \.isAnswered) { throw NoteModelError.refused }

        var seen = Set<String>()
        let decisions = read.flatMap(\.decisions).filter { seen.insert($0).inserted }
        var sections: [ClaudeSummarizer.NotesToolInput.Section] = []
        for page in read {
            let bullets = page.points.filter { seen.insert($0).inserted }
            guard !bullets.isEmpty else { continue }
            if page.topic.isEmpty, !sections.isEmpty {
                sections[sections.count - 1].bullets += bullets
            } else {
                sections.append(.init(heading: page.topic.isEmpty ? (korean ? "나눈 이야기" : "What was said") : page.topic,
                                      bullets: bullets))
            }
        }
        var tasks: [MeetingNotes.ActionItem] = []
        for task in read.flatMap(\.tasks) where !tasks.contains(where: {
            $0.assigneeName == task.assigneeName && Self.share(of: task.text, in: $0.text) > 0.8
        }) { tasks.append(task) }

        let told = Self.digest(decisions: decisions, sections: sections.map(\.bullets))
        let said = lines.map { "\($0.who): \($0.text)" }.joined(separator: "\n")
        // Not worth losing the notes over: the first topic is a title too.
        let title = try? await patiently {
            try await model.title(of: told.isEmpty ? String(said.prefix(Self.headRoom)) : told, korean: korean)
        }
        try Task.checkCancellation()
        return MeetingNotes(
            title: title ?? sections.first?.heading ?? "",
            summaryMarkdown: ClaudeSummarizer.composeSummaryMarkdown(
                // Nothing worth a point was said. How it began tells which talk
                // this was, and notes without a word count as not written yet.
                tldr: sections.isEmpty ? Self.opening(lines) : nil,
                sections: sections, openQuestions: [], legacySummary: nil),
            decisions: decisions, actionItems: tasks)
    }

    /// The first words of a talk, as they were said.
    static func opening(_ lines: [Line]) -> String {
        let said = lines.prefix(8).map(\.text).joined(separator: " ")
        return said.count > 160 ? said.prefix(159).trimmingCharacters(in: .whitespaces) + "…" : said
    }

    /// The service behind the model doesn't answer for a moment now and then. A
    /// page skipped for that would be a hole in the notes that nobody sees.
    private func patiently<Answer>(_ ask: () async throws -> Answer) async throws -> Answer {
        for pause in pauses {
            do { return try await ask() } catch NoteModelError.notNow { try await Task.sleep(for: pause) }
        }
        return try await ask()
    }

    // MARK: - One page

    struct Page: Equatable, Sendable {
        var isAnswered = false
        var topic = ""
        /// In the order they were said.
        var points: [String] = []
        var decisions: [String] = []
        var tasks: [MeetingNotes.ActionItem] = []
    }

    /// How much one page may add. A long meeting gets fewer points a page, or
    /// nobody reads the notes.
    struct Limits: Equatable, Sendable {
        /// The model lists what matters most first.
        var points: Int
        /// Lines found by their words.
        var found: Int
        var introductions: Int

        init(pages: Int) {
            let pages = max(1, pages)
            points = max(2, min(6, 36 / pages))
            found = max(1, min(3, 16 / pages))
            introductions = max(2, min(4, 32 / pages))
        }
    }

    /// Both questions about a page. An answer that doesn't come costs only what
    /// it would have told: its safety filter stops at single pages.
    private func page(_ page: Range<Int>, of lines: [Line], limits: Limits, korean: Bool) async throws -> Page {
        let text = page.map { "\($0 + 1) \(lines[$0].who): \(lines[$0].text)" }.joined(separator: "\n")
        func answer<Answer>(_ ask: () async throws -> Answer) async throws -> Answer? {
            do {
                return try await patiently(ask)
            } catch NoteModelError.refused {
                return nil
            } catch NoteModelError.tooLong where page.count == 1 {
                return nil
            }
        }
        do {
            let facts = try await answer { try await model.facts(in: text, korean: korean) }
            let asked = try await answer { try await model.tasks(in: text, korean: korean) }
            var result = Self.checked(facts ?? PageFacts(topic: "", facts: [], decisions: []), asked ?? [],
                                      on: page, of: lines, limits: limits)
            result.isAnswered = facts != nil || asked != nil
            return result
        } catch NoteModelError.tooLong {
            let middle = page.lowerBound + page.count / 2
            var first = try await self.page(page.lowerBound..<middle, of: lines, limits: limits, korean: korean)
            let second = try await self.page(middle..<page.upperBound, of: lines, limits: limits, korean: korean)
            if first.topic.isEmpty { first.topic = second.topic }
            first.isAnswered = first.isAnswered || second.isAnswered
            first.points += second.points
            first.decisions += second.decisions
            first.tasks += second.tasks
            return first
        }
    }

    /// What is left of the model's answers once every one of them was held
    /// against the page, and what the words of the page add to them. A line is
    /// told once: as a task, as a decision or as a point.
    static func checked(_ answer: PageFacts, _ asked: [PageTask], on page: Range<Int>, of lines: [Line],
                        limits: Limits) -> Page {
        var result = Page(topic: answer.topic.trimmingCharacters(in: .whitespacesAndNewlines))
        var told = Set<Int>()
        // With a single voice its name in front of every point says nothing.
        let names = Set(lines.map(\.who)).count > 1
        func said(_ line: Int, _ text: String) -> String { names ? "\(lines[line].who): \(text)" : text }

        for (line, task) in tasks(asked, on: page, of: lines) {
            result.tasks.append(task)
            told.insert(line)
        }

        var open: [CitedLine] = []
        for cited in answer.decisions where isBorneOut(cited, on: page, of: lines) {
            let home = home(of: cited, on: page, lines: lines)
            guard let line = [home, home + 1, home - 1].first(where: { page.contains($0) && settles(lines[$0].text) }) else {
                // What only sounded like a decision may still be worth a point.
                open.append(cited)
                continue
            }
            let text = tidy(sentences(lines[line].text).filter(settles).joined(separator: " "))
            guard letters(text) >= 8, told.insert(line).inserted else { continue }
            result.decisions.append(said(line, text))
        }

        var points: [(line: Int, text: String)] = []
        for cited in answer.facts.filter({ isBorneOut($0, on: page, of: lines) }) + open where points.count < limits.points {
            let line = home(of: cited, on: page, lines: lines), text = withoutLabel(cited.text)
            let isCopy = share(of: text, in: lines[line].text) >= 0.8
            let shown = isCopy ? quote(text, from: lines[line].text) : text
            let least = shown.contains(where: \.isNumber) ? 6 : 12
            guard !shown.hasSuffix("?"), !Cue.supposing.isIn(shown), letters(shown) >= least,
                  told.insert(line).inserted else { continue }
            points.append((line, isCopy ? said(line, shown) : shown))
        }
        func find(_ cue: Cue, _ most: Int, least: Int = 9) {
            var left = most
            for line in page where left > 0 && !told.contains(line) {
                let text = tidy(sentences(lines[line].text).filter {
                    cue.isIn($0) && !$0.hasSuffix("?") && !Cue.supposing.isIn($0)
                }.joined(separator: " "))
                guard letters(text) >= least else { continue }
                points.append((line, said(line, text)))
                told.insert(line)
                left -= 1
            }
        }
        find(.finished, limits.found)
        find(.delayed, min(2, limits.found))
        find(.introducing, limits.introductions, least: 5)
        result.points = points.sorted { $0.line < $1.line }.map(\.text)
        return result
    }

    /// The tasks, each under whoever says they will do it: in the cited line, or
    /// in the answer to it. One promise is one task.
    static func tasks(_ asked: [PageTask], on page: Range<Int>, of lines: [Line]) -> [(line: Int, task: MeetingNotes.ActionItem)] {
        var found: [Int: (cited: Int, task: MeetingNotes.ActionItem)] = [:]
        for ask in asked {
            let cited = ask.line - 1, text = tidy(withoutLabel(ask.what))
            guard page.contains(cited), letters(text) >= 4, !text.hasSuffix("?"), !Cue.supposing.isIn(text),
                  !isFromTheExample(text, on: page, of: lines),
                  let promise = [cited, cited + 1].first(where: { page.contains($0) && Cue.promising.isIn(lines[$0].text) }),
                  share(of: text, in: around(cited, on: page, of: lines)) >= 0.5 else { continue }
            // A sentence instead of a task is somebody's words: fine when they are
            // the words that promise it.
            if Cue.sentence.isIn(text), promise != cited || letters(text) < 10 { continue }
            if let known = found[promise], known.cited == promise || cited != promise { continue }
            let due = Cue.day(in: lines[promise].text) ?? short(ask.due, in: lines[promise].text) ?? Cue.day(in: lines[cited].text)
            found[promise] = (cited, MeetingNotes.ActionItem(
                text: text, assigneeName: lines[promise].who, dueText: due,
                evidence: Array(Set([lines[cited].start, lines[promise].start])).sorted()))
        }
        return found.sorted { $0.key < $1.key }.map { ($0.key, $0.value.task) }
    }

    // MARK: - Checks

    /// Whether the page says it: around the cited line, with no number of its own.
    private static func isBorneOut(_ cited: CitedLine, on page: Range<Int>, of lines: [Line]) -> Bool {
        let text = withoutLabel(cited.text)
        guard page.contains(cited.line - 1), text.count > 6, !text.hasSuffix("?") else { return false }
        let said = numbers(page.map { lines[$0].text }.joined(separator: " "))
        return numbers(text).isSubset(of: said) && !isFromTheExample(text, on: page, of: lines)
            && share(of: text, in: around(cited.line - 1, on: page, of: lines)) >= 0.5
    }

    /// The examples in the question speak of ㄱ, ㄴ and of A, B. Now and then the
    /// model hands one of them back as an answer.
    private static func isFromTheExample(_ text: String, on page: Range<Int>, of lines: [Line]) -> Bool {
        let alone = Cue.standIn.all(in: text)
        guard !alone.isEmpty else { return false }
        let said = Set(page.flatMap { Cue.standIn.all(in: lines[$0].text) })
        return alone.contains { !said.contains($0) }
    }

    private static func around(_ line: Int, on page: Range<Int>, of lines: [Line]) -> String {
        page.filter { abs($0 - line) <= 3 }.map { lines[$0].text }.joined(separator: " ")
    }

    /// The line a sentence comes from. The model is sometimes one or two off.
    private static func home(of cited: CitedLine, on page: Range<Int>, lines: [Line]) -> Int {
        let text = withoutLabel(cited.text), named = cited.line - 1
        let shares = page.map { (line: $0, share: share(of: text, in: lines[$0].text)) }
        let best = shares.max { ($0.share, -abs($0.line - named)) < ($1.share, -abs($1.line - named)) }
        return best.map { $0.share >= 0.6 ? $0.line : named } ?? named
    }

    /// Whether somebody settles something there. Small models file every
    /// suggestion under decisions.
    static func settles(_ sentence: String) -> Bool {
        Cue.settling.isIn(sentence) && !Cue.inviting.isIn(sentence) && !Cue.supposing.isIn(sentence) && !sentence.hasSuffix("?")
    }

    /// The share of the pairs of letters in a sentence that were said there.
    static func share(of text: String, in said: String) -> Double {
        func pairs(_ text: String) -> Set<String> {
            let letters = Array(text.lowercased().filter { $0.isLetter || $0.isNumber })
            return Set(zip(letters, letters.dropFirst()).map { "\($0)\($1)" })
        }
        let mine = pairs(text)
        return mine.isEmpty ? 0 : Double(mine.intersection(pairs(said)).count) / Double(mine.count)
    }

    static func numbers(_ text: String) -> Set<String> {
        Set(text.replacingOccurrences(of: ",", with: "").split { !$0.isNumber }.map(String.init))
    }

    private static func letters(_ text: String) -> Int { text.count { $0.isLetter || $0.isNumber } }

    private static func short(_ due: String, in line: String) -> String? {
        let due = due.trimmingCharacters(in: .whitespacesAndNewlines)
        return !due.isEmpty && due.count <= 14 && line.contains(due) ? due : nil
    }

    // MARK: - Words

    /// The sentences of a line that a point is about, as they were said.
    private static func quote(_ text: String, from line: String) -> String {
        let kept = sentences(line).filter { share(of: $0, in: text) >= 0.5 || share(of: text, in: $0) >= 0.5 }
        return tidy(kept.isEmpty ? line : kept.joined(separator: " "))
    }

    static func sentences(_ line: String) -> [String] {
        var all = [""]
        for word in line.split(whereSeparator: \.isWhitespace) {
            let last = all[all.count - 1]
            if ".?!。？！".contains(last.last ?? " ") { all.append(String(word)) } else {
                all[all.count - 1] = last.isEmpty ? String(word) : "\(last) \(word)"
            }
        }
        return all.filter { !$0.isEmpty }
    }

    /// Without the "네, 음, 그쵸" in front.
    private static func tidy(_ text: String) -> String {
        var text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        while let filler = Cue.filling.first(in: text) {
            let rest = String(text.dropFirst(filler.count))
            guard rest.count >= 6 else { break }
            text = rest
        }
        return text
    }

    /// The model sometimes copies the front of a line: "12 S2: …".
    private static func withoutLabel(_ text: String) -> String {
        text.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: #"^\d*\s*(S\d+|화자 ?\d+|Speaker ?\d+):\s*|^\d+\s+[^:]{1,20}:\s*"#, with: "", options: .regularExpression)
    }

    // MARK: - Cutting

    struct Line: Equatable, Sendable {
        var who: String
        var text: String
        var start: TimeInterval
    }

    static let lineRoom = 240
    static let headRoom = 1_800

    /// Characters on a page. A small model sees more on a short page, but every
    /// page is two questions: an hour of talk would take ten minutes on 500.
    static func pageRoom(for all: Int) -> Int { max(500, min(1_500, all / 12)) }

    /// The talk line by line. One person talking for minutes is a single turn,
    /// too long to point at, so it is cut after sentences.
    static func lines(of transcript: AttributedTranscript) -> [Line] {
        transcript.turns.sorted { $0.start < $1.start }.flatMap { turn -> [Line] in
            let who = ClaudeSummarizer.speakerLabel(for: turn, in: transcript)
            var parts = [""]
            for word in turn.text.split(whereSeparator: \.isWhitespace) {
                let last = parts[parts.count - 1]
                if last.count + word.count > lineRoom || (last.count > lineRoom / 2 && ".?!。？！".contains(last.last ?? " ")) {
                    parts.append(String(word))
                } else {
                    parts[parts.count - 1] = last.isEmpty ? String(word) : "\(last) \(word)"
                }
            }
            let all = max(1, parts.reduce(0) { $0 + $1.count })
            var before = 0
            return parts.filter { !$0.isEmpty }.map { part in
                defer { before += part.count }
                return Line(who: who, text: part,
                            start: turn.start + (turn.end - turn.start) * Double(before) / Double(all))
            }
        }
    }

    /// Parts of about the same length.
    static func pages(_ lines: [Line], room: Int? = nil) -> [Range<Int>] {
        guard !lines.isEmpty else { return [] }
        let all = lines.reduce(0) { $0 + $1.text.count }
        let room = room ?? pageRoom(for: all)
        let count = max(1, (all + room - 1) / room)
        var pages: [Range<Int>] = []
        var start = 0, sum = 0
        for (index, line) in lines.enumerated() {
            if index > start, sum >= all * (pages.count + 1) / count {
                pages.append(start..<index)
                start = index
            }
            sum += line.text.count
        }
        return pages + [start..<lines.count]
    }

    /// What the title is written from: the decisions, then the first
    /// point of every page, then the next ones while there is room.
    static func digest(decisions: [String], sections: [[String]]) -> String {
        var room = headRoom
        func fits(_ text: String) -> Bool {
            guard text.count + 1 <= room else { return false }
            room -= text.count + 1
            return true
        }
        let settled = decisions.filter(fits)
        var taken = sections.map { _ in 0 }
        var full = false
        for rank in 0..<(sections.map(\.count).max() ?? 0) where !full {
            for (index, bullets) in sections.enumerated() where rank < bullets.count && !full {
                if fits(bullets[rank]) { taken[index] = rank + 1 } else { full = true }
            }
        }
        return (settled + zip(sections, taken).flatMap { $0.prefix($1) }).joined(separator: "\n")
    }
}

/// The words that tell what a line is, in Korean and English.
struct Cue: Sendable {
    private let pattern: NSRegularExpression

    private init(_ patterns: String..., options: NSRegularExpression.Options = .caseInsensitive) {
        pattern = try! NSRegularExpression(pattern: patterns.joined(separator: "|"), options: options)
    }

    func first(in text: String) -> String? { all(in: text).first }
    func isIn(_ text: String) -> Bool { first(in: text) != nil }

    func all(in text: String) -> [String] {
        let text = text.replacingOccurrences(of: "’", with: "'")
        return pattern.matches(in: text, range: NSRange(text.startIndex..., in: text))
            .compactMap { Range($0.range, in: text).map { String(text[$0]) } }
    }

    static let settling = Cue("기로|하죠|하시죠|[가합]시다|가죠|하자|로 정하|정하겠|정했|정해졌|확정|결정|로 할게|으로 해|그렇게 해|진행하|통일하",
                              #"\b(let's|we'll|we will|decided?|agreed?|settled?|final|go with|going with)\b"#)
    /// "수량도 정하죠" and "시작하시죠" open something, they settle nothing.
    static let inviting = Cue("(?<!로 )정하(시)?(죠|자)|(얘기|이야기|논의|시작|말씀|인사|소개)(을|를)? ?(하(시)?(죠|자)|합시다)",
                              #"\blet's (start|begin|talk|discuss|see|move on|decide)\b"#)
    static let promising = Cue("게요|께요|겠습니다|기로 ?(했|하)|맡|(제가|저는|저희가|우리가).*(거예요|겁니다|려고|예정)",
                               #"\b(I'll|I will|I can|let me|I'm going to|we'll|we will|on it)\b"#)
    static let finished = Cue("보냈|보내 ?드렸|끝냈|끝났|마쳤|완료했|완료됐|완료되|받았|전달했|전달 ?드렸|확인했|정리했|처리했|올렸|넘겼|예약했|홀드했|잡아 ?놨|잡아 ?뒀|만들었|만들어 ?놨|배포했|고쳤|수정했|바꿨|바뀌었|바뀌어|주문했|발주했|계약했|서명했|입금했|결제했|취소했|취소됐|미뤘|옮겼|제출했|등록했|신청했|구했|찾았|결정했|확정했|확정됐",
                              #"\b(I|we|he|she|they|it)('ve| have|'s| has|'re| were| was)? (already |just )?(sent|finished|completed|received|delivered|confirmed|uploaded|booked|reserved|deployed|shipped|fixed|changed|ordered|signed|paid|cancell?ed|submitted|registered|hired)\b|\balready (sent|done|finished|booked|paid|signed)\b"#)
    static let delayed = Cue("미루|미뤄|연기|취소|아직 ?못|못 ?(보내|했|하|끝)|않기로|안 ?하기로|늦어|어렵습니다|어려울",
                             #"\b(postpone|delay|cancel|push(ed|ing)? (it |that )?back|haven't (sent|finished|done|got)|not (ready|finished|done) yet)"#)
    static let introducing = Cue("(?:^|[\\s,.!의])(?:[김이박최정강조윤장임한오서신권황안송류유홍전고문양손배백허남심노하곽성차주우구민나진지엄채원천방공현함변염추도소석선설마길]|남궁|황보|제갈|선우|독고)[가-힣]{2}(?: ?(?:대표|기자|박사|부장|과장|차장|팀장|실장|이사|변호사|교수|매니저|디자이너|작가|감독|PD|피디))?(?:님)?(?:입니다|이에요|예요|이고|(?:이라고|라고) ?(?:합니다|해요|불러))|(?:이라고|라고) (?:불러|합니다)|본명",
                                 #"\b(?:[Mm]y name is|I'm|I am|[Tt]his is|[Cc]all me) [A-Z][a-z]+"#, options: [])
    static let supposing = Cue("만약|농담|이라면 .*겠", #"\b(what if|imagine|suppose|kidding|joking)\b"#)
    static let filling = Cue(#"^(?:네네|네|예|아니요|아뇨|아|음|어|자|그쵸|그렇죠|맞아요|좋아요|좋습니다|그럼요|저기|오|응|뭐)[,.!~]*\s+"#,
                             #"^(?:yeah|yes|okay|ok|well|um|uh|oh|right|so|sure|great)[,.!]+\s+"#)
    /// A letter that stands for something: ㄱ, or a capital inside a sentence.
    static let standIn = Cue("[ㄱ-ㅎㅏ-ㅣ]", #"(?<=[\p{L}\p{N},] )[A-HJ-Z](?![\p{L}\p{N}'])"#, options: [])
    /// Ends like something somebody says, not like something to do.
    static let sentence = Cue(#"[요다]\.?$"#)
    private static let days = Cue(
        #"(?:(?:오늘|내일|모레|글피|이번 ?주|다음 ?주|다다음 ?주|이번 ?달|다음 ?달|올해|내년|월말|연말|주말)(?: ?(?:안|중|초|말))?(?: (?:월|화|수|목|금|토|일)요일)?|(?:월|화|수|목|금|토|일)요일|\d+월(?: ?\d+일)?(?: (?:월|화|수|목|금|토|일)요일)?|\d+일(?: (?:월|화|수|목|금|토|일)요일)?)(?: ?(?:오전|오후|저녁|아침|밤|점심))?(?: ?\d+시(?: ?반)?)?(?: ?(?:까지|전까지|안에|안으로|중으로|중에|전에))?"#,
        #"(?:\b(?:by|before|until|on) )?\b(?:today|tonight|tomorrow(?: (?:morning|afternoon|evening))?|(?:this|next) (?:week|month|year|weekend|monday|tuesday|wednesday|thursday|friday|saturday|sunday)|(?:the )?end of (?:the |this |next )?(?:day|week|month|year)|monday|tuesday|wednesday|thursday|friday|saturday|sunday|(?:january|february|march|april|may|june|july|august|september|october|november|december) \d{1,2}(?:st|nd|rd|th)?)\b"#)

    /// The time a promise names, as it was said. A deadline beats another day in
    /// the same sentence.
    static func day(in text: String) -> String? {
        func isDeadline(_ day: String) -> Bool { day.contains("까지") || day.contains("안에") || day.lowercased().hasPrefix("by ") }
        return days.all(in: text).max { (isDeadline($0) ? 1 : 0, $0.count) < (isDeadline($1) ? 1 : 0, $1.count) }
    }
}

// MARK: - What the model is asked

struct CitedLine: Equatable, Sendable {
    /// Counted from 1.
    var line: Int
    var text: String
}

struct PageFacts: Equatable, Sendable {
    var topic: String
    var facts: [CitedLine]
    var decisions: [CitedLine]
}

struct PageTask: Equatable, Sendable {
    var line: Int
    var what: String
    var due: String
}

/// A protocol so the checks can be tested without a model.
protocol NoteModel: Sendable {
    func facts(in text: String, korean: Bool) async throws -> PageFacts
    func tasks(in text: String, korean: Bool) async throws -> [PageTask]
    func title(of points: String, korean: Bool) async throws -> String
}

enum NoteModelError: Error, LocalizedError, Equatable {
    /// The page, or the answer to it. Half a page fits.
    case tooLong
    case refused
    /// Apple Intelligence is still downloading, or iOS holds it back while the
    /// app is not in front. The notes are written the next time.
    case notNow

    var errorDescription: String? {
        switch self {
        case .tooLong, .refused:
            L("이 iPhone의 모델이 회의록을 쓰지 못했어요.", "The model on this iPhone couldn't write the notes.")
        case .notNow:
            L("Arca를 열어 두면 이 iPhone이 회의록을 써요.", "Keep Arca open and this iPhone writes the notes.")
        }
    }
}

#if canImport(FoundationModels)
import FoundationModels

extension OnDeviceSummarizer {
    /// Nil where Apple Intelligence can't run or is switched off.
    public static func apple() -> OnDeviceSummarizer? {
        guard #available(iOS 26.0, macOS 26.0, *) else { return nil }
        switch SystemLanguageModel.default.availability {
        case .available, .unavailable(.modelNotReady): return OnDeviceSummarizer(model: AppleNoteModel())
        case .unavailable: return nil
        }
    }

    /// Whether switching on Apple Intelligence is all that is missing.
    public static var needsAppleIntelligence: Bool {
        guard #available(iOS 26.0, macOS 26.0, *) else { return false }
        return SystemLanguageModel.default.availability == .unavailable(.appleIntelligenceNotEnabled)
    }
}

@available(iOS 26.0, macOS 26.0, *)
@Generable private struct FactAnswer {
    @Guide(description: "근거가 되는 줄 번호 (number of the line it comes from)") var line: Int
    @Guide(description: "나중에 다시 볼 내용을 정리한 한 문장. 줄을 그대로 베끼지 않는다 (one sentence, not a copy)") var text: String
}

@available(iOS 26.0, macOS 26.0, *)
@Generable private struct FactsAnswer {
    @Guide(description: "중요한 순서대로. 인사, 맞장구, 질문은 넣지 않는다 (most important first)", .maximumCount(6)) var facts: [FactAnswer]
    @Guide(description: "모두가 그렇게 하기로 정한 것. 없으면 빈 목록 (what everybody settled on, or empty)", .maximumCount(3)) var decisions: [FactAnswer]
    // Last on purpose. Asked first, the model wrote about the topic and left out
    // half of the facts.
    @Guide(description: "이 부분의 주제. 두세 단어 (topic in two or three words)") var topic: String
}

@available(iOS 26.0, macOS 26.0, *)
@Generable private struct TaskAnswer {
    @Guide(description: "하겠다고 말한 줄 번호 (number of the line where somebody says they will do it)") var line: Int
    @Guide(description: "할 일 (the task)") var what: String
    @Guide(description: "그 줄에서 말한 기한. 없으면 빈칸 (deadline as said, or empty)") var due: String
}

@available(iOS 26.0, macOS 26.0, *)
@Generable private struct TasksAnswer {
    @Guide(description: "없으면 빈 목록 (empty when there are none)", .maximumCount(5)) var tasks: [TaskAnswer]
}

@available(iOS 26.0, macOS 26.0, *)
@Generable private struct TitleAnswer {
    @Guide(description: "주제를 알 수 있는 짧은 제목. 문장이 아니다 (short title, not a sentence)") var title: String
}

/// The model that comes with Apple Intelligence.
@available(iOS 26.0, macOS 26.0, *)
struct AppleNoteModel: NoteModel {
    func facts(in text: String, korean: Bool) async throws -> PageFacts {
        let answer = try await ask(korean ? Self.factRules : Self.englishFactRules, text, FactsAnswer.self, 900)
        func cited(_ all: [FactAnswer]) -> [CitedLine] { all.map { CitedLine(line: $0.line, text: $0.text) } }
        return PageFacts(topic: answer.topic, facts: cited(answer.facts), decisions: cited(answer.decisions))
    }

    func tasks(in text: String, korean: Bool) async throws -> [PageTask] {
        try await ask(korean ? Self.taskRules : Self.englishTaskRules, text, TasksAnswer.self, 500).tasks
            .map { PageTask(line: $0.line, what: $0.what, due: $0.due) }
    }

    func title(of points: String, korean: Bool) async throws -> String {
        let rules = korean ? "대화에서 나온 내용만 가지고 제목을 한국어로 쓴다. 없는 말은 쓰지 않는다."
            : "Write a title in English, only from what was said. Add nothing."
        return try await ask(rules, points, TitleAnswer.self, 100).title
    }

    private func ask<Answer: Generable>(_ rules: String, _ text: String, _ type: Answer.Type,
                                        _ most: Int) async throws -> Answer {
        let model = SystemLanguageModel(guardrails: .permissiveContentTransformations)
        do {
            return try await LanguageModelSession(model: model, instructions: rules)
                .respond(to: text, generating: type,
                         options: GenerationOptions(sampling: .greedy, maximumResponseTokens: most)).content
        } catch let error as LanguageModelSession.GenerationError {
            switch error {
            // An answer cut off at its limit can't be read. The app sees no more
            // of it than that.
            case .exceededContextWindowSize, .decodingFailure: throw NoteModelError.tooLong
            case .assetsUnavailable, .rateLimited, .concurrentRequests: throw NoteModelError.notNow
            default: throw NoteModelError.refused
            }
        } catch {
            try Task.checkCancellation()
            // Not one of its own errors: the service behind it is gone or busy.
            throw NoteModelError.notNow
        }
    }

    // The examples are made of letters on purpose. With real words in them the
    // small model puts those words into the notes.
    private static let factRules = """
        너는 회의 메모를 정리한다. 번호가 붙은 대화를 받는다. 나중에 다시 볼 만한 사실만 골라 '무엇이 어떻다'는 문장으로 쓴다.
        숫자, 날짜, 이름, 금액, 이유를 빠뜨리지 않는다. 말이 나중에 바뀌었으면 마지막 값만 쓴다. 농담과 가정은 뺀다.
        예)
        3 S1: 안녕하세요, 반갑습니다.
        4 S2: ㄱ은 처음에 ㄴ이라고 했는데요, ㄷ으로 바뀌었어요.
        5 S1: 좋네요. 그럼 ㄷ으로 하죠.
        facts: 4 "ㄱ은 ㄴ에서 ㄷ으로 바뀌었다." / decisions: 5 "ㄷ으로 하기로 했다."
        인사나 자기소개(3번)는 넣지 않는다.
        """
    private static let taskRules = """
        번호가 붙은 대화에서 누군가 직접 하겠다고 말한 일만 찾는다. 질문, 부탁만 한 말, 이미 끝난 일, 의견은 할 일이 아니다.
        예)
        7 S1: ㄱ은 언제 되나요?
        8 S2: 제가 ㄴ까지 ㄱ 보내드릴게요.
        9 S1: 네, 감사합니다.
        tasks: 8 "ㄱ 보내기", 기한 "ㄴ까지"
        """
    private static let englishFactRules = """
        You tidy up meeting notes. You get a talk with numbered lines. Pick only facts worth reading again and write each as a full sentence in English.
        Keep numbers, dates, names, amounts and reasons. When something changed later in the talk, write only the last value. Leave out jokes and what-ifs.
        Example)
        3 S1: Hello, nice to meet you.
        4 S2: A was B at first, but it has changed to C.
        5 S1: Good. Let's go with C.
        facts: 4 "A changed from B to C." / decisions: 5 "They go with C."
        Greetings and introductions (line 3) are left out.
        """
    private static let englishTaskRules = """
        Find only the things that somebody in this numbered talk says they will do. Questions, mere requests, finished work and opinions are not tasks.
        Example)
        7 S1: When will A be ready?
        8 S2: I'll send you A by B.
        9 S1: Thank you.
        tasks: 8 "Send A", due "by B"
        """
}
#else
extension OnDeviceSummarizer {
    public static func apple() -> OnDeviceSummarizer? { nil }
    public static var needsAppleIntelligence: Bool { false }
}
#endif
