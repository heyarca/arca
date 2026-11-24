#if DEBUG && os(macOS)
import AppKit
import SwiftData
import SwiftUI
import ArcaVoiceKit

/// Synthetic Library sheets, windows and exceptional states. Nothing here sends, records or asks for permission.
@MainActor
enum MacLibraryRestPreviews {
    static func render(to directory: URL, container: ModelContainer) {
        AppServices.shared.coordinator.resetInertRecordingPreview()
        let oldLanguage = ArcaLanguage.shared.choice
        defer { ArcaLanguage.shared.set(oldLanguage) }
        let fixtures = Fixtures(container: container)
        for language in [ArcaLanguageChoice.english, .korean] {
            ArcaLanguage.shared.set(language)
            let lang = language == .korean ? "ko" : "en"
            for scheme in [ColorScheme.light, .dark] {
                let suffix = "\(lang)-\(scheme == .light ? "light" : "dark")"
                func shot<V: View>(_ name: String, _ size: NSSize, settle: Bool = false, _ view: V) {
                    MacWindowPreviews.capture(view.modelContainer(container), size: size, scheme: scheme,
                        settleNativeLayout: settle,
                        to: directory.appendingPathComponent("mac-library-rest-\(name)-\(suffix).png"))
                }
                for (state, width) in [("empty", 480.0), ("thread", 480.0), ("thread-wide", 720.0)] {
                    let session = state == "empty" ? fixtures.chatEmpty : fixtures.chatThread
                    shot("meeting-chat-\(state)", NSSize(width: width, height: 600), settle: true,
                         MeetingChatSheet(session: session))
                }
                for (state, width) in [("selected", 440.0), ("selected-wide", 640.0), ("none", 440.0),
                                       ("results", 440.0), ("error", 440.0), ("sending", 640.0),
                                       ("calendar-consent", 520.0)] {
                    shot("recipients-\(state)", NSSize(width: width, height: 560), settle: true,
                         sheet { fixtures.recipients(state: state) })
                }
                for (state, width) in [("due", 340.0), ("no-due", 340.0), ("long", 440.0)] {
                    shot("action-editor-\(state)", NSSize(width: width, height: 420), settle: true,
                         sheet { fixtures.actionEditor(state: state).frame(minWidth: 300).padding() })
                }
                for (state, width) in [("narrow", 480.0), ("wide", 720.0)] {
                    shot("participants-sheet-\(state)", NSSize(width: width, height: 440), settle: true,
                         sheet {
                             MacParticipantsSheet(done: {}) {
                                 ParticipantsCard.preview(participants: fixtures.participants,
                                                          suggestedEvent: state == "wide" ? fixtures.event : nil)
                             }
                         })
                }
                for (state, width) in [("empty", 560.0), ("populated", 560.0), ("status", 560.0),
                                       ("busy", 760.0), ("long", 560.0)] {
                    shot("participant-prep-\(state)", NSSize(width: width, height: 460), settle: true,
                         sheet { fixtures.participantPrep(state: state) })
                }
                for (state, width) in [("purged", 440.0), ("remote", 440.0), ("remote-wide", 800.0)] {
                    shot("audio-\(state)", NSSize(width: width, height: 200), settle: true,
                         page {
                             let session = state == "purged" ? fixtures.audioPurged : fixtures.audioRemote
                             let source = SessionAudioSource(session: session)
                             let playback = SessionPlayback()
                             SessionAudioBar(session: session, source: source, playback: playback)
                                 .modifier(SessionAudioLoading(source: source, playback: playback))
                         })
                }
                shot("audio-relay-status", NSSize(width: 440, height: 160), page {
                    VStack(alignment: .leading, spacing: 10) {
                        MacAudioRelayStatus(activity: .working(L("오디오를 가져오는 중이에요", "Downloading audio")))
                        MacAudioRelayStatus(activity: .done(L("오디오를 가져왔어요", "Audio downloaded")))
                        MacAudioRelayStatus(activity: .failed(L("가상의 오류: 오디오를 가져오지 못했어요. 다시 시도해 주세요.",
                                                                "Fictional error: the audio could not be downloaded. Try again.")))
                    }
                })
                for (state, width) in [("free-paid", 276.0), ("cloud", 276.0), ("free-wide", 520.0)] {
                    shot("recovery-\(state)", NSSize(width: width + 32, height: 300), page {
                        MacRecoveryBanner(count: state == "cloud" ? 1 : 12, minutes: state == "cloud" ? 3 : 412,
                                          isLocalFree: state != "cloud", offersPaidRebuild: state == "free-paid",
                                          rebuildAll: {}, rebuildWithSpeakers: {})
                            .padding(12)
                            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 24))
                    })
                }
                for (state, width) in [("retry", 440.0), ("retry-wide", 848.0), ("nothing", 440.0)] {
                    shot("transcript-missing-\(state)", NSSize(width: width, height: 340), page {
                        ArcaInfoCard(maxWidth: 800) {
                            if state == "nothing" {
                                MacTranscriptMissingState(title: L("받아 적은 말이 없어요", "Nothing was transcribed"),
                                                          symbol: "waveform.slash")
                            } else {
                                MacTranscriptMissingState(
                                    title: L("받아쓰기가 아직 없어요", "No transcript yet"),
                                    symbol: "arrow.trianglehead.2.clockwise",
                                    message: L("오디오는 이 기기에 있어요. 인터넷이 연결되면 다시 시도해요. 지금 바로 시작해도 돼요.",
                                               "The audio is still on this device. It retries once you're online, or you can start now."),
                                    costHint: L("다시 받아쓸 오디오는 약 18분이에요. 채널별로 합산해 과금돼요.",
                                                "About 18 min of audio to transcribe again. Each channel is billed."),
                                    actionTitle: L("지금 다시 시도하기", "Try again now"), action: {})
                            }
                        }
                    })
                }
                shot("capture-health", NSSize(width: 440, height: 150), page {
                    VStack(alignment: .leading, spacing: 0) {
                        MacCaptureHealthNotice(text: L("가상의 중단: 마이크 입력이 잠시 멈췄어요. 다시 들어오면 이어서 녹음해요.",
                                                       "Fictional interruption: microphone input paused. Recording resumes when it returns."),
                                               systemImage: "pause.circle.fill", tint: ArcaTheme.o1)
                        MacCaptureHealthNotice(text: L("가상의 중지: 녹음이 멈췄어요. 저장된 부분까지는 남아 있어요.",
                                                       "Fictional stop: recording stopped. Everything saved so far is kept."),
                                               systemImage: "exclamationmark.triangle.fill", tint: .red)
                    }
                })
                shot("draft-review", NSSize(width: 480, height: 640), settle: true,
                     ActionsReviewScreen(subject: .task(fixtures.draftTask)) { _ in })
                shot("record-idle", NSSize(width: 900, height: 700),
                     RecordView().environment(fixtures.idleCoordinator).background(ArcaTheme.bg))
                shot("no-selection", NSSize(width: 1206, height: 700),
                     CompanionLibraryView(selectedSession: .constant(nil), showRecorder: .constant(false),
                                          mode: .constant(.library))
                        .environment(fixtures.idleCoordinator))
                SessionAudioPreview.waveforms[fixtures.waveform.directoryName] = Fixtures.figmaWaveform
                for (key, width) in [("note-waveform", 1440.0), ("note-waveform-narrow", 900.0)] {
                    shot(key, NSSize(width: width, height: 900), settle: true,
                         CompanionHomeView.preview(initialSection: .library, selectedSession: fixtures.waveform))
                }
                SessionAudioPreview.waveforms[fixtures.waveform.directoryName] = nil
                for (key, session) in [("note-live-segment", fixtures.liveSegment),
                                       ("note-transcript-retry", fixtures.transcriptPending),
                                       ("note-transcript-nothing", fixtures.transcriptNothing)] {
                    shot(key, NSSize(width: 1440, height: 900),
                         CompanionHomeView.preview(initialSection: .library, selectedSession: session))
                }
            }
        }
    }

    private static func sheet<V: View>(@ViewBuilder _ content: () -> V) -> some View {
        VStack(spacing: 0) { content(); Spacer(minLength: 0) }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background(ArcaTheme.bg)
    }

    private static func page<V: View>(@ViewBuilder _ content: () -> V) -> some View {
        VStack(alignment: .leading, spacing: 0) { content(); Spacer(minLength: 0) }
            .padding(16)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(ArcaTheme.bg)
            .foregroundStyle(ArcaTheme.ink)
    }
}

@MainActor
private struct Fixtures {
    let chatEmpty: RecordingSession
    let chatThread: RecordingSession
    let audioPurged: RecordingSession
    let audioRemote: RecordingSession
    let liveSegment: RecordingSession
    let transcriptPending: RecordingSession
    let transcriptNothing: RecordingSession
    let waveform: RecordingSession
    /// Bar heights of the Figma note player (4 + peak x 18 pt), stopped at 5:12 of 18:42.
    static let figmaWaveform = SessionAudioPreview.Waveform(
        peaks: [4, 6, 9, 5, 12, 17, 10, 6, 14, 19, 12, 8, 16, 22, 14, 8, 6, 13, 18, 10, 7, 16, 21,
                13, 8, 5, 10, 16, 9, 6, 12, 17, 10, 6, 4, 8, 12, 6, 5, 4, 4, 6, 9, 5, 12, 17,
                10, 6, 14, 19, 12, 8, 16, 22, 14, 8, 6, 13, 18, 10, 7, 16, 21, 13, 8, 5, 10, 16, 9,
                6, 12, 17, 10, 6, 4, 8, 12, 6, 5, 4, 4, 6, 9, 5, 12, 17, 10, 6, 14, 19, 12, 8].map { Float($0 - 4) / 18 },
        currentTime: 312)
    let draftTask: TodoTask
    let idleCoordinator = RecordingCoordinator()
    let participants = [
        SessionParticipant(name: "Fictional Alexandria Montgomery-Worthington",
                           email: "alexandria.montgomery-worthington@example.com", isSegmentSpeaker: true),
        SessionParticipant(name: "가상의 김하늘", email: "haneul@example.com", isSegmentSpeaker: true),
        SessionParticipant(name: "Fictional Rowan", email: nil, isSegmentSpeaker: false)
    ]
    let event: CalendarEventInfo

    init(container: ModelContainer) {
        let context = container.mainContext
        func session(_ title: String, _ directory: String) -> RecordingSession {
            let item = RecordingSession(title: title, source: .voiceMemo, directoryName: directory,
                                        createdAt: Date(timeIntervalSince1970: 1_800_000_000))
            item.state = .ready
            item.duration = 18 * 60
            let note = SessionNote()
            note.summaryMarkdown = "A fictional planning discussion."
            item.note = note
            context.insert(item)
            return item
        }
        chatEmpty = session("Fictional Juniper planning review", "library-rest-chat-empty")
        chatThread = session("가상의 주니퍼 프로젝트 회의에서 논의한 다음 분기 제품 계획과 고객 인터뷰 결과 및 후속 작업 담당자 확인",
                             "library-rest-chat-thread")
        for (role, text) in [("user", "What did the fictional Juniper team agree?"),
                             ("assistant", "**Rowan** reviews the fictional draft on Friday.\n\n- Juniper sends the recap.\n- No request was sent.")] {
            context.insert(ChatLogEntry(role: role, text: text, conversationId: "meeting-\(chatThread.directoryName)"))
        }
        audioPurged = session("Fictional purged audio", "library-rest-audio-purged")
        audioRemote = session("Fictional remote audio", "library-rest-audio-remote")
        audioRemote.audioAssets = [AudioAsset(channel: .microphone,
            relativePath: "library-rest-audio-remote/missing-fixture.m4a", duration: 60)]
        liveSegment = session("Fictional live transcript", "library-rest-live-segment")
        liveSegment.segments = [
            StoredSegment(text: "The fictional review covers the sample timeline.", start: 12, end: 18,
                          channel: .microphone, speakerKey: "Fictional Rowan", isFinal: true),
            StoredSegment(text: "This line is still being transcribed in the fixture.", start: 20, end: 24,
                          channel: .systemAudio, speakerKey: "Fictional Juniper", isFinal: false)
        ]
        transcriptPending = session("Fictional transcript pending", "library-rest-transcript-pending")
        transcriptPending.qualityPassPending = true
        transcriptNothing = session("Fictional empty recording", "library-rest-transcript-nothing")
        waveform = session("Fictional Juniper project review", "library-rest-waveform")
        waveform.duration = 18 * 60 + 42
        waveform.audioAssets = [AudioAsset(channel: .microphone,
            relativePath: "library-rest-waveform/never-read.m4a", duration: waveform.duration)]
        waveform.note?.summaryMarkdown = "Rowan reviews the fictional contract draft by Friday. Juniper sends the recap after the call."
        waveform.note?.decisionsJSON = try? JSONEncoder().encode([
            "Rowan reviews the fictional contract draft by Friday.",
            "Juniper sends the recap and revised deck after the call."])
        waveform.note?.actionItemsJSON = try? JSONEncoder().encode([
            MeetingNotes.ActionItem(text: "Send the recap and revised deck", assigneeName: "Fictional Juniper"),
            MeetingNotes.ActionItem(text: "Review the contract draft", assigneeName: "Fictional Rowan")])
        waveform.segments = [
            StoredSegment(text: "I'll review the fictional contract draft by Friday.", start: 872, end: 878,
                          channel: .microphone, speakerKey: "Fictional Rowan", isFinal: true),
            StoredSegment(text: "I'll send the recap and the revised deck after the call.", start: 884, end: 890,
                          channel: .systemAudio, speakerKey: "Fictional Juniper", isFinal: true)
        ]
        let task = TodoTask(title: "Email the fictional recap", actionKind: .send, source: "meeting:library-rest-chat-empty")
        task.state = .needsUser
        task.resultMarkdown = "Fictional recap draft. **Nothing has been sent.**"
        context.insert(task)
        draftTask = task
        try? context.save()
        let date = Date(timeIntervalSince1970: 1_800_000_000)
        event = CalendarEventInfo(id: "library-rest-event", title: "Fictional customer research review",
                                  start: date, end: date.addingTimeInterval(1800),
                                  attendees: [CalendarAttendeeInfo(email: "sage@example.com", displayName: "Fictional Sage")])
    }

    func recipients(state: String) -> some View {
        let fallback = ["none", "calendar-consent"].contains(state) ? "" : "summary@example.com"
        let people = state == "calendar-consent" ? [
            SessionParticipant(name: "Fictional Rowan", email: "rowan@example.com", isSegmentSpeaker: true,
                               origin: .typed),
            SessionParticipant(name: "Fictional Juniper", email: "juniper@example.com", isSegmentSpeaker: false,
                               origin: .calendar, emailOrigin: .calendar, plannedParticipantID: "juniper@example.com")
        ] : (state == "none" ? [] : participants)
        let results: [EmailSendResult] = state == "results" ? [
            EmailSendResult(recipient: "haneul@example.com", success: true),
            EmailSendResult(recipient: "alexandria.montgomery-worthington@example.com", success: false,
                            errorDescription: "Fictional error: the mailbox rejected the message.")] : []
        return MacEmailMinutesPreview.sheet(
            session: chatEmpty, participants: people, fallbackRecipient: fallback, results: results,
            errorMessage: state == "error" ? L("Gmail이 연결돼 있지 않아요. 커넥터에서 연결해주세요.",
                                               "Gmail isn't connected. Connect it in Connectors.") : nil,
            isSending: state == "sending")
    }

    func actionEditor(state: String) -> some View {
        switch state {
        case "due":
            MacActionItemEditorPreview.editor(text: "Send the fictional recap", assignee: "Fictional Juniper",
                                              due: Date(timeIntervalSince1970: 1_800_000_000))
        case "long":
            MacActionItemEditorPreview.editor(
                text: "가상의 다음 분기 고객 인터뷰 결과를 정리하고 제품 요구 사항 문서에 반영한 뒤 검토 요청 보내기",
                assignee: "Fictional Alexandria Montgomery-Worthington",
                due: Date(timeIntervalSince1970: 1_800_000_000))
        default:
            MacActionItemEditorPreview.editor(text: "Review the fictional draft", assignee: nil, due: nil)
        }
    }

    func participantPrep(state: String) -> some View {
        let prep = ParticipantPrep()
        switch state {
        case "populated", "busy":
            prep.draft = "Fictional Juniper, Fictional Rowan, Fictional Sage"
            prep.commitDraft()
            prep.prepareMacPreview(status: nil, eventTitle: "Fictional Juniper review", isPulling: state == "busy")
        case "status":
            prep.prepareMacPreview(status: L("설정 → 커넥터에서 캘린더를 연결하면 불러올 수 있어요.",
                                             "Connect a calendar in Settings → Connectors to pull names."),
                                   eventTitle: nil, isPulling: false)
        case "long":
            prep.draft = "가상의 김하늘, 가상의 이봄, Fictional Alexandria Montgomery-Worthington"
            prep.commitDraft()
            prep.prepareMacPreview(status: L("화면에서 참석자를 읽지 못했어요. 회의 창을 띄우고 다시 눌러주세요.",
                                             "Couldn't read names from the screen. Bring the meeting window up and try again."),
                                   eventTitle: "가상의 다음 분기 고객 인터뷰와 제품 요구 사항 검토", isPulling: false)
        default:
            break
        }
        return ParticipantPrepView(prep: prep,
            meetingLabel: state == "long" ? "가상의 다음 분기 고객 인터뷰와 제품 요구 사항 검토" : "Fictional Zoom",
            ownerName: "Fictional Alex", onStart: {}, onCancel: {})
    }
}
#endif
