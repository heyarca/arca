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
    public var notesWorking: String { t("회의록 정리 중", "Writing up the notes") }
    /// What the daemon is doing for the meeting, in a word.
    public func workingPhase(_ phase: String) -> String {
        switch phase {
        case "transcribing", "downloading": return t("받아 적는 중", "Transcribing")
        case "writing", "saving": return t("정리하는 중", "Writing")
        default: return t("차례를 기다려요", "Waiting")
        }
    }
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

    // MARK: Send the notes (Offer.swift)

    public var offerAsk: String { t("회의록을 보낼까요?", "Send these notes?") }
    /// The heading once the question is answered (the send started or ended): no question any more.
    public var offerHeading: String { t("회의록 보내기", "Meeting notes") }
    public var offerCardTitle: String { t("회의에서 확인해 주세요", "Check it in the meeting") }
    public var offerEditTitle: String { t("회의 제목을 고친 뒤 보내 주세요.", "Edit the meeting title before sending.") }
    public var offerRecording: String { t("녹음이 시작돼 보내지 않았어요.", "Recording started. Nothing was sent.") }
    public var offerCaptureUnknown: String { t("녹음 상태를 확인하지 못해 보내지 않았어요.", "Couldn’t check the recording status. Nothing was sent.") }
    public var offerCardLong: String { t("글이 길어서 한 번에 보낼 수 없어요. 회의에서 확인해 주세요.", "The notes are too long for one message. Check them in the meeting.") }
    public func offerCardMany(_ n: Int) -> String { t("받는 사람이 \(n)명이에요. 회의에서 확인하고 보내 주세요.", "\(n) people would get this. Check and send it from the meeting.") }
    public var offerCardSuggested: String { t("캘린더에 더 초대된 사람이 있어요. 회의에서 고르고 보내 주세요.", "More people were invited on your calendar. Pick them in the meeting.") }
    public var offerEdit: String { t("고쳐서 보내기", "Edit first") }
    public var offerClose: String { t("닫기", "Not now") }
    public var offerHoldCancel: String { t("취소", "Cancel") }
    public func offerHolding(_ seconds: Int) -> String { t("\(seconds)초 뒤에 보내요", "Sending in \(seconds)s") }
    public var offerSending: String { t("보내는 중이에요", "Sending") }
    public var offerSendAll: String { t("Slack과 메일로 보내기", "Send to Slack and email") }
    public func offerSendSlack(_ slack: SendOffer.Slack) -> String {
        slack.me ? t("내 Slack DM으로 보내기", "Send to your Slack DM") : t("Slack #\(slack.name)에 보내기", "Send to Slack #\(slack.name)")
    }
    public func offerSendMail(count: Int, onlyMe: Bool) -> String {
        onlyMe ? t("내게 메일 보내기", "Email me") : t("\(count)명에게 메일 보내기", count == 1 ? "Email 1 person" : "Email \(count) people")
    }
    public func offerBody(_ count: Int, expanded: Bool) -> String {
        if expanded { return t("접기", "Show less") }
        return t("전체 보기 · 항목 \(count)개", count == 1 ? "Show all · 1 item" : "Show all · \(count) items")
    }
    public var offerReview: String { t("확인하고 보내기", "Review and send") }
    public var offerCheck: String { t("회의에서 본문과 받는 곳을 확인해 주세요.", "Check the message and recipients in the meeting.") }
    public var offerAccountChanged: String { t("연결 계정이 바뀌었어요. 회의에서 확인해 주세요.", "The connected account changed. Check it in the meeting.") }
    public var offerChanged: String { t("받는 곳이나 내용이 바뀌었어요. 다시 확인해 주세요.", "The destinations or the notes changed. Please check again.") }
    public var offerChoose: String { t("보낼 곳을 아직 정하지 않았어요.", "No destination is set yet.") }
    public var offerChooseSlack: String { t("Slack 채널을 한 번 고르면 다음부터는 한 번에 보내요.", "Pick a Slack channel once and later notes go in one click.") }
    public var offerChooseCard: String { t("보낼 곳 정하기", "Choose where to send") }
    public var offerConnect: String { t("Gmail이나 Slack을 연결하면 회의록을 한 번에 보낼 수 있어요.", "Connect Gmail or Slack to send notes in one click.") }
    public var offerConnectButton: String { t("연결하기", "Connect") }
    public func offerMissing(_ app: String) -> String { t("\(app)은 아직 연결하지 않았어요.", "\(app) is not connected.") }
    public var offerSentTitle: String { t("보냈어요", "Sent") }
    public var offerPartialTitle: String { t("일부만 보냈어요", "Only some were sent") }
    public var offerFailedTitle: String { t("보내지 못했어요", "Couldn't send") }
    public var offerUnknownTitle: String { t("보냈는지 확인하지 못했어요", "Couldn't confirm it was sent") }
    public var offerUnknownHelp: String { t("같은 내용을 다시 보내지는 않았어요. 회의에서 확인해 주세요.", "Nothing was sent again. Check in the meeting.") }
    public var offerRefusedTitle: String { t("여기서는 보낼 수 없어요", "Can't send from here") }
    public var offerOpenMeeting: String { t("회의 열기", "Open meeting") }
    public var offerLineFailed: String { t("못 보냈어요", "Not sent") }
    public var offerLineUnknown: String { t("확인 필요", "Needs checking") }
    public var offerLineSending: String { t("보내는 중", "Sending") }
    public var offerSlackDM: String { t("Slack 내 DM", "Slack, your DM") }
    public func offerShortened(_ n: Int) -> String {
        t("글이 길어서 주제 \(n)개는 빼고 보내요. 고쳐서 보내기에서 볼 수 있어요.", n == 1 ? "Too long: 1 topic is left out. See it under Edit first." : "Too long: \(n) topics are left out. See them under Edit first.")
    }
    public func offerScrollAll(_ n: Int) -> String { t("스크롤하면 \(n)명 모두 보여요", "Scroll to see all \(n)") }
    public var offerMe: String { t("나", "you") }
    public func offerAndMore(_ n: Int) -> String { t(" 외 \(n)명", " and \(n) more") }
    public var offerPickSlack: String { t("기본 Slack 채널을 한 번 골라 두세요.", "Pick a default Slack channel once.") }
    public var offerSlackName: String { t("Slack", "Slack") }
    public var offerGmailName: String { t("Gmail", "Gmail") }
}
