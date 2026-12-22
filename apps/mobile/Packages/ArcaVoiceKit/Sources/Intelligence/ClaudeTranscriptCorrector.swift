import Foundation
import ArcaVoiceCore
import Transcribe

/// Spelling pass over a cloud transcript, ported from bench/asr/correct.py.
///
/// No engine writes English terms and names in Latin letters reliably on
/// Korean meetings (5–18% of English terms, 26–45% of names). Haiku 5.5 with
/// the memory glossary took names from 39% to 63% for about $0.06 an hour
/// (RESULTS-v2.md). Segments go out in batches with the meeting's opening as
/// context; each corrected line still has to pass `CorrectionGuard`.
public struct ClaudeTranscriptCorrector: TranscriptCorrector {
    public static let defaultModel = "claude-haiku-5-5"
    static let toolName = "corrected_segments"
    /// About four minutes of Scribe segments. The bench used 40; doubled so
    /// an hour costs ~12 calls of the shared ARCA Cloud chat budget, not ~25.
    static let batchSize = 80
    static let maxConcurrentBatches = 3

    private let apiKey: String
    private let model: String
    private let endpoint: URL
    private let urlSession: URLSession

    public init(apiKey: String,
                model: String = ClaudeTranscriptCorrector.defaultModel,
                endpoint: URL = ArcaCloud.anthropicMessagesURL,
                urlSession: URLSession = .shared) {
        self.apiKey = apiKey
        self.model = model
        self.endpoint = endpoint
        self.urlSession = urlSession
    }

    public func correct(_ transcript: Transcript, hints: TranscriptHints) async throws -> Transcript {
        let texts = transcript.segments.map(\.text)
        let opening = String(texts.joined(separator: " ").prefix(1500))
        let glossary = Array(Set(hints.vocabulary + hints.keyterms)).sorted().joined(separator: ", ")
        let batches = stride(from: 0, to: texts.count, by: Self.batchSize).map {
            $0..<min($0 + Self.batchSize, texts.count)
        }

        var replies: [Int: String] = [:]
        for groupStart in stride(from: 0, to: batches.count, by: Self.maxConcurrentBatches) {
            let group = batches[groupStart..<min(groupStart + Self.maxConcurrentBatches, batches.count)]
            try await withThrowingTaskGroup(of: [Int: String].self) { tasks in
                for range in group {
                    tasks.addTask {
                        let previous = texts[max(0, range.lowerBound - 5)..<range.lowerBound].joined(separator: " ")
                        let prompt = Self.userPrompt(glossary: glossary, opening: opening, previous: previous,
                                                     segments: range.map { ($0, transcript.segments[$0]) })
                        return try await send(prompt)
                    }
                }
                for try await reply in tasks {
                    replies.merge(reply) { $1 }
                    TranscriptionProgress.alive()
                }
            }
        }

        var corrected = transcript
        for index in corrected.segments.indices {
            let new = (replies[index] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            let old = corrected.segments[index].text
            if !new.isEmpty, new != old, CorrectionGuard.accepts(original: old, corrected: new) {
                corrected.segments[index].text = new
            }
        }
        return corrected
    }

    private func send(_ prompt: String) async throws -> [Int: String] {
        let body: [String: Any] = [
            "model": model,
            "max_tokens": 16000,
            "system": Self.systemPrompt,
            "messages": [["role": "user", "content": prompt + "\n\n\(Self.toolName) 도구로 답하라."]],
            "tools": [Self.toolDefinition],
            // The 5.5 models reject a forced tool_choice; strict schema plus
            // the instruction above gets the call (bench/asr/llm.py).
            "tool_choice": ["type": "auto"],
            "output_config": ["effort": "medium"],
        ]
        let httpBody = try JSONSerialization.data(withJSONObject: body)
        var request = URLRequest(url: endpoint)
        request.httpMethod = "POST"
        request.timeoutInterval = 120
        request.setValue(apiKey, forHTTPHeaderField: "x-api-key")
        request.setValue("2023-06-01", forHTTPHeaderField: "anthropic-version")
        request.setValue("application/json", forHTTPHeaderField: "content-type")

        let data = try await withTransientRetry {
            try await ClaudeSummarizer.send(request, body: httpBody, session: urlSession)
        }
        AIUsageLog.recordResponse(provider: "anthropic", model: model, source: "correct", data: data)
        return try Self.decode(data)
    }

    static func decode(_ data: Data) throws -> [Int: String] {
        struct Reply: Decodable {
            struct Segment: Decodable { var id: Int; var text: String }
            var segments: [Segment]
        }
        guard let input = try ClaudeSummarizer.toolUseInput(from: data) else {
            throw ClaudeSummarizerError.invalidResponse
        }
        let reply = try JSONDecoder().decode(Reply.self, from: JSONSerialization.data(withJSONObject: input))
        return Dictionary(reply.segments.map { ($0.id, $0.text) }, uniquingKeysWith: { first, _ in first })
    }

    // MARK: - Prompt (bench/asr/correct.py, verbatim)

    static func userPrompt(glossary: String, opening: String, previous: String,
                           segments: [(Int, Transcript.Segment)]) -> String {
        let lines = segments.map { id, segment -> String in
            var object: [String: Any] = ["id": id, "text": segment.text]
            if let speaker = segment.speakerLabel { object["spk"] = speaker }
            let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
            return String(decoding: data, as: UTF8.self)
        }
        return """
        용어집(사용자 메모리의 사람·조직·제품): \(glossary)

        회의 앞부분(맥락 참고용, 교정 대상 아님):
        \(opening)

        바로 앞 문맥(교정 대상 아님): \(previous)

        교정할 세그먼트(\(segments.count)개, JSON Lines):
        \(lines.joined(separator: "\n"))
        """
    }

    static let systemPrompt = """
    너는 회의 음성인식 결과를 교정하는 도구다. 사람이 읽을 회의록의 원문이 되므로 '들린 말'을 바꾸지 않는 것이 최우선이다.
    규칙
    1. 의미·어순·문장 구조를 그대로 둔다. 다듬기·요약·윤문 금지. 말 고침, 반복, 맞장구(네, 맞죠)도 그대로 둔다.
    2. 영어로 발음했을 단어가 한글 음차나 엉뚱한 한국어로 적혀 있으면 영어 철자로 고친다. 예: 하네스→harness, 레포→repo, 휴먼 루브→human loop.
       사람·회사·제품·서비스·앱 이름은 한글로 적혀 있어도 원래 로마자 이름으로 쓴다(유튜브→YouTube, 테슬라→Tesla, 노션→Notion). 용어집에 있으면 그 철자를 따른다.
       일반 명사로 굳은 외래어(컴퓨터, 프로젝트, 세션, 데모 등)는 그대로 둔다.
       한 회의에 한국어·영어·일본어·중국어가 섞일 수 있다. 각 발화는 말한 언어의 원래 문자로 둔다: 일본어는 가나·한자, 중국어는 한자(간체가 기본, 원문이 번체면 번체), 영어는 영어 철자.
       다른 언어로 옮겨 적힌 것(번역)은 고치지 않는다(원래 말을 모르므로). 한글로 음차된 일본어·중국어 문장이 분명하면 원래 문자로 되돌린다(예: 아리가토 고자이마스→ありがとうございます).
    3. 발음이 비슷한 다른 말로 잘못 적혀 문맥상 말이 안 되는 곳만 고친다. 확신이 없으면 원문 그대로.
    4. 숫자의 값은 바꾸지 않는다. 수량·퍼센트는 아라비아 숫자로 써도 된다(이십 퍼센트→20%).
    5. 원문에 없는 말을 덧붙이지 않는다. 세그먼트 수·순서·id를 그대로 유지하고 각 id의 text만 돌려준다.
    출력: {"segments":[{"id":정수,"text":"교정된 텍스트"}, ...]} JSON만.
    """

    static var toolDefinition: [String: Any] { [
        "name": toolName,
        "description": "교정된 세그먼트",
        "strict": true,
        "input_schema": [
            "type": "object",
            "additionalProperties": false,
            "required": ["segments"],
            "properties": [
                "segments": [
                    "type": "array",
                    "items": [
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["id", "text"],
                        "properties": ["id": ["type": "integer"], "text": ["type": "string"]],
                    ],
                ],
            ],
        ],
    ] }
}
