import Foundation
import ArcaVoiceCore

/// One short forced-tool call on the fast model that names a fresh chat and,
/// when the cheap matcher was unsure, picks among the user's projects. Same
/// ArcaCloud endpoint and model as `ChatRouter` — no new paid route. Every
/// caller falls back to `ChatTitleMaker` / `ChatTopicMatcher` when this fails
/// or there is no key, so the sidebar never waits on the network.
public struct ChatTopicNamer: Sendable {
    public static let model = ChatRouter.model

    public struct Result: Equatable, Sendable {
        public var title: String
        /// Index into the `projects` passed in, or nil for "new".
        public var projectIndex: Int?
        public var newProjectName: String?
    }

    public typealias Transport = ChatRouter.Transport
    private let transport: Transport

    public init(transport: @escaping Transport) {
        self.transport = transport
    }

    public init(apiKey: String) {
        let router = ChatRouter(apiKey: apiKey)
        self.transport = { body in try await router.send(body) }
    }

    public func name(conversation: String, projects: [String]) async throws -> Result? {
        let tool: [String: Any] = [
            "name": "file_chat",
            "description": "Title a chat and say which project it belongs to.",
            "input_schema": [
                "type": "object",
                "properties": [
                    "title": ["type": "string", "description": "Concrete, task-like title in the SAME language the user wrote in, under 24 characters, no quotes or emoji. e.g. '제주항공 무료취소 문의', 'Q3 investor update'."],
                    "project": ["type": "integer", "description": "Index of the existing project this chat clearly belongs to. Omit if none fits."],
                    "newProject": ["type": "string", "description": "If no project fits: a short topic name (1-3 words, user's language) a related future chat could share."],
                ],
                "required": ["title"],
            ] as [String: Any],
        ]
        let list = projects.enumerated().map { "\($0.offset): \($0.element)" }.joined(separator: "\n")
        let text = "Projects:\n\(list.isEmpty ? "(none)" : list)\n\nChat:\n\(conversation.prefix(1500))"
        let body: [String: Any] = [
            "model": Self.model, "max_tokens": 120,
            "tools": [tool], "tool_choice": ["type": "tool", "name": "file_chat"],
            "messages": [["role": "user", "content": text]],
        ]
        return Self.parse(try await transport(body), projectCount: projects.count)
    }

    static func parse(_ data: Data, projectCount: Int) -> Result? {
        guard let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let content = json["content"] as? [[String: Any]],
              let input = content.first(where: { $0["type"] as? String == "tool_use" })?["input"] as? [String: Any],
              let raw = input["title"] as? String else { return nil }
        let title = ChatProjectsState.cleanName(raw.trimmingCharacters(in: CharacterSet(charactersIn: "\"'«»“”")))
        guard !title.isEmpty else { return nil }
        let index = (input["project"] as? Int).flatMap { (0..<projectCount).contains($0) ? $0 : nil }
        let fresh = (input["newProject"] as? String).map(ChatProjectsState.cleanName).flatMap { $0.isEmpty ? nil : $0 }
        return Result(title: CompanionHomeLogic.clipped(title, maxCharacters: ChatTitleMaker.maxCharacters),
                      projectIndex: index, newProjectName: index == nil ? fresh : nil)
    }
}
