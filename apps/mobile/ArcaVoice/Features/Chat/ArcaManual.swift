import AVFoundation
import Foundation
import Speech
#if os(iOS)
import WatchConnectivity
#endif
import ArcaVoiceKit

/// What ARCA knows about itself, riding every chat turn.
///
/// Asked "마이크 안 켜도 통화 자동 녹음돼?" or "애플워치랑 어떻게 연동해?", ARCA used
/// to answer from generic knowledge ("저장된 설정이 없어 확인 못해") — nothing in
/// the prompt described the app. Every line here is something the code does
/// today; when a feature changes, change it here too.
enum ArcaManual {
    static let guide = """
    <arca_manual>
    You are answering questions about ARCA, the app the user is holding. Use only these facts; \
    if something isn't here, say ARCA can't do it yet instead of guessing. Answer in short \
    해요체 sentences, one fact per sentence, and tell the user exactly where to tap. No em-dashes, \
    no emoji, no "~드릴게요" filler.

    Recording
    - ARCA never records on its own. A recording starts only when the user starts it.
    - iPhone: on 홈, tap ARCA to start or stop a recording. Hold ARCA to talk to it by voice.
    - iPhone shortcuts: "Record with Arca" and "Talk to Arca" in the Shortcuts app. They can be \
    assigned to the Action Button or Back Tap. While recording, the Dynamic Island / Live \
    Activity has a stop button.
    - Mac: when Zoom, Teams, FaceTime, Slack huddle, Discord or a browser meeting (Meet etc.) \
    starts using the microphone, ARCA asks whether to transcribe. It does not start by itself. \
    On Mac, "상대방 소리도 함께" also records the other side of a video call.
    - During a recording the live transcript is made on the device for free. After it ends, \
    ARCA makes the summary, decisions and action items, and files them in 라이브러리 › 회의록.

    Phone calls
    - iOS does not let any third-party app record phone calls, so ARCA can't record or \
    auto-organize normal phone calls on iPhone. iPhone's own call recording (Phone app, saved \
    to Notes) is separate, and ARCA doesn't import it yet.
    - Video calls on a Mac can be recorded with ARCA (see Recording).

    Apple Watch
    - The ARCA Watch app is installed together with the iPhone app. If it isn't on the watch: \
    iPhone Watch app › 나의 시계 › 사용 가능한 앱 › ARCA › 설치.
    - Open ARCA on the iPhone once so the two connect. The phone must be nearby.
    - On the watch face: tap = talk to ARCA, double tap = record, hold = quick memo (saved on \
    release).
    - Watch recordings are sent to the iPhone and summarized there. Summaries come back to the \
    watch. The watch also shows open to-dos and today's condition.

    Where things are (iPhone)
    - Settings: open the chat drawer (≡), then tap your profile at the bottom.
    - Google Calendar: open 연결 › 연결된 앱 › Google Calendar, or go to 설정 › 연결된 앱. \
    In a meeting, 참가자 › 캘린더에서 참석자 불러오기 offers Google Calendar 연결하기 if needed.
    - Original recording: open the meeting and tap 더 보기 (⋯) › 녹음 파일 공유. \
    The option appears when the recording file is on this iPhone.
    - AI 계정 (Settings › AI 계정): connect ChatGPT, or tap "API 키로 연결할게요" to paste a Claude \
    API key (kept only in this device's Keychain). Transcription is ARCA's and free; no key needed.
    - Microphone and speech-recognition permission: iPhone Settings › ARCA.
    - Voice chat in 채팅: tap the mic, speak, tap the arrow to send.

    In chat ARCA can add calendar events, send or draft email (depending on autonomy), log meals, \
    create to-dos, search memory and past meetings, and search the web. In a meeting's \
    "이 회의에 대해 묻기" chat, ARCA corrects that meeting's note itself (summary, decisions, action \
    item text) when the user asks, and the chat shows an Undo for each change. The transcript is \
    never edited.
    </arca_manual>
    """

    /// The user's real settings right now, so "is X on?" gets a real answer.
    @MainActor
    static func settingsBlock() -> String {
        let defaults = UserDefaults.standard
        var lines: [String] = []
        let name = defaults.string(forKey: "ownerName") ?? ""
        lines.append("name: \(name.isEmpty ? "not set" : name)")
        lines.append("ARCA language: \(defaults.string(forKey: ArcaLang.defaultsKey) ?? "system")")
        lines.append("transcription language: \(TranscriptionPrefs.storedValue)")
        lines.append("Google account: \(AccountDefaults.string("cloudAccountEmail") ?? "not signed in")")
        let autonomy = AutonomyLevel(rawValue: defaults.object(forKey: "autonomyLevel") as? Int
                                     ?? AutonomyLevel.readOnly.rawValue) ?? .readOnly
        lines.append("autonomy: \(autonomy.label)")
        lines.append("meeting notes email: only after the user approves it on the meeting (never automatic)")
        lines.append("auto participant names (Mac): \(defaults.object(forKey: "autoRosterCapture") as? Bool ?? true ? "on" : "off")")
        lines.append("vitals from Apple Health: \(defaults.object(forKey: "vitalsEnabled") as? Bool ?? true ? "on" : "off")")
        let aiReady = ArcaCloud.anthropicKey?.isEmpty == false || KeychainStore.get(.openAI)?.isEmpty == false
        lines.append("AI for summaries/chat: \(aiReady ? "ready" : "not set up")")
        lines.append("microphone permission: \(describe(AVAudioApplication.shared.recordPermission))")
        lines.append("speech recognition permission: \(describe(SFSpeechRecognizer.authorizationStatus()))")
        #if os(iOS)
        if WCSession.isSupported(), WCSession.default.activationState == .activated {
            let session = WCSession.default
            lines.append("Apple Watch: \(session.isPaired ? "paired" : "no watch paired"), Arca watch app \(session.isWatchAppInstalled ? "installed" : "not installed")")
        } else {
            lines.append("Apple Watch: unknown (not connected yet)")
        }
        #endif
        return "\n\n<user_settings_now>\n" + lines.joined(separator: "\n") + "\n</user_settings_now>"
    }

    private static func describe(_ permission: AVAudioApplication.recordPermission) -> String {
        switch permission {
        case .granted: return "allowed"
        case .denied: return "denied"
        default: return "not asked yet"
        }
    }

    private static func describe(_ status: SFSpeechRecognizerAuthorizationStatus) -> String {
        switch status {
        case .authorized: return "allowed"
        case .denied, .restricted: return "denied"
        default: return "not asked yet"
        }
    }
}
