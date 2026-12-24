import Testing
import Foundation
import ArcaVoiceKit
@testable import Intelligence

@Suite struct OpenAIDiarizedTranscriberTests {
    @Test func decodesDiarizedSegmentsWithSpeakerLabels() throws {
        let json = """
        {
          "task": "transcribe",
          "language": "ko",
          "text": "안녕하세요 반갑습니다",
          "segments": [
            {"speaker": "A", "start": 0.0, "end": 1.5, "text": "안녕하세요"},
            {"speaker": "B", "start": 1.6, "end": 3.0, "text": "반갑습니다"}
          ]
        }
        """
        let transcript = try OpenAIDiarizedTranscriber.decodeTranscript(
            from: Data(json.utf8), channel: .systemAudio
        )

        #expect(transcript.channel == .systemAudio)
        #expect(transcript.languageCode == "ko")
        #expect(transcript.segments.count == 2)
        #expect(transcript.segments.map(\.text) == ["안녕하세요", "반갑습니다"])
        #expect(transcript.segments.map(\.speakerLabel) == ["A", "B"])
        #expect(transcript.segments[0].start == 0.0)
        #expect(transcript.segments[0].end == 1.5)
        #expect(transcript.segments[1].start == 1.6)
    }

    @Test func decodesEmptyWhenNoSegments() throws {
        let json = #"{"language": "en", "text": ""}"#
        let transcript = try OpenAIDiarizedTranscriber.decodeTranscript(
            from: Data(json.utf8), channel: .microphone
        )
        #expect(transcript.segments.isEmpty)
        #expect(transcript.channel == .microphone)
    }

    @Test func toleratesMissingTimestampsAndSpeaker() throws {
        let json = #"{"segments": [{"text": "just words"}]}"#
        let transcript = try OpenAIDiarizedTranscriber.decodeTranscript(
            from: Data(json.utf8), channel: .microphone
        )
        #expect(transcript.segments.count == 1)
        #expect(transcript.segments[0].start == 0)
        #expect(transcript.segments[0].end == 0)
        #expect(transcript.segments[0].speakerLabel == nil)
    }

    @Test func collapsesRepeatedHallucinatedSegmentsIntoOne() throws {
        // Silence on a channel makes this model hallucinate the same short
        // filler word at regular intervals — four "you" segments 30s apart,
        // exactly what showed up in a real transcript.
        let json = """
        {"segments": [
          {"speaker": "S1", "start": 5088, "end": 5090, "text": "you"},
          {"speaker": "S1", "start": 5118, "end": 5120, "text": "you"},
          {"speaker": "S1", "start": 5148, "end": 5150, "text": "you"},
          {"speaker": "S1", "start": 5178, "end": 5180, "text": "you"}
        ]}
        """
        let transcript = try OpenAIDiarizedTranscriber.decodeTranscript(
            from: Data(json.utf8), channel: .systemAudio
        )
        #expect(transcript.segments.count == 1)
        #expect(transcript.segments[0].text == "you")
        #expect(transcript.segments[0].start == 5088)
        #expect(transcript.segments[0].end == 5180)
    }

    @Test func collapsesRepeatedPhraseWithinASingleSegment() throws {
        let looped = String(repeating: "I don't know how to put it. ", count: 20).trimmingCharacters(in: .whitespaces)
        let json = """
        {"segments": [{"speaker": "Me", "start": 5191, "end": 5220, "text": "\(looped)"}]}
        """
        let transcript = try OpenAIDiarizedTranscriber.decodeTranscript(
            from: Data(json.utf8), channel: .microphone
        )
        #expect(transcript.segments.count == 1)
        #expect(transcript.segments[0].text == "I don't know how to put it.")
    }

    @Test func doesNotCollapseTwoRepeatsOrDifferentSpeakers() throws {
        // Two in a row is an ordinary acknowledgment, not a hallucination loop.
        let twice = #"{"segments": [{"speaker": "S1", "start": 0, "end": 1, "text": "네"}, {"speaker": "S1", "start": 1, "end": 2, "text": "네"}]}"#
        let twiceTranscript = try OpenAIDiarizedTranscriber.decodeTranscript(from: Data(twice.utf8), channel: .systemAudio)
        #expect(twiceTranscript.segments.count == 2)

        // Three repeats but alternating speakers is a real back-and-forth.
        let alternating = #"""
        {"segments": [
          {"speaker": "A", "start": 0, "end": 1, "text": "네"},
          {"speaker": "B", "start": 1, "end": 2, "text": "네"},
          {"speaker": "A", "start": 2, "end": 3, "text": "네"}
        ]}
        """#
        let alternatingTranscript = try OpenAIDiarizedTranscriber.decodeTranscript(from: Data(alternating.utf8), channel: .systemAudio)
        #expect(alternatingTranscript.segments.count == 3)
    }

    @Test func extractsApiErrorMessage() {
        let json = #"{"error": {"message": "Invalid file format.", "type": "invalid_request_error"}}"#
        let message = OpenAIDiarizedTranscriber.apiErrorMessage(from: Data(json.utf8))
        #expect(message == "Invalid file format.")
    }

    @Test func apiErrorFallsBackToRawBody() {
        let raw = "Bad Gateway"
        let message = OpenAIDiarizedTranscriber.apiErrorMessage(from: Data(raw.utf8))
        #expect(message == "Bad Gateway")
    }

    @Test func multipartFileStreamsAudioWithWhisperFields() throws {
        let audio = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-test-\(UUID().uuidString).wav")
        try Data([0x01, 0x02, 0x03]).write(to: audio)
        defer { try? FileManager.default.removeItem(at: audio) }

        let bodyFile = try OpenAIDiarizedTranscriber.writeMultipartFile(
            boundary: "BND",
            audioURL: audio,
            model: "whisper-1",
            language: "ko",
            prompt: "민성, ARCA"
        )
        defer { try? FileManager.default.removeItem(at: bodyFile) }

        let body = try Data(contentsOf: bodyFile)
        let text = String(decoding: body, as: UTF8.self)
        #expect(text.contains("name=\"model\""))
        #expect(text.contains("whisper-1"))
        #expect(text.contains("name=\"response_format\""))
        #expect(text.contains("verbose_json"))
        // Sampling is what makes whisper loop on quiet passages.
        #expect(text.contains("name=\"temperature\""))
        #expect(text.contains("name=\"language\""))
        #expect(text.contains("name=\"prompt\""))
        #expect(text.contains("민성, ARCA"))
        #expect(text.contains("filename=\"\(audio.lastPathComponent)\""))
        #expect(text.contains("Content-Type: audio/wav"))
        #expect(text.contains("--BND--"))
        #expect(body.contains(Data([0x01, 0x02, 0x03])))
    }

    /// Whisper without a language guesses, and on Korean room audio it guesses
    /// English and then hallucinates. There must always be a hint.
    @Test func languageAlwaysResolvesEvenWithNoHint() {
        #expect(OpenAIDiarizedTranscriber.resolvedLanguage(
            TranscriptHints(languageCodes: [])) == "ko")
        #expect(OpenAIDiarizedTranscriber.resolvedLanguage(
            TranscriptHints(languageCodes: ["en"])) == "en")
        #expect(OpenAIDiarizedTranscriber.resolvedLanguage(
            TranscriptHints(languageCodes: [" "])) == "ko")
    }

    @Test func promptHintCarriesVocabularyOrNothing() {
        #expect(OpenAIDiarizedTranscriber.promptHint(TranscriptHints(languageCodes: ["en"])) == nil)
        #expect(OpenAIDiarizedTranscriber.promptHint(
            TranscriptHints(vocabulary: ["민성", " ", "ARCA"], languageCodes: ["en"])) == "민성, ARCA")
    }

    /// Korean audio gets a mixed-script prompt so English terms stay in Latin letters.
    @Test func koreanPromptSeedsMixedScript() {
        let seed = OpenAIDiarizedTranscriber.koreanStyleSeed
        #expect(OpenAIDiarizedTranscriber.promptHint(TranscriptHints(languageCodes: ["ko"])) == seed)
        #expect(OpenAIDiarizedTranscriber.promptHint(
            TranscriptHints(vocabulary: ["민성"], languageCodes: ["ko"])) == "민성. \(seed)")
    }
}

@Suite struct ClaudeSummarizerTests {
    private func toolUseResponse(input: String) -> Data {
        let json = """
        {
          "id": "msg_1",
          "type": "message",
          "role": "assistant",
          "model": "claude-sonnet-5",
          "content": [
            {"type": "text", "text": "Here are the notes."},
            {"type": "tool_use", "id": "toolu_1", "name": "record_meeting_notes", "input": \(input)}
          ],
          "stop_reason": "tool_use"
        }
        """
        return Data(json.utf8)
    }

    @Test func parsesNotesFromToolUseBlock() throws {
        let input = """
        {
          "title": "주간 회의",
          "summaryMarkdown": "## 요약\\n제품 로드맵 논의",
          "topics": [
            {
              "title": "보조지표 선정",
              "timeRange": "00:03:12–00:21:40",
              "keyPoints": ["RSI 30/70 기준", "MACD 12-26-9"],
              "quotes": ["RSI가 30 밑으로 가면 분할 매수합니다"]
            }
          ],
          "decisions": [
            {"decision": "출시일을 6월로 확정", "rationale": "QA 일정이 5월까지 밀려서", "decidedBy": "민성"}
          ],
          "actionItems": [
            {"text": "디자인 시안 준비", "assigneeName": "민성", "due": "2026-07-10"},
            {"text": "QA 계획 작성", "assigneeName": "미정", "due": "다음 주 화요일"},
            {"text": "API 문서 정리", "assigneeName": "", "due": "미정"}
          ],
          "openQuestions": ["수수료 협상은 누가 담당할지"]
        }
        """
        let notes = try ClaudeSummarizer.parseNotes(
            from: toolUseResponse(input: input), style: .meetingSummary, userNotes: nil
        )

        #expect(notes.title == "주간 회의")
        #expect(notes.summaryMarkdown.contains("제품 로드맵"))

        // Topic detail and open questions ride inside summaryMarkdown so every
        // existing reader picks them up.
        #expect(notes.summaryMarkdown.contains("## 주제별 상세"))
        #expect(notes.summaryMarkdown.contains("**00:03:12–00:21:40 · 보조지표 선정**"))
        #expect(notes.summaryMarkdown.contains("- RSI 30/70 기준"))
        #expect(notes.summaryMarkdown.contains("> RSI가 30 밑으로 가면 분할 매수합니다"))
        #expect(notes.summaryMarkdown.contains("### 미해결 질문"))
        #expect(notes.summaryMarkdown.contains("- 수수료 협상은 누가 담당할지"))

        #expect(notes.topics.count == 1)
        #expect(notes.topics[0].keyPoints.count == 2)
        #expect(notes.openQuestions == ["수수료 협상은 누가 담당할지"])

        // Structured decisions, plus the flattened lines the wire format keeps.
        #expect(notes.decisionDetails.count == 1)
        #expect(notes.decisionDetails[0].rationale == "QA 일정이 5월까지 밀려서")
        #expect(notes.decisionDetails[0].decidedBy == "민성")
        #expect(notes.decisions == ["출시일을 6월로 확정 — 근거: QA 일정이 5월까지 밀려서 (결정: 민성)"])

        #expect(notes.actionItems.count == 3)
        #expect(notes.actionItems[0].text == "디자인 시안 준비")
        #expect(notes.actionItems[0].assigneeName == "민성")
        #expect(notes.actionItems[0].due != nil)
        #expect(notes.actionItems[0].dueText == nil)
        // A stated-but-unparseable deadline is kept as text, not dropped.
        #expect(notes.actionItems[1].assigneeName == nil)   // "미정" folds to nil
        #expect(notes.actionItems[1].due == nil)
        #expect(notes.actionItems[1].dueText == "다음 주 화요일")
        #expect(notes.actionItems[1].dueDisplay == "다음 주 화요일")
        #expect(notes.actionItems[2].assigneeName == nil)
        // "미정" is the schema's explicit unknown, not a deadline to print twice.
        #expect(notes.actionItems[2].dueText == nil)
        #expect(notes.actionItems[2].dueDisplay == "미정")
        // meetingSummary style never surfaces enhanced notes.
        #expect(notes.enhancedNotesMarkdown == nil)
    }

    @Test func parsesDecisionsGivenAsPlainStrings() throws {
        let input = """
        {
          "title": "메모",
          "summaryMarkdown": "요약",
          "decisions": ["출시일을 6월로 확정"],
          "actionItems": []
        }
        """
        let notes = try ClaudeSummarizer.parseNotes(
            from: toolUseResponse(input: input), style: .meetingSummary, userNotes: nil
        )
        #expect(notes.decisions == ["출시일을 6월로 확정"])
        #expect(notes.decisionDetails[0].rationale == nil)
    }

    @Test func foldsUnknownPlaceholdersOutOfDecisionLines() throws {
        let input = """
        {
          "title": "메모",
          "summaryMarkdown": "요약",
          "decisions": [{"decision": "보류", "rationale": "미상", "decidedBy": "미상"}],
          "actionItems": []
        }
        """
        let notes = try ClaudeSummarizer.parseNotes(
            from: toolUseResponse(input: input), style: .meetingSummary, userNotes: nil
        )
        // The schema demands an explicit "미상" so the field is never dropped,
        // but it must not reach the rendered line.
        #expect(notes.decisions == ["보류"])
    }

    @Test func composedSummaryOmitsEmptySections() {
        let markdown = MeetingNotes.composeSummaryMarkdown(
            overview: "요약 본문", topics: [], openQuestions: [])
        #expect(markdown == "요약 본문")

        let noRange = MeetingNotes.composeSummaryMarkdown(
            overview: "",
            topics: [MeetingNotes.Topic(title: "가격", keyPoints: ["19달러"])],
            openQuestions: [])
        #expect(noRange == "## 주제별 상세\n\n**가격**\n- 19달러")
    }

    @Test func surfacesEnhancedNotesOnlyForEnhancedStyleWithUserNotes() throws {
        let input = """
        {
          "title": "메모",
          "summaryMarkdown": "요약",
          "decisions": [],
          "actionItems": [],
          "enhancedNotesMarkdown": "정리된 노트"
        }
        """
        let withNotes = try ClaudeSummarizer.parseNotes(
            from: toolUseResponse(input: input), style: .enhancedNotes, userNotes: "rough"
        )
        #expect(withNotes.enhancedNotesMarkdown == "정리된 노트")

        // Same payload, but no user notes to enhance → drop it.
        let withoutNotes = try ClaudeSummarizer.parseNotes(
            from: toolUseResponse(input: input), style: .enhancedNotes, userNotes: nil
        )
        #expect(withoutNotes.enhancedNotesMarkdown == nil)

        // Wrong style → drop it even if the model returned it.
        let wrongStyle = try ClaudeSummarizer.parseNotes(
            from: toolUseResponse(input: input), style: .actionItems, userNotes: "rough"
        )
        #expect(wrongStyle.enhancedNotesMarkdown == nil)
    }

    @Test func throwsWhenNoToolUseBlock() {
        let json = """
        {"content": [{"type": "text", "text": "I could not produce notes."}], "stop_reason": "end_turn"}
        """
        #expect(throws: ClaudeSummarizerError.self) {
            try ClaudeSummarizer.parseNotes(from: Data(json.utf8), style: .meetingSummary, userNotes: nil)
        }
    }

    @Test func extractsApiErrorMessage() {
        let json = #"{"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}"#
        let message = ClaudeSummarizer.apiErrorMessage(from: Data(json.utf8))
        #expect(message == "invalid x-api-key")
    }

    @Test func requestBodyForcesTheStructuredTool() throws {
        let transcript = AttributedTranscript(
            turns: [
                SpeakerTurn(speakerKey: "owner", text: "시작합시다", start: 0, end: 1, channel: .microphone),
                SpeakerTurn(speakerKey: "S1", text: "네", start: 1, end: 2, channel: .systemAudio),
            ],
            speakerNames: ["owner": "민성"]
        )
        let body = ClaudeSummarizer.requestBody(
            model: "claude-sonnet-5",
            maxTokens: 16000,
            transcript: transcript,
            userNotes: nil,
            style: .meetingSummary
        )

        #expect(body["model"] as? String == "claude-sonnet-5")
        #expect(body["max_tokens"] as? Int == 16000)
        let toolChoice = body["tool_choice"] as? [String: Any]
        #expect(toolChoice?["type"] as? String == "tool")
        #expect(toolChoice?["name"] as? String == "record_meeting_notes")

        let tools = body["tools"] as? [[String: Any]]
        #expect(tools?.first?["name"] as? String == "record_meeting_notes")
        // The detail-bearing fields must all be required, or the model drops them.
        let schema = tools?.first?["input_schema"] as? [String: Any]
        let required = Set((schema?["required"] as? [String]) ?? [])
        #expect(required.isSuperset(of: ["title", "tldr", "sections", "decisions",
                                         "actionItems", "openQuestions"]))
        let properties = schema?["properties"] as? [String: Any]
        #expect(properties?["sections"] != nil)
        #expect(properties?["openQuestions"] != nil)
        // The forced tool must be encodable to JSON as-is.
        #expect(JSONSerialization.isValidJSONObject(body))
    }

    /// The newest models refuse a forced tool call. They get the shape of the
    /// notes as the shape of their answer.
    @Test func newestModelsAnswerInTheShapeOfTheNotes() throws {
        let transcript = AttributedTranscript(turns: [
            SpeakerTurn(speakerKey: "owner", text: "시작합시다", start: 0, end: 1, channel: .microphone),
        ], speakerNames: ["owner": "지우"])
        let body = ClaudeSummarizer.requestBody(model: "claude-sonnet-5-6", maxTokens: 16000, transcript: transcript,
                                                userNotes: nil, style: .meetingSummary)
        #expect(body["tools"] == nil && body["tool_choice"] == nil)
        let output = try #require(body["output_config"] as? [String: Any])
        let format = try #require(output["format"] as? [String: Any])
        #expect(format["type"] as? String == "json_schema")
        let schema = try #require(format["schema"] as? [String: Any])
        #expect(Set(schema["required"] as? [String] ?? []).isSuperset(of: ["title", "tldr", "sections", "decisions", "actionItems"]))
        #expect(JSONSerialization.isValidJSONObject(body))
        #expect((body["system"] as? String)?.contains("record_meeting_notes") == false)
        // "Omit it" in the text and "required" in the schema: 10 of 71 answers
        // broke off right there, none of 72 since both allow null.
        let items = (schema["properties"] as? [String: Any])?["actionItems"] as? [String: Any]
        let fields = try #require((items?["items"] as? [String: Any])?["properties"] as? [String: [String: Any]])
        for field in ["due", "assigneeName"] { #expect(fields[field]?["type"] as? [String] == ["string", "null"]) }
        #expect((body["system"] as? String)?.contains("omit") == false)
        // Asked for a name, it found one in the talk, and `ActionEvidence` took
        // the task away from a "Speaker 3" it had never heard called that.
        #expect((fields["assigneeName"]?["description"] as? String)?.contains("label in front of their lines") == true)

        let answer = #"{"title":"봄 팝업","tldr":"성수에서 열어요.","sections":[],"decisions":[],"actionItems":[],"openQuestions":[]}"#
        let reply = try JSONSerialization.data(withJSONObject: ["content": [["type": "text", "text": answer]],
                                                                "stop_reason": "end_turn"] as [String: Any])
        let notes = try ClaudeSummarizer.parseNotes(from: reply, style: .meetingSummary, userNotes: nil)
        #expect(notes.title == "봄 팝업")
        #expect(notes.summaryMarkdown.contains("성수에서 열어요."))
    }

    /// Knows only the older model, like an organization without the newest one.
    private final class OlderModelOnly: URLProtocol {
        nonisolated(unsafe) static var asked: [[String: Any]] = []
        override class func canInit(with request: URLRequest) -> Bool { true }
        override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
        override func stopLoading() {}
        override func startLoading() {
            var data = request.httpBody ?? Data()
            if let stream = request.httpBodyStream {
                stream.open()
                var buffer = [UInt8](repeating: 0, count: 65_536)
                while case let count = stream.read(&buffer, maxLength: buffer.count), count > 0 { data.append(contentsOf: buffer[..<count]) }
                stream.close()
            }
            let body = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
            Self.asked.append(body)
            let isKnown = body["model"] as? String == "claude-sonnet-5"
            let notes = #"{"title":"봄 팝업","tldr":"성수에서 열어요.","sections":[],"decisions":[],"actionItems":[],"openQuestions":[]}"#
            let reply = isKnown
                ? #"{"content":[{"type":"tool_use","id":"t","name":"record_meeting_notes","input":\#(notes)}],"stop_reason":"tool_use"}"#
                : #"{"error":{"type":"not_found_error","message":"model"}}"#
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: isKnown ? 200 : 404,
                                                                  httpVersion: nil, headerFields: nil)!,
                                cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(reply.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
    }

    @Test func withoutAccessToTheNewestModelTheOlderOneWrites() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [OlderModelOnly.self]
        let transcript = AttributedTranscript(turns: [
            SpeakerTurn(speakerKey: "owner", text: "성수에서 열죠", start: 0, end: 1, channel: .microphone),
        ], speakerNames: ["owner": "지우"])
        let notes = try await ClaudeSummarizer(apiKey: "test", endpoint: ArcaCloud.anthropicDirectURL,
                                               urlSession: URLSession(configuration: configuration))
            .summarize(transcript, userNotes: nil, style: .meetingSummary)
        #expect(notes.title == "봄 팝업")
        #expect(OlderModelOnly.asked.map { $0["model"] as? String } == ["claude-sonnet-5-6", "claude-sonnet-5"])
        // Only the older one can be made to call the tool.
        #expect(OlderModelOnly.asked.map { $0["tool_choice"] == nil } == [true, false])
    }

    @Test func promptDemandsSpecificsRatherThanConciseness() {
        let system = ClaudeSummarizer.systemPrompt(style: .meetingSummary)
        // "concise" is what produced one-paragraph summaries of 100-minute meetings.
        #expect(!system.lowercased().contains("concise"))
        // The field guide has to name every field the schema requires, or the
        // model fills the easy ones and leaves the rest empty.
        #expect(system.contains("tldr"))
        #expect(system.contains("sections"))
        #expect(system.contains("decisions"))
        #expect(system.contains("actionItems"))
        #expect(system.contains("openQuestions"))
        // Detail is the point of the task: numbers and names must survive.
        #expect(system.contains("numbers"))

        let transcript = AttributedTranscript(turns: [
            SpeakerTurn(speakerKey: "owner", text: "안녕", start: 0, end: 1, channel: .microphone),
        ], speakerNames: ["owner": "민성"])
        let user = ClaudeSummarizer.userPrompt(
            transcript: transcript, userNotes: nil, style: .meetingSummary)
        #expect(!user.lowercased().contains("concise"))
        // The anchor date is what turns "다음 주 금요일까지" into a real due date.
        #expect(user.contains("Today's date:"))
    }

    @Test func formatTranscriptStampsAndLabelsEveryTurn() {
        let transcript = AttributedTranscript(
            turns: [
                SpeakerTurn(speakerKey: "systemAudio:S2", text: "반가워요",
                            start: 3_671, end: 3_675, channel: .systemAudio),
                SpeakerTurn(speakerKey: "owner", text: "안녕", start: 0, end: 1, channel: .microphone),
                SpeakerTurn(speakerKey: "systemAudio:S1", text: "네",
                            start: 65, end: 66, channel: .systemAudio),
            ],
            speakerNames: ["owner": "민성"]
        )
        let text = ClaudeSummarizer.formatTranscript(transcript)
        // Time-ordered, zero-padded, and diarized remote voices stay distinct.
        #expect(text == """
        [00:00:00] 민성: 안녕
        [00:01:05] Other(S1): 네
        [01:01:11] Other(S2): 반가워요
        """)
    }

    @Test func formatTranscriptTreatsBareKeysAsResolvedNames() {
        // Stored segments carry the resolved speaker name in `speakerKey`.
        let transcript = AttributedTranscript(turns: [
            SpeakerTurn(speakerKey: "민성", text: "시작합시다", start: 0, end: 1, channel: .microphone),
            SpeakerTurn(speakerKey: "Other", text: "네", start: 2, end: 3, channel: .systemAudio),
        ])
        #expect(ClaudeSummarizer.formatTranscript(transcript) == """
        [00:00:00] 민성: 시작합시다
        [00:00:02] Other: 네
        """)
    }

    @Test func parsesIsoAndDateOnlyDueDates() {
        #expect(ClaudeSummarizer.parseDate("2026-07-10") != nil)
        #expect(ClaudeSummarizer.parseDate("2026-07-10T09:00:00Z") != nil)
        #expect(ClaudeSummarizer.parseDate("") == nil)
        #expect(ClaudeSummarizer.parseDate(nil) == nil)
        #expect(ClaudeSummarizer.parseDate("someday") == nil)
    }

    @Test func composesStructuredReportIntoSummaryMarkdown() throws {
        let input = """
        {
          "title": "미국 진출 전략: D2C 우선 결정",
          "tldr": "커피 브랜드의 미국 진출 방향을 정리한 회의. D2C 우선으로 결정했다.",
          "sections": [
            {"heading": "미국 D2C 진출 채널", "bullets": ["민성: 아마존보다 자사몰 우선 — 마진 35% 확보 가능", "월 5천 달러 광고 예산으로 시작"]},
            {"heading": "OEM 일정", "bullets": ["원액 9월 초 완제 예정"]}
          ],
          "decisions": ["미국 시장 우선 진출 — 국내 협상이 막혀 있어서"],
          "actionItems": [{"text": "자사몰 런칭 견적 3곳 비교해 공유", "assigneeName": "민성", "due": "2026-09-01"}],
          "openQuestions": ["물류(3PL) 파트너는 누구로 할지"]
        }
        """
        let notes = try ClaudeSummarizer.parseNotes(
            from: toolUseResponse(input: input), style: .meetingSummary, userNotes: nil
        )

        #expect(notes.summaryMarkdown.hasPrefix("커피 브랜드의"))
        #expect(notes.summaryMarkdown.contains("**미국 D2C 진출 채널**\n- 민성: 아마존보다 자사몰 우선 — 마진 35% 확보 가능"))
        #expect(notes.summaryMarkdown.contains("**미해결 질문**\n- 물류(3PL) 파트너는 누구로 할지"))
        #expect(notes.decisions == ["미국 시장 우선 진출 — 국내 협상이 막혀 있어서"])
        #expect(notes.actionItems.first?.due != nil)
    }

    @Test func composerFallsBackToLegacySummaryAndLabelsEnglishOpenQuestions() {
        // A model that ignored the section structure still yields a summary.
        let legacy = ClaudeSummarizer.composeSummaryMarkdown(
            tldr: nil, sections: [], openQuestions: [], legacySummary: "  plain summary \n")
        #expect(legacy == "plain summary")

        let english = ClaudeSummarizer.composeSummaryMarkdown(
            tldr: "A quick sync.", sections: [], openQuestions: ["Who owns logistics?"],
            legacySummary: nil)
        #expect(english.contains("**Open questions**"))
        #expect(!english.contains("미해결"))
    }

    @Test func userPromptAnchorsTodayAndDuration() {
        let transcript = AttributedTranscript(
            turns: [SpeakerTurn(speakerKey: "owner", text: "시작", start: 0, end: 3_780, channel: .microphone)],
            speakerNames: [:]
        )
        let today = ClaudeSummarizer.parseDate("2026-08-26")!
        let prompt = ClaudeSummarizer.userPrompt(
            transcript: transcript, userNotes: nil, style: .meetingSummary, today: today)
        #expect(prompt.contains("Today's date: 2026-08-26"))
        #expect(prompt.contains("about 63 minutes"))
    }

    /// Recordings that waited for their notes had every deadline counted from
    /// the day they were written.
    @MainActor @Test func deadlinesCountFromTheDayOfTheRecording() throws {
        let day = try #require(ClaudeSummarizer.parseDate("2026-12-22"))
        let transcript = AttributedTranscript(
            turns: [SpeakerTurn(speakerKey: "owner", text: "금요일까지 보낼게요", start: 0, end: 3, channel: .microphone)],
            recordedAt: day.addingTimeInterval(12 * 3_600))
        let prompt = ClaudeSummarizer.userPrompt(transcript: transcript, userNotes: nil, style: .meetingSummary)
        #expect(prompt.contains("Today's date: 2026-12-22 (Tuesday)"))
        #expect(prompt.contains("2026-12-25 Fri"))
        let record = RecordingSession(title: "Fictional", source: .voiceMemo, createdAt: day)
        #expect(SessionResummarizer.transcript(from: record).recordedAt == day)
    }

    /// "수요일까지" said on a Wednesday must resolve against a real calendar.
    @Test func userPromptCarriesACalendarForRelativeDeadlines() {
        let wednesday = Calendar(identifier: .gregorian)
            .date(from: DateComponents(year: 2026, month: 9, day: 30, hour: 12))!
        let dates = ClaudeSummarizer.upcomingDates(from: wednesday)
        #expect(dates.hasPrefix("2026-09-30 Wed, 2026-10-01 Thu, 2026-10-02 Fri"))
        #expect(dates.contains("2026-10-07 Wed"))
        #expect(dates.split(separator: ",").count == 21)
        let transcript = AttributedTranscript(
            turns: [SpeakerTurn(speakerKey: "owner", text: "시작", start: 0, end: 60, channel: .microphone)])
        #expect(ClaudeSummarizer.userPrompt(transcript: transcript, userNotes: nil, style: .meetingSummary,
                                            today: wednesday).contains(dates))
    }

    @Test func toolSchemaRequiresTheStructuredReportFields() {
        let tool = ClaudeSummarizer.toolDefinition(style: .meetingSummary)
        let schema = tool["input_schema"] as? [String: Any]
        let required = schema?["required"] as? [String] ?? []
        for field in ["title", "tldr", "sections", "decisions", "actionItems", "openQuestions"] {
            #expect(required.contains(field))
        }
        #expect(JSONSerialization.isValidJSONObject(tool))
    }
}

@Suite struct SummaryHardeningTests {
    private func transcript(_ text: String) -> AttributedTranscript {
        AttributedTranscript(turns: [SpeakerTurn(speakerKey: "Me", text: text, start: 0, end: 5, channel: .microphone)])
    }

    @Test func outputLanguageFollowsTheMeeting() {
        #expect(ClaudeSummarizer.outputLanguage(for: transcript("Min, can you send the pricing deck by Thursday?")) == "English")
        #expect(ClaudeSummarizer.outputLanguage(for: transcript("네, 금요일까지 TestFlight 빌드랑 IR 덱 Slack에 올릴게요.")) == "Korean")
        #expect(ClaudeSummarizer.outputLanguage(for: transcript("그럼 API documentation이랑 onboarding flow 먼저 review할게요")) == "Korean")
    }

    /// The exact shape a broken tool call came back in during testing.
    @Test func leakedToolMarkupIsDetectedAndCut() throws {
        let broken: [String: Any] = [
            "title": "투자자 자료 준비",
            "tldr": "짧게 점검했다.</tldr>\n<parameter name=\"sections\">[{\"heading\":\"x\"}]",
            "sections": [],
        ]
        #expect(ClaudeSummarizer.containsToolMarkup(broken))
        let clean = ClaudeSummarizer.strippingToolMarkup(broken) as! [String: Any]
        #expect(clean["tldr"] as? String == "짧게 점검했다.")
        #expect(!ClaudeSummarizer.containsToolMarkup(clean))
        #expect(!ClaudeSummarizer.containsToolMarkup(["title": "a < b", "tldr": "fine"]))
    }
}
