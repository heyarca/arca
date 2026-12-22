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
    public var recordStarting: String { t("시작하는 중", "Starting") }
    public var cancelRecording: String { t("녹음 취소", "Cancel recording") }
    public func recordFailed(_ reason: RecordFailure) -> String {
        switch reason {
        case .microphoneDenied: return t("시스템 설정 › 개인정보 보호 및 보안 › 마이크에서 Arca를 켜 주세요", "Turn on Arca in System Settings › Privacy & Security › Microphone")
        case .microphoneMissing: return t("연결된 마이크가 없어요", "No microphone found")
        case .microphoneBusy: return t("다른 앱이 마이크를 쓰고 있어요", "Another app is using the microphone")
        case .startFailed: return t("녹음을 시작하지 못했어요", "Couldn't start recording")
        }
    }
    /// What is happening, and what helps.
    public func hint(_ hint: CaptureHint) -> (what: String, help: String) {
        switch hint {
        case .microphoneSilent: return (t("마이크에서 소리가 들어오지 않아요", "No sound is coming from the microphone"),
                                        t("음소거를 풀거나, 맥북을 닫아 뒀다면 열어 주세요", "Unmute it, or open your MacBook if it is closed"))
        case .microphoneOnly: return (t("마이크만 녹음하고 있어요", "Recording the microphone only"),
                                      t("상대방 소리까지 남기려면 시스템 설정 › 개인정보 보호 및 보안 › 화면 및 시스템 오디오 녹음을 확인해 주세요", "To include the other side, check System Settings › Privacy & Security › Screen & System Audio Recording"))
        }
    }
    public var talk: String { t("말하기", "Talk") }
    public var messagePlaceholder: String { t("메인 채팅에 보내기", "Message main chat") }
    public var send: String { t("보내기", "Send") }
    public var sent: String { t("보냈어요", "Sent") }
    public var sendFailed: String { t("보내지 못했어요", "Couldn't send") }
    public var markDone: String { t("완료로 표시", "Mark done") }
    public var undo: String { t("되돌리기", "Undo") }
    public var overdue: String { t("지났어요", "Overdue") }
    public var close: String { t("닫기", "Close") }
    public var meetingAsk: String { t("회의 중인 것 같아요. Arca가 들을까요?", "Looks like a meeting. Should Arca listen?") }
    public var meetingListen: String { t("들어 줘", "Listen") }
    public var meetingSkip: String { t("이번엔 괜찮아", "Not this time") }
    public var snapshot: String { t("회의 화면 저장", "Save meeting screen") }
    public var snapshotting: String { t("회의 화면을 저장하고 있어요", "Saving meeting screens") }
    public var snapshotSaved: String { t("화면을 저장했어요", "Screen saved") }
    public var snapshotFailed: String { t("회의 창을 찾지 못했어요", "No meeting window to save") }
    public var snapshotAsk: String { t("회의 화면도 남기려면 화면 기록 권한이 필요해요. 회의 창만 찍어요.", "To keep the meeting's screen too, allow Screen Recording. Only the meeting window is captured.") }
    public var snapshotAllow: String { t("허용하기", "Allow") }
    public var snapshotRestart: String { t("허용한 뒤 Arca를 다시 열어 주세요", "After allowing it, reopen Arca") }
    public var snapshotNo: String { t("괜찮아요", "No thanks") }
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
