#if os(iOS)
import Foundation
import ArcaVoiceKit

/// One spoken turn with the app closed (island Talk, the Talk Control, the
/// "Talk to Arca" shortcut): the app's own `VoiceTalk` listens, the normal
/// chat answers into the "arca-voice" conversation, the reply is spoken and
/// its first line shows in the island. Never runs over a recording.
@MainActor
enum IslandTalk {
    private static let voice = VoiceTalk()
    private static var running = false

    /// False when the microphone or speech recognition couldn't start in the
    /// background — the caller brings the app forward instead.
    static func run() async -> Bool {
        let island = RecordingActivityController.shared
        // A recording owns the audio session; switching it would cut the
        // recording's tap. The island shows the stop button in that state.
        guard !AudioSessionArbiter.isRecordingClaimed, !running else { return true }
        running = true
        defer {
            voice.onAutoFinish = nil
            if voice.isListening { voice.stopListening() }
            running = false
        }

        var heard = "", auto: String?
        voice.onAutoFinish = { auto = $0 }
        await voice.startListening()
        guard !Task.isCancelled else { return true }
        guard voice.isListening || auto != nil else {
            DebugTrace.log("island talk: listening refused — \(voice.permissionProblem ?? voice.notice ?? "unknown")")
            return false
        }
        island.note(L("Arca가 듣고 있어요!", "Arca is listening!"), for: 30, alert: true)

        let started = Date.now
        var changed = started
        while !Task.isCancelled, voice.isListening, auto == nil,
              !VoiceReply.listeningDone(heard: heard, startedAt: started, lastChangeAt: changed, now: .now) {
            try? await Task.sleep(for: .milliseconds(200))
            if voice.liveTranscript != heard { heard = voice.liveTranscript; changed = .now }
        }
        guard !Task.isCancelled else { return true }
        let raw = auto ?? voice.stopListening()
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else {
            island.note(L("못 들었어요. 다시 눌러 주세요.", "Didn't catch that. Tap again."), for: 6)
            return true
        }
        island.note(L("생각하는 중이에요…", "Thinking…"), for: 25)
        let reply = await ChatSession.askByVoice(text)
        island.note(reply, for: 12, alert: true)
        voice.speak(reply)
        // Stay alive until the reply has been spoken (iOS may suspend us after).
        let deadline = Date.now.addingTimeInterval(30)
        while !Task.isCancelled, voice.isSpeaking, Date.now < deadline {
            try? await Task.sleep(for: .milliseconds(250))
        }
        if Task.isCancelled { voice.stopSpeaking() }
        return true
    }
}
#endif
