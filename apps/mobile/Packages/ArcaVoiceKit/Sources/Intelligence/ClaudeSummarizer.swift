import Foundation
import ArcaVoiceCore

/// Meeting-intelligence `Summarizer` backed by the Anthropic Messages API.
///
/// Builds a prompt from the speaker-attributed transcript (+ optional user notes
/// and a `NoteStyle`) and asks for an answer in the shape of `MeetingNotes`, so
/// it parses deterministically instead of scraping prose. The newest models take
/// that shape as a schema for the answer, the older one as a tool it has to call.
///
/// BYOK: the key is passed at init (read from the Keychain by the caller).
/// Meetings are Korean by default — the model is instructed to write notes in
/// the transcript's own language.
public struct ClaudeSummarizer: Summarizer {
    private static let toolName = "record_meeting_notes"
    /// The last model that can be made to call a tool. ARCA Cloud knows this
    /// name and picks its own model for it.
    private static let toolModel = "claude-sonnet-5"

    private let apiKey: String
    private let models: [String]
    private let endpoint: URL
    private let anthropicVersion: String
    private let maxTokens: Int
    private let urlSession: URLSession

    /// - Parameter models: the first one writes. The next is asked only when an
    ///   organization has no access to it, or when it can't finish its answer.
    public init(
        apiKey: String,
        models: [String]? = nil,
        endpoint: URL = ArcaCloud.anthropicMessagesURL,
        anthropicVersion: String = "2023-06-01",
        // A 90-minute meeting needs room for per-topic sections, quotes and
        // rationale; 4096 was the reason summaries came back as one paragraph.
        // Kept well under the model's 128K output ceiling because this request
        // is not streamed — a larger budget risks an HTTP timeout, not a bill.
        maxTokens: Int = 16000,
        urlSession: URLSession = .shared
    ) {
        self.apiKey = apiKey
        self.models = models ?? (endpoint == ArcaCloud.anthropicDirectURL
            ? ["claude-sonnet-5-6", Self.toolModel] : [Self.toolModel])
        self.endpoint = endpoint
        self.anthropicVersion = anthropicVersion
        self.maxTokens = maxTokens
        self.urlSession = urlSession
    }

    public func summarize(_ transcript: AttributedTranscript, userNotes: String?, style: NoteStyle) async throws -> MeetingNotes {
        var refused: (any Error)?
        for model in models {
            do {
                return try await write(transcript, userNotes: userNotes, style: style, with: model)
            } catch ClaudeSummarizerError.api(let status, let message) where [400, 403, 404].contains(status) {
                refused = ClaudeSummarizerError.api(status: status, message: message)
            } catch ClaudeSummarizerError.brokeOff {
                refused = ClaudeSummarizerError.brokeOff
            }
        }
        throw refused ?? ClaudeSummarizerError.invalidResponse
    }

    private func write(_ transcript: AttributedTranscript, userNotes: String?, style: NoteStyle,
                       with model: String) async throws -> MeetingNotes {
        let body = Self.requestBody(
            model: model,
            maxTokens: maxTokens,
            transcript: transcript,
            userNotes: userNotes,
            style: style
        )
        let httpBody: Data
        do {
            // Sorted, so that the schema is the same one every time: the newest
            // models compile it, and keep it for a day.
            httpBody = try JSONSerialization.data(withJSONObject: body, options: .sortedKeys)
        } catch {
            throw ClaudeSummarizerError.encoding(error)
        }

        var request = URLRequest(url: endpoint)
        request.httpMethod = "POST"
        // A long meeting's report is minutes of generation in one unstreamed
        // response; the 60-second default cut exactly those off.
        request.timeoutInterval = 300
        request.setValue(apiKey, forHTTPHeaderField: "x-api-key")
        request.setValue(anthropicVersion, forHTTPHeaderField: "anthropic-version")
        request.setValue("application/json", forHTTPHeaderField: "content-type")

        // The model occasionally breaks its own tool call — one field swallows
        // the rest as raw markup (`…</tldr><parameter name="sections">[…`),
        // leaving a summary that is half XML and has no sections. Ask again;
        // a third bad answer gets the markup cut off rather than shown.
        var attempt = 0
        while true {
            let data = try await withTransientRetry {
                try await Self.send(request, body: httpBody, session: urlSession)
            }
            AIUsageLog.recordResponse(provider: "anthropic", model: model, source: "summary", data: data)
            guard let input = try Self.toolUseInput(from: data) else {
                throw ClaudeSummarizerError.missingToolUse
            }
            attempt += 1
            if Self.containsToolMarkup(input) && attempt < 3 { continue }
            let clean = Self.strippingToolMarkup(input)
            do {
                let wire = try JSONSerialization.data(withJSONObject: clean)
                return try Self.notes(fromWireData: wire, style: style, userNotes: userNotes)
            } catch {
                // Strict tool use made this rare (1 in 24 measured), not impossible.
                if attempt < 3 { continue }
                throw error as? ClaudeSummarizerError ?? .decoding(error)
            }
        }
    }

    // MARK: - Broken tool calls

    static let toolMarkupMarkers = ["<parameter", "</parameter", "<invoke", "</tldr>", "</title>", "</sections>"]

    static func containsToolMarkup(_ value: Any) -> Bool {
        switch value {
        case let text as String: return toolMarkupMarkers.contains { text.contains($0) }
        case let array as [Any]: return array.contains(where: containsToolMarkup)
        case let object as [String: Any]: return object.values.contains(where: containsToolMarkup)
        default: return false
        }
    }

    /// Cuts every string at the first sign of leaked tool-call markup.
    static func strippingToolMarkup(_ value: Any) -> Any {
        switch value {
        case let text as String:
            let cut = toolMarkupMarkers.compactMap { text.range(of: $0)?.lowerBound }.min()
            return cut.map { String(text[..<$0]).trimmingCharacters(in: .whitespacesAndNewlines) } ?? text
        case let array as [Any]: return array.map(strippingToolMarkup)
        case let object as [String: Any]: return object.mapValues(strippingToolMarkup)
        default: return value
        }
    }

    /// One Messages call. Shared with `ClaudeSpeakerAttributor`.
    static func send(_ request: URLRequest, body: Data, session: URLSession) async throws -> Data {
        // upload(from:) — a long transcript makes a large body, which can hang
        // over HTTP/2 when sent as httpBody via data(for:).
        let (data, response): (Data, URLResponse)
        do {
            (data, response) = try await uploadBody(session, for: request, body: body)
        } catch {
            throw ClaudeSummarizerError.transport(error)
        }
        guard let http = response as? HTTPURLResponse else {
            throw ClaudeSummarizerError.invalidResponse
        }
        guard (200..<300).contains(http.statusCode) else {
            throw ClaudeSummarizerError.api(status: http.statusCode, message: apiErrorMessage(from: data))
        }
        // Success as far as HTTP goes, but the answer stops where it no longer
        // fitted the schema. There is nothing to keep of it.
        struct Message: Decodable { var stop_reason: String? }
        if (try? JSONDecoder().decode(Message.self, from: data))?.stop_reason == "schema_enforcement_failed" {
            throw ClaudeSummarizerError.brokeOff
        }
        return data
    }

    // MARK: - Request building

    public static func requestBody(
        model: String,
        maxTokens: Int,
        transcript: AttributedTranscript,
        userNotes: String?,
        style: NoteStyle
    ) -> [String: Any] {
        let callsTool = model == toolModel
        let tool = toolDefinition(style: style)
        var body: [String: Any] = [
            "model": model,
            "max_tokens": maxTokens,
            "system": systemPrompt(style: style, callsTool: callsTool),
            "messages": [
                [
                    "role": "user",
                    "content": userPrompt(transcript: transcript, userNotes: userNotes, style: style),
                ]
            ],
        ]
        if callsTool {
            body["tools"] = [tool]
            body["tool_choice"] = ["type": "tool", "name": toolName]
        } else if let schema = tool["input_schema"] {
            // The newest models reject a forced tool call; a schema for the
            // answer does the same job.
            body["output_config"] = ["effort": "low",
                                     "format": ["type": "json_schema", "schema": schema]] as [String: Any]
        }
        return body
    }

    public static func systemPrompt(style: NoteStyle, callsTool: Bool = true) -> String {
        var lines = [
            "You are ARCA, a meeting-intelligence assistant. You turn a speaker-attributed transcript into the report a busy person actually wants: whether or not they attended, they get the full picture in three minutes without touching the transcript.",
            "",
            "Quality bar:",
            "- Lead with outcomes, not process. Never write bare narration like \"discussed X\" / \"X에 대해 논의했다\" — always say what was said, by whom, and why it matters.",
            "- Preserve every concrete detail that carries meaning: numbers, amounts, prices, percentages, dates, deadlines, and the names of people, companies, and products. A summary that drops the numbers is useless.",
            "- When speakers disagree or weigh options, record the competing positions and the reason the discussion landed where it did.",
            "- Do not pad. If little of substance happened, keep the report short and honest — never inflate thin content into fake structure.",
            "",
            "Field guide:",
            "- tldr: 2–3 sentences — what this conversation was, the single most important outcome or takeaway, and what happens next.",
            "- sections: 2–6 topics ordered by importance, not chronology. Each heading names the topic concretely (\"미국 D2C 진출 채널\", not \"사업 논의\"). Each bullet is one standalone fact, claim, or argument, with its owner and its specifics.",
            "- decisions: only what was actually agreed or settled — a wish or an idea is not a decision. State each decision together with its stated reason or consequence.",
            "- actionItems: each must be executable weeks later without re-reading anything — start with a verb, name the concrete deliverable, and carry the needed context (a bare \"look into X\" is banned: say what, why, and how far). Resolve relative deadlines (\"다음 주까지\", \"by Friday\") into ISO dates using today's date from the prompt; due is null when none was stated.",
            "- openQuestions: questions raised but left unresolved — the things the attendees must not forget.",
            "",
            "Reading the transcript:",
            "- It comes from automatic speech recognition, so expect misheard words — especially names, numbers, and English terms inside Korean speech. Read through them using context, and when a term appears correctly elsewhere, use that spelling. Never guess a fact that isn't there.",
            "- Speaker labels were assigned from context, not from voices. \"화자 N\" / \"Speaker N\" is a person whose name was never said; keep that label rather than inventing a name.",
            "- A single-speaker recording is a personal voice memo or a talk: write it as notes for that person, and treat the tasks they mention for themselves as their action items.",
            "",
            "Rules:",
            "- Write every output field in the output language the prompt names — that is the language the meeting was held in.",
            "- Use speaker names exactly as they appear in the transcript. An action item's assigneeName is the person who took the task on — they said they would do it, or were asked and accepted — given by the label in front of their lines, copied exactly: \"Speaker 3\" stays \"Speaker 3\", also when the talk shows a name. Whoever merely mentioned it is not the owner. It is null when that isn't clear; never guess.",
            "- Every action item cites `evidence`: the [hh:mm:ss] times of the transcript lines showing the request and the acceptance.",
            "- Never invent content, decisions, owners, or deadlines that are not in the transcript.",
            callsTool ? "- Call the \(toolName) tool exactly once with your result."
                : "- Answer with the report as JSON.",
        ]
        if style == .enhancedNotes {
            lines.append("- The user provided rough notes: complete and clean them up using the transcript, preserving the user's intent and structure, and return them in enhancedNotesMarkdown.")
        }
        return lines.joined(separator: "\n")
    }

    static func userPrompt(transcript: AttributedTranscript, userNotes: String?, style: NoteStyle,
                           today: Date? = nil) -> String {
        var sections: [String] = []

        let styleHint: String
        switch style {
        case .meetingSummary:
            styleHint = "Produce the structured meeting report."
        case .enhancedNotes:
            styleHint = "Enhance the user's rough notes using the transcript, and also produce the structured meeting report."
        case .actionItems:
            styleHint = "Focus on extracting clear, assignable action items (plus the structured meeting report)."
        }
        sections.append("Task: \(styleHint)")
        sections.append("Output language: \(outputLanguage(for: transcript)).")

        // The model needs an anchor date to turn "다음 주 금요일까지" into a real
        // due date: the day of the recording, which can be weeks ago.
        let today = today ?? transcript.recordedAt ?? Date()
        var context = ["Today's date: \(dateLine(from: today))."]
        let minutes = Int((transcript.turns.map(\.end).max() ?? 0) / 60)
        if minutes >= 1 {
            context.append("Meeting duration: about \(minutes) minutes.")
        }
        sections.append(context.joined(separator: " "))
        // Weekday arithmetic is where the model slips: "수요일까지" said on a
        // Wednesday came back as Thursday's date. A lookup table beats asking
        // it to count.
        sections.append("Calendar for relative deadlines (use it; don't compute weekdays): "
                        + upcomingDates(from: today))

        if let userNotes, !userNotes.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            sections.append("User's rough notes:\n\(userNotes)")
        }

        sections.append("Transcript:\n\(formatTranscript(transcript))")
        return sections.joined(separator: "\n\n")
    }

    static func dateLine(from date: Date) -> String {
        let formatter = DateFormatter()
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "yyyy-MM-dd (EEEE)"
        return formatter.string(from: date)
    }

    /// Decided in code, not left to the model: with Korean all over the
    /// instructions, an English meeting came back summarized in Korean.
    /// Counted in words, and a word with any Hangul in it is Korean —
    /// "review할게요" is Korean grammar wrapped around an English word, and
    /// Korean speech is full of those.
    static func outputLanguage(for transcript: AttributedTranscript) -> String {
        var korean = 0, english = 0
        for word in transcript.turns.map(\.text).joined(separator: " ").split(whereSeparator: \.isWhitespace) {
            if word.unicodeScalars.contains(where: { (0xAC00...0xD7A3).contains($0.value) }) {
                korean += 1
            } else if word.unicodeScalars.contains(where: { $0.isASCII && $0.properties.isAlphabetic }) {
                english += 1
            }
        }
        return korean * 2 >= english ? "Korean" : "English"
    }

    /// The next three weeks as "yyyy-MM-dd Weekday", today first.
    static func upcomingDates(from date: Date, days: Int = 21) -> String {
        let calendar = Calendar(identifier: .gregorian)
        let formatter = DateFormatter()
        formatter.calendar = calendar
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "yyyy-MM-dd EEE"
        return (0..<days).compactMap { calendar.date(byAdding: .day, value: $0, to: date) }
            .map { formatter.string(from: $0) }
            .joined(separator: ", ")
    }

    public static func formatTranscript(_ transcript: AttributedTranscript) -> String {
        transcript.turns
            .sorted { $0.start < $1.start }
            .map { turn in
                "[\(timecode(turn.start))] \(speakerLabel(for: turn, in: transcript)): \(turn.text)"
            }
            .joined(separator: "\n")
    }

    /// "00:03:41" or "[03:41]" → seconds. Nil for anything else.
    static func seconds(fromTimecode raw: String) -> TimeInterval? {
        let parts = raw.trimmingCharacters(in: CharacterSet(charactersIn: "[] ")).split(separator: ":")
        guard (2...3).contains(parts.count) else { return nil }
        let numbers = parts.compactMap { Double($0) }
        guard numbers.count == parts.count else { return nil }
        return numbers.reduce(0) { $0 * 60 + $1 }
    }

    public static func timecode(_ seconds: TimeInterval) -> String {
        let total = Int(max(0, seconds).rounded())
        return String(format: "%02d:%02d:%02d", total / 3600, (total % 3600) / 60, total % 60)
    }

    /// The label shown for a turn, using the same "Me"/"Other" vocabulary as the
    /// transcript export (`RecordingSession.exportSpeakerName`).
    ///
    /// A resolved name wins. Failing that, a `"<channel>:<diarizationLabel>"`
    /// key is a channel artefact, not a name, so it renders as the channel —
    /// keeping the diarization tag (`Other(S1)`, `Other(S2)`) so distinct remote
    /// voices stay distinguishable. A bare key is already a display name: that
    /// is how stored segments carry the resolved speaker.
    public static func speakerLabel(for turn: SpeakerTurn, in transcript: AttributedTranscript) -> String {
        if let name = transcript.speakerNames[turn.speakerKey], !name.isEmpty { return name }
        if let colon = turn.speakerKey.firstIndex(of: ":") {
            if turn.channel == .microphone { return "Me" }
            let tag = String(turn.speakerKey[turn.speakerKey.index(after: colon)...])
            return tag.isEmpty ? "Other" : "Other(\(tag))"
        }
        if turn.speakerKey.isEmpty {
            return turn.channel == .microphone ? "Me" : "Other"
        }
        return turn.speakerKey
    }

    static func toolDefinition(style: NoteStyle) -> [String: Any] {
        var properties: [String: Any] = [
            "title": [
                "type": "string",
                "description": "A short, specific title naming the topic and, when there is one, the outcome — e.g. \"미국 진출 전략: D2C 우선 결정\", not \"주간 회의\".",
            ],
            "tldr": [
                "type": "string",
                "description": "2–3 sentences: what this conversation was, the single most important outcome or takeaway, and what happens next. No markdown headings.",
            ],
            "sections": [
                "type": "array",
                "description": "The discussion broken into 2–6 topics, ordered by importance. Skip small talk.",
                "items": [
                    "type": "object",
                    "properties": [
                        "heading": ["type": "string", "description": "The topic, stated concretely."],
                        "bullets": [
                            "type": "array",
                            "description": "Standalone facts, claims, or arguments — each with its owner and its specifics (numbers, names, reasons).",
                            "items": ["type": "string"],
                        ],
                    ],
                    "required": ["heading", "bullets"],
                    "additionalProperties": false,
                ],
            ],
            "decisions": [
                "type": "array",
                "description": "Only what was actually agreed or settled. Each entry states the decision plus its stated reason or consequence, e.g. \"미국 시장 우선 진출 — 국내 OEM 협상이 막혀 있고 마진 구조가 미국이 유리해서\".",
                "items": ["type": "string"],
            ],
            "actionItems": [
                "type": "array",
                "description": "Action items agreed in the meeting. Each must stand alone in a todo list weeks later.",
                "items": [
                    "type": "object",
                    "properties": [
                        "text": ["type": "string", "description": "Verb-first, concrete deliverable, with enough context to act without re-reading the meeting. Never a bare \"알아보기\"/\"look into\"."],
                        // What may be missing has to be allowed to be null. The
                        // newest models stop in the middle of the answer where
                        // the text says "omit" and the schema says "required".
                        "assigneeName": ["type": ["string", "null"], "description": "Who took it on: the label in front of their lines in the transcript, copied exactly."],
                        "due": ["type": ["string", "null"], "description": "Due date as an ISO 8601 date (YYYY-MM-DD). Resolve relative mentions using today's date from the prompt; null if no deadline was stated."],
                        "evidence": ["type": "array", "items": ["type": "string"],
                                     "description": "The [hh:mm:ss] times of the lines where the task was asked for and accepted."],
                    ],
                    "required": ["text", "assigneeName", "due", "evidence"],
                    "additionalProperties": false,
                ],
            ],
            "openQuestions": [
                "type": "array",
                "description": "Questions raised but left unresolved — what the attendees must not forget. Empty array if none.",
                "items": ["type": "string"],
            ],
        ]

        var required = ["title", "tldr", "sections", "decisions", "actionItems", "openQuestions"]

        if style == .enhancedNotes {
            properties["enhancedNotesMarkdown"] = [
                "type": "string",
                "description": "The user's rough notes, rewritten and completed using transcript context.",
            ]
            required.append("enhancedNotesMarkdown")
        }

        // `strict` makes the API hold the call to this schema. Without it the
        // model broke the call on most runs of one test meeting — arrays sent
        // as strings, `<parameter name=…>` markup inside field values.
        return [
            "name": toolName,
            "description": "Record the structured meeting notes.",
            "strict": true,
            "input_schema": [
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            ],
        ]
    }

    // MARK: - Response parsing

    /// Wire shape of the tool input — `due` stays a string here so decoding never
    /// depends on a `Date` strategy; we parse it into `MeetingNotes` below.
    /// `summaryMarkdown` survives as an optional legacy field so a model that
    /// ignores the section structure still yields a usable summary.
    struct NotesToolInput: Decodable {
        struct ActionItem: Decodable {
            var text: String
            var assigneeName: String?
            var due: String?
            var evidence: [String]?
        }
        struct Section: Decodable {
            var heading: String
            var bullets: [String]
        }
        /// The time-anchored per-topic form. The current schema asks for
        /// `sections` instead, but notes generated under the topic schema — and
        /// the OpenAI path when the model reverts to it — still decode here.
        struct Topic: Decodable {
            var title: String
            var timeRange: String?
            var keyPoints: [String]?
            var quotes: [String]?
        }
        /// Accepts either a bare string (the current schema) or the object form
        /// carrying rationale and decider, so neither shape is a decode failure.
        struct Decision: Decodable {
            var decision: String
            var rationale: String?
            var decidedBy: String?

            init(from decoder: Decoder) throws {
                if let text = try? decoder.singleValueContainer().decode(String.self) {
                    decision = text
                    return
                }
                enum Key: String, CodingKey { case decision, rationale, decidedBy }
                let container = try decoder.container(keyedBy: Key.self)
                decision = try container.decode(String.self, forKey: .decision)
                rationale = try container.decodeIfPresent(String.self, forKey: .rationale)
                decidedBy = try container.decodeIfPresent(String.self, forKey: .decidedBy)
            }
        }
        var title: String
        var tldr: String?
        var sections: [Section]?
        var summaryMarkdown: String?
        var topics: [Topic]?
        var decisions: [Decision]?
        var actionItems: [ActionItem]?
        var openQuestions: [String]?
        var enhancedNotesMarkdown: String?
    }

    /// The prompt asks for an explicit "미상"/"미정" rather than a blank when
    /// something is undeterminable — that keeps the model from quietly dropping
    /// the field, but the literal placeholder is noise once it reaches the note
    /// ("근거: 미상"). Fold both forms back to nil; every renderer already has
    /// its own 미지정/미정 fallback.
    static let unknownPlaceholders: Set<String> = [
        "미상", "미정", "미확정", "없음", "해당 없음", "n/a", "na", "unknown", "none", "tbd",
    ]

    static func blankToNil(_ value: String?) -> String? {
        guard let value else { return nil }
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              !unknownPlaceholders.contains(trimmed.lowercased()) else { return nil }
        return trimmed
    }

    public static func parseNotes(from data: Data, style: NoteStyle, userNotes: String?) throws -> MeetingNotes {
        guard let toolInput = try toolUseInput(from: data) else {
            throw ClaudeSummarizerError.missingToolUse
        }

        let inputData: Data
        do {
            inputData = try JSONSerialization.data(withJSONObject: toolInput)
        } catch {
            throw ClaudeSummarizerError.decoding(error)
        }
        return try notes(fromWireData: inputData, style: style, userNotes: userNotes)
    }

    /// Shared by the Anthropic and OpenAI paths: both produce the same wire JSON.
    static func notes(fromWireData inputData: Data, style: NoteStyle, userNotes: String?) throws -> MeetingNotes {
        let wire: NotesToolInput
        do {
            wire = try JSONDecoder().decode(NotesToolInput.self, from: inputData)
        } catch {
            throw ClaudeSummarizerError.decoding(error)
        }

        let sections = wire.sections ?? []
        let topics = (wire.topics ?? []).map { topic in
            MeetingNotes.Topic(
                title: topic.title,
                timeRange: topic.timeRange ?? "",
                keyPoints: topic.keyPoints ?? [],
                quotes: topic.quotes ?? []
            )
        }
        let decisionDetails = (wire.decisions ?? []).map { decision in
            MeetingNotes.Decision(
                decision: decision.decision,
                rationale: blankToNil(decision.rationale),
                decidedBy: blankToNil(decision.decidedBy)
            )
        }
        let openQuestions = (wire.openQuestions ?? []).filter { !$0.isEmpty }
        let actionItems = (wire.actionItems ?? []).map { item in
            // A deadline that isn't a calendar date used to be thrown away by
            // `parseDate`; keep the stated text alongside it.
            let parsed = parseDate(item.due)
            let cited = (item.evidence ?? []).compactMap(seconds(fromTimecode:))
            return MeetingNotes.ActionItem(
                text: item.text,
                assigneeName: blankToNil(item.assigneeName),
                due: parsed,
                dueText: parsed == nil ? blankToNil(item.due) : nil,
                evidence: cited.isEmpty ? nil : cited,
                dueDay: parsed != nil && item.due?.count == 10 ? item.due : nil
            )
        }

        // Only surface enhanced notes when the caller asked for that style and
        // actually supplied notes to enhance.
        let enhanced: String?
        if style == .enhancedNotes,
           let userNotes, !userNotes.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            enhanced = wire.enhancedNotesMarkdown
        } else {
            enhanced = nil
        }

        // Two report shapes reach this point: the current TL;DR + sections one,
        // and the time-anchored topic one. Render whichever the model actually
        // returned rather than dropping the half it wasn't asked for.
        let summary: String
        if sections.isEmpty, !topics.isEmpty {
            summary = MeetingNotes.composeSummaryMarkdown(
                overview: wire.summaryMarkdown ?? wire.tldr ?? "",
                topics: topics,
                openQuestions: openQuestions)
        } else {
            summary = composeSummaryMarkdown(
                tldr: wire.tldr,
                sections: sections,
                openQuestions: openQuestions,
                legacySummary: wire.summaryMarkdown
            )
        }

        return MeetingNotes(
            title: wire.title,
            summaryMarkdown: summary,
            decisions: decisionDetails.map(\.line),
            actionItems: actionItems,
            enhancedNotesMarkdown: enhanced,
            topics: topics,
            decisionDetails: decisionDetails,
            openQuestions: openQuestions
        )
    }

    /// One report layout for every consumer (detail view, clipboard, Obsidian,
    /// nightly digest): TL;DR paragraph, bold topic headers with bullets, then
    /// open questions. Bold headers rather than `#` headings — SwiftUI's inline
    /// markdown renders bold but shows heading marks literally.
    static func composeSummaryMarkdown(
        tldr: String?,
        sections: [NotesToolInput.Section],
        openQuestions: [String],
        legacySummary: String?
    ) -> String {
        var blocks: [String] = []
        if let tldr = tldr?.trimmingCharacters(in: .whitespacesAndNewlines), !tldr.isEmpty {
            blocks.append(tldr)
        }
        for section in sections where !section.bullets.isEmpty {
            let bullets = section.bullets.map { "- \($0)" }.joined(separator: "\n")
            blocks.append("**\(section.heading)**\n\(bullets)")
        }
        if !openQuestions.isEmpty {
            let heading = containsHangul(blocks.joined() + openQuestions.joined())
                ? "미해결 질문" : "Open questions"
            blocks.append("**\(heading)**\n" + openQuestions.map { "- \($0)" }.joined(separator: "\n"))
        }
        if blocks.isEmpty {
            return legacySummary?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        }
        return blocks.joined(separator: "\n\n")
    }

    /// The report follows the transcript's language, not the app locale, so the
    /// one label we add ourselves has to be inferred from the content.
    static func containsHangul(_ text: String) -> Bool {
        text.unicodeScalars.contains { (0xAC00...0xD7A3).contains($0.value) }
    }

    /// The notes as the model sent them: the input of its tool call, or the JSON
    /// it was asked to answer with.
    static func toolUseInput(from data: Data) throws -> [String: Any]? {
        let object: Any
        do {
            object = try JSONSerialization.jsonObject(with: data)
        } catch {
            throw ClaudeSummarizerError.decoding(error)
        }
        guard let root = object as? [String: Any],
              let content = root["content"] as? [[String: Any]] else {
            return nil
        }
        for block in content {
            if block["type"] as? String == "tool_use",
               let input = block["input"] as? [String: Any] {
                return input
            }
        }
        let text = content.compactMap { $0["type"] as? String == "text" ? $0["text"] as? String : nil }.joined()
        return (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any]
    }

    public static func parseDate(_ string: String?) -> Date? {
        guard let string, !string.isEmpty else { return nil }
        // Accept full ISO 8601 timestamps and bare calendar dates.
        let isoFull = ISO8601DateFormatter()
        if let date = isoFull.date(from: string) { return date }

        let dateOnly = DateFormatter()
        dateOnly.calendar = Calendar(identifier: .gregorian)
        dateOnly.locale = Locale(identifier: "en_US_POSIX")
        dateOnly.timeZone = TimeZone(identifier: "UTC")
        dateOnly.dateFormat = "yyyy-MM-dd"
        return dateOnly.date(from: string)
    }

    public static func apiErrorMessage(from data: Data) -> String {
        struct ErrorEnvelope: Decodable {
            struct APIError: Decodable { var message: String? }
            var error: APIError?
        }
        if let envelope = try? JSONDecoder().decode(ErrorEnvelope.self, from: data),
           let message = envelope.error?.message, !message.isEmpty {
            return message
        }
        if let raw = String(data: data, encoding: .utf8), !raw.isEmpty {
            return raw
        }
        return "Unknown error."
    }
}

public enum ClaudeSummarizerError: Error, CustomStringConvertible, LocalizedError, TransientError {
    case encoding(Error)
    case transport(Error)
    case invalidResponse
    case api(status: Int, message: String)
    case missingToolUse
    case brokeOff
    case decoding(Error)

    public var description: String {
        switch self {
        case .encoding(let error):
            return "Could not encode the summarization request: \(error.localizedDescription)"
        case .transport(let error):
            return "Network error contacting Anthropic: \(error.localizedDescription)"
        case .invalidResponse:
            return "Anthropic returned a response that was not HTTP."
        case .api(let status, let message):
            return "Anthropic summarization failed (HTTP \(status)): \(message)"
        case .missingToolUse:
            return "Anthropic response did not contain the expected structured notes."
        case .brokeOff:
            return "Anthropic's answer broke off before its end."
        case .decoding(let error):
            return "Could not parse the structured notes: \(error.localizedDescription)"
        }
    }

    public var errorDescription: String? { description }

    public var isTransient: Bool {
        switch self {
        case .transport(let error): return isTransientTransportError(error)
        case .api(let status, _): return isTransientHTTPStatus(status)
        // The same question often gets a whole answer the next time.
        case .brokeOff: return true
        case .encoding, .invalidResponse, .missingToolUse, .decoding: return false
        }
    }
}
