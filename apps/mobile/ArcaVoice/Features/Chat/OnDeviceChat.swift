#if os(iOS)
import Foundation
import FoundationModels

enum PhoneChatRoute: Equatable {
    case mac(String)
    case iPhone

    enum Model: Equatable {
        case cloud
        case onDevice
    }

    @MainActor
    static func model(allowsCloud: Bool, hasModelKey: () -> Bool,
                      enroll: () async -> Void) async -> Model {
        guard allowsCloud else { return .onDevice }
        if !hasModelKey() { await enroll() }
        return hasModelKey() ? .cloud : .onDevice
    }

    static func canFallBack(after error: Error) -> Bool {
        let error = error as NSError
        guard error.domain == NSURLErrorDomain else { return false }
        switch URLError.Code(rawValue: error.code) {
        case .notConnectedToInternet, .networkConnectionLost, .cannotConnectToHost,
             .cannotFindHost, .dnsLookupFailed, .timedOut:
            return true
        default:
            return false
        }
    }

    static func usesMacThread(isShowingMac: Bool, hasImage: Bool) -> Bool {
        isShowingMac && !hasImage
    }

    static func shouldLookUpMac(isOnDeviceConversation: Bool, hasImage: Bool) -> Bool {
        !isOnDeviceConversation && !hasImage
    }

    init(connectedHost: String?, onlineHosts: [String]) {
        if let host = connectedHost, onlineHosts.contains(host) {
            self = .mac(host)
        } else {
            self = .iPhone
        }
    }
}

@MainActor
protocol OnDeviceChatModel {
    var availability: SystemLanguageModel.Availability { get }
    func stream(_ text: String, history: [OnDeviceChat.Turn], memory: String, update: (String) -> Void) async throws
}

@MainActor
final class OnDeviceChat {
    struct Turn {
        let isUser: Bool
        let text: String
    }

    private let model: any OnDeviceChatModel

    init(model: any OnDeviceChatModel = AppleOnDeviceChatModel()) {
        self.model = model
    }

    func unavailableMessage(korean: Bool) -> String? {
        switch model.availability {
        case .available:
            nil
        case .unavailable(.deviceNotEligible):
            korean ? "이 iPhone은 Apple Intelligence를 지원하지 않아요. Mac을 연결해 대화해 주세요."
                   : "This iPhone doesn’t support Apple Intelligence. Connect your Mac to chat."
        case .unavailable(.appleIntelligenceNotEnabled):
            korean ? "설정 > Apple Intelligence 및 Siri에서 Apple Intelligence를 켜 주세요."
                   : "Turn on Apple Intelligence in Settings > Apple Intelligence & Siri."
        case .unavailable(.modelNotReady):
            korean ? "Apple Intelligence를 내려받는 중이에요. 다운로드가 끝나면 다시 보내 주세요."
                   : "Apple Intelligence is still getting ready. Try again when the download finishes."
        case .unavailable:
            korean ? "Apple Intelligence를 쓸 수 없어요. Mac을 연결해 대화해 주세요."
                   : "Apple Intelligence is unavailable. Connect your Mac to chat."
        }
    }

    func stream(_ text: String, history: [Turn], memory: String = "", update: (String) -> Void) async throws {
        try await model.stream(text, history: history, memory: memory, update: update)
    }

    /// What the small on-device model gets to know about the user: the
    /// server brain's essentials first, then the newest local facts, clipped
    /// to fit its ~4K-token window next to the chat history and prompt.
    static func memoryBlock(facts: [String], brain: String, bytes: Int = 2_400) -> String {
        var lines: [String] = []
        let brainPart = clipped(brain.trimmingCharacters(in: .whitespacesAndNewlines), to: bytes / 2)
        if !brainPart.isEmpty { lines.append(brainPart) }
        lines += facts.prefix(40).map { "- " + $0 }
        return clipped(lines.joined(separator: "\n"), to: bytes)
    }

    static func clipped(_ text: String, to bytes: Int) -> String {
        guard text.utf8.count > bytes else { return text }
        return String(decoding: text.utf8.prefix(bytes), as: UTF8.self)
    }

    static func requiresMac(_ text: String) -> Bool {
        let english = /(?i)\b(?:commit|push|merge|deploy|build|install|execute|run|fix|refactor|edit|create|open|read|inspect|delete|move|update|implement|add|review)\b[^\n.!?]{0,80}(?:\b(?:code|tests?|files?|scripts?|commands?|repo(?:sitory)?|branch|project|app|build|terminal|changes|PR|pull request)\b|[\w-]+\.[\w-]+)/
        let command = /(?i)^\s*(?:(?:please|can you|could you)\s+)?(?:git\s+(?:commit|push|merge|rebase)\b|(?:run|execute|deploy|commit|push)\s+(?:the\b|it\b|this\b|\x60|npm\b|swift\b|python\b|cargo\b|make\b|xcodebuild\b))/
        let explanation = /(?i)^\s*(?:how (?:do|can|should|would) (?:i|we)|what (?:does|is|are)|(?:please )?(?:explain|show me how to)|어떻게.{0,40}(?:하나요|하죠|해요|하는지))/
        let korean = /(?:코드|파일|브랜치|테스트|스크립트|명령어|프로젝트|저장소|레포|앱).{0,40}(?:고쳐|수정|실행|추가|지워|삭제|열어|만들어|읽어|옮겨|빌드|배포|구현|설치|확인해)|(?:커밋|푸시|머지|실행|배포)\s*(?:해|해주세요|해줘|하자)/
        return !text.contains(explanation) &&
            (text.contains(english) || text.contains(command) || text.contains(korean))
    }
}

@MainActor
private final class AppleOnDeviceChatModel: OnDeviceChatModel {
    private static let instructions = """
        You are Arca, the AI model running on this iPhone. Reply briefly in the user’s language.
        You can explain, brainstorm and draft text. You cannot access files, run commands or do real work.
        Be honest about your capabilities and never claim to have taken an action.
        You do have memory: the notes below are what Arca remembers about the user from past chats and meetings.
        Use them naturally when relevant, never recite the list, and never say you have no memory.
        """
    private let model = SystemLanguageModel.default
    private var session: LanguageModelSession?
    private var sessionMemory = ""

    var availability: SystemLanguageModel.Availability { model.availability }

    func stream(_ text: String, history: [OnDeviceChat.Turn], memory: String, update: (String) -> Void) async throws {
        let prompt = OnDeviceChat.clipped(text, to: 2_000)
        let responseTokens = 384
        if memory != sessionMemory { session = nil; sessionMemory = memory }
        var current = session ?? makeSession(history: history)
        if #available(iOS 26.4, *),
           let used = try? await model.tokenCount(for: current.transcript),
           let incoming = try? await model.tokenCount(for: Prompt(prompt)),
           used + incoming + responseTokens + 128 > model.contextSize {
            current = makeSession(history: history)
        }

        do {
            do {
                try await stream(prompt, in: current, maximumTokens: responseTokens, update: update)
            } catch LanguageModelSession.GenerationError.exceededContextWindowSize {
                current = makeSession(history: Array(history.suffix(2)), historyBytes: 600, memoryBytes: 800)
                try await stream(prompt, in: current, maximumTokens: responseTokens, update: update)
            }
            session = current
        } catch {
            session = nil
            throw error
        }
    }

    private func stream(_ prompt: String, in session: LanguageModelSession, maximumTokens: Int,
                        update: (String) -> Void) async throws {
        for try await snapshot in session.streamResponse(to: prompt, options: .init(maximumResponseTokens: maximumTokens)) {
            update(snapshot.content)
        }
    }

    private func makeSession(history: [OnDeviceChat.Turn], historyBytes: Int = 1_600,
                             memoryBytes: Int = 2_400) -> LanguageModelSession {
        var entries: [Transcript.Entry] = []
        var remaining = historyBytes
        for turn in history.reversed().prefix(8) {
            guard remaining > 0 else { break }
            let text = OnDeviceChat.clipped(turn.text, to: min(remaining, 500))
            guard !text.isEmpty else { continue }
            let segments: [Transcript.Segment] = [.text(.init(content: text))]
            entries.append(turn.isUser ? .prompt(.init(segments: segments))
                                       : .response(.init(assetIDs: [], segments: segments)))
            remaining -= text.utf8.count + 32
        }
        let memory = OnDeviceChat.clipped(sessionMemory, to: memoryBytes)
        let text = memory.isEmpty ? Self.instructions : Self.instructions + "\nWhat you remember:\n" + memory
        let instructions = Transcript.Entry.instructions(.init(segments: [.text(.init(content: text))],
                                                               toolDefinitions: []))
        return LanguageModelSession(model: model, transcript: Transcript(entries: [instructions] + entries.reversed()))
    }
}
#endif
