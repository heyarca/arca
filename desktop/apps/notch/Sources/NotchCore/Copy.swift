// Every word the notch shows, Korean and English. Short; Korean in 해요체.
public struct Copy: Sendable {
    public let korean: Bool
    public init(korean: Bool) { self.korean = korean }
    private func t(_ ko: String, _ en: String) -> String { korean ? ko : en }

    public func status(_ s: ThreadStatus) -> String {
        switch s {
        case .approval: return t("승인해 주세요", "Needs approval")
        case .input: return t("답을 기다려요", "Waiting for you")
        case .working: return t("작업 중", "Working")
        case .connecting: return t("시작하는 중", "Starting")
        case .failed: return t("실패했어요", "Failed")
        case .plan: return t("계획을 봐 주세요", "Plan ready")
        case .completed: return t("끝났어요", "Done")
        }
    }
    public var now: String { t("지금 하는 일", "Now") }
    public var promises: String { t("약속", "Promises") }
    public var notes: String { t("최근 회의록", "Recent notes") }
    public var quiet: String { t("지금은 조용해요", "All quiet") }
    public var newChat: String { t("새 대화", "New chat") }
    public var untitledMeeting: String { t("제목 없는 회의", "Untitled meeting") }
    public var approveToSend: String { t("보내기 전에 확인해 주세요", "Approve to send") }
    public var notesReady: String { t("회의록이 준비됐어요", "Notes are ready") }
    public var paused: String { t("일시정지", "Paused") }
    public var drop: String { t("놓으면 새 채팅에 붙여요", "Drop to start a chat") }
    public var toggleWindow: String { t("Arca 창 열기·닫기", "Show or hide Arca") }
    public var recording: String { t("녹음 중", "Recording") }
    public func needs(_ n: Int) -> String { t("\(n)개 확인", "\(n) waiting") }

    public var mainChat: String { t("메인 채팅", "Main chat") }
    public var noMain: String { t("메인 채팅을 열어 시작해요", "Open Main chat to start") }
    public var workers: String { t("작업", "Workers") }
    public var todos: String { t("할 일", "To-dos") }
    public var record: String { t("녹음", "Record") }
    public var stopRecording: String { t("녹음 끝내기", "Stop recording") }
    public var recordFailed: String { t("녹음을 시작하지 못했어요", "Couldn't start recording") }
    public var talk: String { t("말하기", "Talk") }
    public var messagePlaceholder: String { t("메인 채팅에 보내기", "Message main chat") }
    public var send: String { t("보내기", "Send") }
    public var sent: String { t("보냈어요", "Sent") }
    public var sendFailed: String { t("보내지 못했어요", "Couldn't send") }
    public var markDone: String { t("완료로 표시", "Mark done") }
    public var undo: String { t("되돌리기", "Undo") }
    public var overdue: String { t("지났어요", "Overdue") }
    public var close: String { t("닫기", "Close") }
    public func talkPhase(_ phase: TalkPhase?) -> String {
        switch phase {
        case nil, .idle?: return t("깨우는 중", "Waking up")
        case .preparing?: return t("준비하는 중", "Getting ready")
        case .listening?: return t("듣고 있어요", "Listening")
        case .thinking?: return t("생각하는 중", "Thinking")
        case .speaking?: return t("말하는 중", "Speaking")
        case .error?: return t("지금은 말할 수 없어요", "Can't talk right now")
        }
    }
    /// "12/5" or "Dec 5".
    public func due(_ day: String) -> String {
        let parts = day.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return day }
        if korean { return "\(parts[1])/\(parts[2])" }
        let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        return "\(months[max(0, min(11, parts[1] - 1))]) \(parts[2])"
    }
}
