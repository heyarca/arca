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
///
/// Only the lines that change come back. Writing all of them again took most
/// of the wait for the notes, 104 of 309 seconds for half an hour of talk, and
/// found no more: on 13 synthetic Korean and mixed recordings the error went
/// from 6.9 to 6.8 % (mixed) and from 1.4 to 1.6 % (Korean), 1.5 % uncorrected.
public struct ClaudeTranscriptCorrector: TranscriptCorrector {
    public static let defaultModel = "claude-haiku-5-5"
    /// A dense five-minute part has about 110 segments: two calls.
    static let batchSize = 80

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

    public func correct(_ segments: [Transcript.Segment], context: CorrectionContext,
                        hints: TranscriptHints) async throws -> [Transcript.Segment] {
        let glossary = Array(Set(hints.vocabulary + hints.keyterms)).sorted().joined(separator: ", ")
        let replies = try await withThrowingTaskGroup(of: [Int: String].self) { group in
            for range in Self.batches(segments.count) {
                group.addTask {
                    let before = segments[max(0, range.lowerBound - 5)..<range.lowerBound].map(\.text)
                    let prompt = Self.userPrompt(
                        glossary: glossary, opening: context.opening,
                        previous: before.isEmpty ? context.previous : before.joined(separator: " "),
                        segments: range.map { ($0, segments[$0]) })
                    return try await send(prompt)
                }
            }
            var replies: [Int: String] = [:]
            for try await reply in group {
                replies.merge(reply) { $1 }
                TranscriptionProgress.alive()
            }
            return replies
        }
        return segments.indices.map { index in
            var segment = segments[index]
            let new = (replies[index] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if !new.isEmpty, CorrectionGuard.accepts(original: segment.text, corrected: new) { segment.text = new }
            return segment
        }
    }

    /// As few batches as fit, all about the same length: they are asked at
    /// once, and the longest one is what everybody waits for.
    static func batches(_ count: Int) -> [Range<Int>] {
        let parts = (count + batchSize - 1) / batchSize
        return (0..<parts).map { count * $0 / parts..<count * ($0 + 1) / parts }
    }

    private func send(_ prompt: String) async throws -> [Int: String] {
        let body: [String: Any] = [
            "model": model,
            "max_tokens": 16000,
            "system": Self.systemPrompt,
            "messages": [["role": "user", "content": prompt]],
            // The 5.5 models reject a forced tool call; a schema for the
            // answer does the same job.
            "output_config": ["effort": "medium",
                              "format": ["type": "json_schema", "schema": Self.schema]] as [String: Any],
        ]
        let httpBody = try JSONSerialization.data(withJSONObject: body, options: .sortedKeys)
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
        struct Message: Decodable {
            struct Block: Decodable { var type: String; var text: String? }
            var content: [Block]
            var stop_reason: String?
        }
        struct Reply: Decodable {
            struct Segment: Decodable { var id: Int; var text: String }
            var segments: [Segment]
        }
        let message = try JSONDecoder().decode(Message.self, from: data)
        guard message.stop_reason == "end_turn" else { throw ClaudeSummarizerError.invalidResponse }
        let text = message.content.compactMap { $0.type == "text" ? $0.text : nil }.joined()
        let reply = try JSONDecoder().decode(Reply.self, from: Data(text.utf8))
        return Dictionary(reply.segments.map { ($0.id, $0.text) }, uniquingKeysWith: { first, _ in first })
    }

    // MARK: - Prompt (bench/asr/correct.py, but only what changes is returned)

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
    5. 원문에 없는 말을 덧붙이지 않는다. 고칠 것이 있는 세그먼트만 id와 함께 전체 text로 돌려준다. 고칠 것이 없는 세그먼트는 답에 넣지 않는다. 하나도 없으면 빈 목록을 돌려준다.
    출력: {"segments":[{"id":정수,"text":"교정된 세그먼트 전체"}, ...]} JSON만.
    """

    static var schema: [String: Any] {
        let segment: [String: Any] = [
            "type": "object", "additionalProperties": false, "required": ["id", "text"],
            "properties": ["id": ["type": "integer"], "text": ["type": "string"]],
        ]
        return ["type": "object", "additionalProperties": false, "required": ["segments"],
                "properties": ["segments": ["type": "array", "items": segment] as [String: Any]]]
    }
}
