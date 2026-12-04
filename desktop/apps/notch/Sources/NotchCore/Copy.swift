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
}
