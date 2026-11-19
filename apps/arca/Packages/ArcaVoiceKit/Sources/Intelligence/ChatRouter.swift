import Foundation
import ArcaVoiceCore
import Store

/// The quick first look at every chat message: answer it inline, or hand it
/// to a task that runs beside the conversation. One short forced-tool call on
/// the fast model, so the ack ("바로 할게요!") lands in about a second and the
/// chat is free for the next message. Same ArcaCloud endpoint as every other
/// call — no new paid route.
public struct ChatRouter: Sendable {
    public static let model = "claude-haiku-4-5-20251001"

    public enum Decision: Equatable, Sendable {
        case answer
        /// `attachTo` = index into the running tasks this message adds to.
        case task(title: String, kind: TaskActionKind, ack: String, attachTo: Int?)
    }

    /// Sends the request body, returns the raw response — injectable for tests.
    public typealias Transport = @Sendable (_ body: [String: Any]) async throws -> Data

    private let transport: Transport

    public init(transport: @escaping Transport) {
        self.transport = transport
    }

    public init(apiKey: String) {
        let endpoint = ArcaCloud.anthropicMessagesURL
        self.transport = { body in
            var request = URLRequest(url: endpoint)
            request.httpMethod = "POST"
            request.timeoutInterval = 20
            request.setValue(apiKey, forHTTPHeaderField: "x-api-key")
            request.setValue("2023-06-01", forHTTPHeaderField: "anthropic-version")
            request.setValue("application/json", forHTTPHeaderField: "content-type")
            let payload = try JSONSerialization.data(withJSONObject: body)
            let (data, response): (Data, URLResponse)
            if let protected = try await ArcaCloudProofTransport.uploadMessage(request, body: payload) {
                (data, response) = protected
            } else {
                (data, response) = try await uploadBody(URLSession.shared, for: request, body: payload)
            }
            guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                throw AutonomyClassifier.ClassifierError.api((response as? HTTPURLResponse)?.statusCode ?? 0,
                                                             String(decoding: data.prefix(200), as: UTF8.self))
            }
            return data
        }
    }

    /// `running` are the titles of tasks in flight, oldest first.
    /// `editsNote`: this chat can change the open meeting's note itself, so a
    /// correction to it is answered in the chat rather than started as a task.
    /// Sends a raw request body over this router's transport — for other
    /// one-shot calls on the same endpoint (`ChatTopicNamer`).
    public func send(_ body: [String: Any]) async throws -> Data {
        try await transport(body)
    }

    public func route(_ message: String, running: [String], editsNote: Bool = false) async throws -> Decision {
        let tool: [String: Any] = [
            "name": "route",
            "description": "Decide how ARCA handles this chat message.",
            "input_schema": [
                "type": "object",
                "properties": [
                    "mode": ["type": "string", "enum": ["answer", "task"],
                             "description": "answer = a question or chat ARCA can reply to right now in the conversation. task = the user wants something DONE (send/write/look up/organize) that takes more than a quick reply."],
                    "title": ["type": "string", "description": "task only: short card title in the user's language, under 30 chars, e.g. 'PRAX 합격 회신 메일'."],
                    "actionKind": ["type": "string", "enum": ["research", "draft", "send", "broad"],
                                   "description": "task only: research=look up; draft=write but not send; send=mail/message/payment/form to someone; broad=multi-step."],
                    "ack": ["type": "string", "description": "task only: one warm, short acknowledgement in the user's language, e.g. '바로 할게요!'"],
                    "attachTo": ["type": "integer", "description": "task only: if the message adds to a running task (\"그것도 같이\", \"…도\"), its index in the running list. Omit otherwise."],
                ],
                "required": ["mode"],
            ] as [String: Any],
        ]
        let list = running.enumerated().map { "\($0.offset): \($0.element)" }.joined(separator: "\n")
        var text = "Running tasks:\n\(list.isEmpty ? "(none)" : list)\n\nMessage:\n\(message.prefix(1500))"
        if editsNote {
            text = "This chat is about one meeting and can edit the note of that meeting itself. A correction "
                + "or a change to that note (\"it is X, not Y\") is mode=answer.\n\n" + text
        }
        let body: [String: Any] = [
            "model": Self.model, "max_tokens": 200,
            "tools": [tool], "tool_choice": ["type": "tool", "name": "route"],
            "messages": [["role": "user", "content": text]],
        ]
        return Self.parse(try await transport(body), runningCount: running.count)
    }

    static func parse(_ data: Data, runningCount: Int) -> Decision {
        guard let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let content = json["content"] as? [[String: Any]],
              let input = content.first(where: { $0["type"] as? String == "tool_use" })?["input"] as? [String: Any],
              input["mode"] as? String == "task",
              let title = (input["title"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
              !title.isEmpty else { return .answer }
        let kind = TaskActionKind(rawValue: input["actionKind"] as? String ?? "") ?? .broad
        let attach = (input["attachTo"] as? Int).flatMap { (0..<runningCount).contains($0) ? $0 : nil }
        let ack = (input["ack"] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? L("바로 할게요!", "On it!")
        return .task(title: String(title.prefix(40)), kind: kind == .manual ? .broad : kind,
                     ack: ack, attachTo: attach)
    }
}
