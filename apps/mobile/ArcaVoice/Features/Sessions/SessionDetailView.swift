import SwiftUI
import SwiftData
import ArcaVoiceKit
import UIKit
import ContactsUI

struct SessionDetailView: View {
    let session: RecordingSession
    var onClose: (() -> Void)? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var modelContext
    @Query private var speakerRecords: [SpeakerRecord]
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" })
    private var pendingTasks: [TodoTask]
    private struct DraftReference: Identifiable {
        let id: UUID
    }
    @State private var draftToReview: DraftReference?
    #if DEBUG && targetEnvironment(simulator)
    @State private var previewDraftPresented = false
    #endif
    @State private var participantOnlyAttendees: [CalendarAttendeeInfo] = []
    @State private var calendarEvent: CalendarEventInfo?
    @State private var calendarIsLoading = false
    @State private var calendarError: String?
    @State private var calendarNeedsConnection = false
    @State private var showingCalendarConnections = false
    @State private var calendarHub = ConnectorHub()
    @State private var showingEmailSheet = false
    @State private var showingMeetingChat = false
    @State private var quickSend: QuickSendState = .idle
    @State private var exportCache = TranscriptExportCache()
    @State private var playback = SessionPlayback()
    @State private var isResummarizing = false
    @State private var resummarizeError: String?
    @State private var isResplitting = false
    @AppStorage("ownerName") private var ownerName = "Me"


    enum QuickSendState: Equatable { case idle, sending, sent, failed(String) }

    /// Everything the screen derives from the segment list, computed in ONE
    /// pass. These used to be separate computed vars that each re-sorted and
    /// re-scanned every segment (and the per-row email lookup was a linear
    /// scan of speaker records), which froze the view for long meetings.
    private struct TranscriptModel {
        var segments: [StoredSegment] = []
        var speakerNames: [String] = []
        var colorsByKey: [String: Color] = [:]
        var emailsByName: [String: String] = [:]
    }

    private func makeTranscriptModel() -> TranscriptModel {
        var model = TranscriptModel()
        model.segments = session.segments.sorted { $0.start < $1.start }

        var seen: Set<String> = []
        for segment in model.segments {
            let name = displayName(for: segment)
            if !seen.contains(name) {
                seen.insert(name)
                model.speakerNames.append(name)
            }
            let key = segment.speakerKey ?? segment.channelRaw
            if model.colorsByKey[key] == nil {
                model.colorsByKey[key] = SessionSpeakerStyle.color(for: name)
            }
        }
        for record in speakerRecords {
            if let email = record.email, !email.isEmpty {
                model.emailsByName[record.name.lowercased()] = email
            }
        }
        return model
    }

    private func participants(names: [String], emails: [String: String]) -> [SessionParticipant] {
        var output = names.map {
            SessionParticipant(name: $0, email: emails[$0.lowercased()], isSegmentSpeaker: true)
        }
        var existingKeys = Set(output.map(\.id))
        for planned in session.participants {
            let participant = SessionParticipant(
                name: planned.name, email: planned.email, isSegmentSpeaker: false, plannedParticipantID: planned.id)
            if existingKeys.insert(participant.id).inserted { output.append(participant) }
        }
        for attendee in participantOnlyAttendees {
            let name = attendee.displayName ?? attendee.email
            let participant = SessionParticipant(name: name, email: attendee.email, isSegmentSpeaker: false)
            if !existingKeys.contains(participant.id) { output.append(participant) }
        }
        return output
    }


    private func editPlannedParticipant(id: String, name: String, email: String?) {
        var planned = session.participants
        guard let index = planned.firstIndex(where: { $0.id == id }) else { return }
        planned[index] = planned[index].editing(name: name, email: email)
        session.participants = planned
        session.touch()
        try? modelContext.save()
    }

    private var meetingNotes: MeetingNotes? {
        guard let note = session.note,
              let summary = note.summaryMarkdown,
              !summary.isEmpty else {
            return nil
        }
        let decisions: [String]
        if let data = note.decisionsJSON,
           let decoded = try? JSONDecoder().decode([String].self, from: data) {
            decisions = decoded
        } else {
            decisions = []
        }
        let actionItems: [MeetingNotes.ActionItem]
        if let data = note.actionItemsJSON,
           let decoded = try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data) {
            actionItems = decoded
        } else {
            actionItems = []
        }
        return MeetingNotes(
            title: session.title,
            summaryMarkdown: summary,
            decisions: decisions,
            actionItems: actionItems,
            enhancedNotesMarkdown: note.enhancedMarkdown
        )
    }

    /// The stored title, or the dated "Recording …" default when it is blank.
    private var displayTitle: String {
        SessionTitle.display(session.title, createdAt: session.createdAt)
    }

    private var isSilent: Bool {
        session.processingError.map(SessionRecovery.isStoredSilentRecordingError) == true && session.segments.isEmpty
    }

    private var audioSource: SessionAudioSource { SessionAudioSource(session: session) }

    var body: some View {
        Group {
            iosBody
        }
        .modifier(SessionAudioLoading(source: audioSource, playback: playback))
    }


    private struct SilentDeletion {
        let accountID: String
        let context: ModelContext
        let recordingID: PersistentIdentifier
        let uid: String
        let root: URL
    }

    @State private var confirmingSilentDelete = false
    @State private var pendingSilentDelete: SilentDeletion?

    private var silentDeletionAccount: String? {
        #if DEBUG && targetEnvironment(simulator)
        // This explicit scenario uses the in-memory store and isolated audio root.
        if SyncFixture.scenario != nil { return SyncFixture.accountID }
        if SidebarFixtureMode.isActive { return nil }
        #endif
        let accountID = ArcaVoiceApp.activeAccountId
        return AccountStore.currentAccountId() == accountID ? accountID : nil
    }

    private func confirmSilentDeletion() {
        let uid = session.directoryName
        guard let accountID = silentDeletionAccount, SyncRecordingID.isValid(uid),
              session.modelContext === modelContext else { return }
        pendingSilentDelete = SilentDeletion(accountID: accountID, context: modelContext,
                                             recordingID: session.persistentModelID, uid: uid,
                                             root: SessionPaths.sessionsRoot.resolvingSymlinksInPath())
        confirmingSilentDelete = true
    }

    private func deleteSilent(_ deletion: SilentDeletion) {
        guard silentDeletionAccount == deletion.accountID, isSilent, !session.isDeleted,
              modelContext === deletion.context, session.modelContext === deletion.context,
              session.persistentModelID == deletion.recordingID, session.directoryName == deletion.uid,
              SyncRecordingID.isValid(deletion.uid) else { return }
        let root = SessionPaths.sessionsRoot.resolvingSymlinksInPath()
        guard root == deletion.root else { return }
        let directory = root.appendingPathComponent(deletion.uid, isDirectory: true)
        guard directory.deletingLastPathComponent().path == root.path,
              directory.resolvingSymlinksInPath().path == directory.path else { return }
        FinalPassRunner.cancel(deleting: deletion.uid)
        let files = FileManager.default
        do {
            let attributes = try files.attributesOfItem(atPath: directory.path)
            guard attributes[.type] as? FileAttributeType == .typeDirectory else { return }
            try files.removeItem(at: directory)
        } catch let error as CocoaError where error.code == .fileNoSuchFile || error.code == .fileReadNoSuchFile {
            // A silent recording can already have no local audio directory.
        } catch {
            return
        }
        MeetingLibrarySync.recordLocalDeletion(deletion.uid, accountID: deletion.accountID)
        deletion.context.delete(session)
        try? deletion.context.save()
        if let onClose { onClose() } else { dismiss() }
    }

    @ViewBuilder private var iosBody: some View {
        let model = makeTranscriptModel()
        ScrollViewReader { proxy in
            ScrollView {
                // Not lazy: in a lazy stack the layout never finished at some scroll
                // positions, and the page froze for good. The cards are few, but between
                // one line and several screens tall, and a lazy stack has to guess the
                // height of those off screen.
                VStack(alignment: .leading, spacing: 12) {
                    header

                    if !isSilent, SyncCenter.expectsAudio(session) {
                        SessionAudioBar(session: session, source: audioSource, playback: playback)
                    }

                    let stalled = FinalPassRunner.isStalled(session.directoryName)
                    let phase = stalled ? nil : FinalPassStatus.shared.phase(session.directoryName)
                    if let phase, !session.segments.isEmpty {
                        ShimmerText(text: FinalPassStatus.line(for: phase), base: ArcaTheme.mute, highlight: ArcaTheme.ink)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 24)
                    } else if session.state == .processing || session.state == .recording {
                        ShimmerText(text: processingLine, base: ArcaTheme.mute, highlight: ArcaTheme.ink)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 24)
                    }
                    if let error = session.processingError, phase == nil {
                        if SessionRecovery.isStoredSilentRecordingError(error) {
                            VStack(spacing: 6) {
                                if isSilent {
                                    // Same calm pet as the rest of the app: nothing broke, it just didn't hear.
                                    ArcaPet(size: 120, mood: .sleeping)
                                        .frame(width: 120, height: 120)
                                        .padding(.top, 56).padding(.bottom, 12)
                                        .accessibilityHidden(true)
                                }
                                Text(FinalPassRunner.silentRecordingMessage).arcaText(.body)
                                    .foregroundStyle(isSilent ? ArcaTheme.ink : ArcaTheme.mute)
                                    .accessibilityIdentifier("session-processing-error")
                                if isSilent, SyncRecordingID.isValid(session.directoryName), silentDeletionAccount != nil {
                                    Button(role: .destructive, action: confirmSilentDeletion) {
                                        Text(L("삭제", "Delete"))
                                            .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                                            .foregroundStyle(ArcaTheme.o1)
                                            .padding(.horizontal, 22).frame(minHeight: 44)
                                            .background(ArcaTheme.ember.opacity(0.14), in: Capsule())
                                            .contentShape(Capsule())
                                    }
                                    .buttonStyle(.plain)
                                    .padding(.top, 10)
                                    .accessibilityIdentifier("recording.deleteSilent")
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: isSilent ? .center : .leading)
                            .padding(.vertical, 8)
                            .confirmationDialog(L("이 녹음을 지울까요?", "Delete this recording?"),
                                                isPresented: $confirmingSilentDelete, titleVisibility: .visible,
                                                presenting: pendingSilentDelete) { deletion in
                                Button(L("삭제", "Delete"), role: .destructive) { deleteSilent(deletion) }
                                Button(L("취소", "Cancel"), role: .cancel) {}
                            }
                        } else {
                            Label(error, systemImage: "exclamationmark.triangle.fill")
                                .arcaText(.body)
                                .foregroundStyle(ArcaTheme.o1)
                                .padding(18)
                                .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
                                .accessibilityIdentifier("session-processing-error")
                        }
                    }

                    if isResummarizing {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text(L("다시 요약하는 중이에요", "Summarizing again"))
                                .arcaText(.caption)
                        }
                        .foregroundStyle(ArcaTheme.mute)
                        .accessibilityElement(children: .combine)
                    }

                    // Nothing was captured: one line above says so, nothing else to read.
                    if !isSilent {
                    if meetingNotes != nil || !session.segments.isEmpty { actionRow }
                    if let notes = meetingNotes {
                        // Name-matched speakers, planned names and calendar invitees are
                        // only suggestions: iPhone keeps no per-meeting proof that an
                        // address belongs to someone who was in this meeting.
                        ApproveSendCard(
                            session: session, notes: notes,
                            suggestedEmails: participants(names: model.speakerNames, emails: model.emailsByName)
                                .compactMap(\.email) + (calendarEvent?.attendees.map(\.email) ?? []))
                            .id("preview-share")
                    }
                    notesSection {
                        withAnimation { proxy.scrollTo("transcript", anchor: .top) }
                    }
                    .analyticsPrivate()

                    ArcaActionCard(caption: L("회의록", "Meeting notes"), symbol: "bubble.left.and.text.bubble.right") {
                        Button { showingMeetingChat = true } label: {
                            Text(L("이 회의로 대화하기", "Chat about this"))
                                .frame(maxWidth: .infinity, minHeight: 50)
                                .contentShape(Capsule())
                        }
                        .buttonStyle(.plain)
                    }

                    ParticipantsCard(
                        participants: participants(names: model.speakerNames, emails: model.emailsByName),
                        speakerNames: model.speakerNames,
                        sessionStart: session.createdAt,
                        sessionEnd: session.createdAt.addingTimeInterval(max(session.duration, 60)),
                        onSaveSpeaker: saveSpeaker(oldName:newName:email:),
                        onAddParticipantOnly: addParticipantOnly(name:email:),
                        onEditPlannedParticipant: editPlannedParticipant(id:name:email:),
                        onRemovePlannedParticipant: { id in
                            session.participants.removeAll { $0.id == id }
                            session.touch()
                            try? modelContext.save()
                        },
                        isFetching: calendarIsLoading,
                        calendarError: calendarError,
                        suggestedEvent: calendarEvent,
                        onFetchCalendar: { Task { await loadCalendarAttendees() } },
                        onConnectCalendar: calendarNeedsConnection ? { showingCalendarConnections = true } : nil
                    )
                    #if DEBUG && targetEnvironment(simulator)
                    .id("preview-participants")
                    #endif

                    PrivateMeetingCopiesView(session: session).analyticsPrivate()
                    Color.clear.frame(height: 1).id("transcript")
                    // Only the transcript is long enough to need a lazy stack.
                    LazyVStack(alignment: .leading, spacing: 12) {
                        transcriptSection(model: model).analyticsPrivate()
                    }
                    }
                }
                .frame(maxWidth: 408, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.top, 12)
                .padding(.bottom, 40)
                .frame(maxWidth: .infinity)
            }
            #if DEBUG && targetEnvironment(simulator)
            .task {
                if UserDefaults.standard.bool(forKey: "arcaMeetingChatPreview") {
                    showingMeetingChat = true
                }
                if let card = UserDefaults.standard.string(forKey: "arcaRecordingCardPreview") {
                    try? await Task.sleep(for: .milliseconds(400))
                    proxy.scrollTo("preview-\(card)", anchor: .top)
                }
            }
            #endif
        }
        .scrollContentBackground(.hidden)
        .background { ArcaBackground() }
        .foregroundStyle(ArcaTheme.ink)
        .tint(ArcaTheme.link)
        .toolbar(.hidden, for: .navigationBar)
        .navigationBarBackButtonHidden()
        .safeAreaInset(edge: .top, spacing: 0) {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) {
                    if let onClose { onClose() } else { dismiss() }
                }
            } center: {
                ArcaHeaderTitlePill(title: displayTitle)
            } trailing: {
                Menu {
                    Button { resummarize() } label: {
                        Label(L("다시 요약하기", "Summarize again"), systemImage: "arrow.clockwise.circle")
                    }
                    .disabled(isResummarizing || session.segments.isEmpty)
                    resplitButton
                    if FinalPassRunner.canTranscribeAgain(session) {
                        Button { transcribeAgain() } label: {
                            // The one way such audio leaves this device, so it says so.
                            Label(FinalPassRunner.staysOnDevice(session)
                                  ? L("클라우드에서 정확하게 다시 받아쓰기", "Transcribe again in the cloud")
                                  : L("정확하게 다시 받아쓰기", "Transcribe again"),
                                  systemImage: "arrow.trianglehead.2.clockwise")
                        }
                    }
                    Button { copyTranscript() } label: {
                        Label(L("받아쓰기 복사하기", "Copy transcript"), systemImage: "doc.on.doc")
                    }
                    .disabled(session.segments.isEmpty)
                    if let audioURL = shareableAudioURL {
                        ShareLink(item: audioURL) {
                            Label(L("녹음 파일 공유", "Share recording file"), systemImage: "waveform")
                        }
                    }
                    if let files = exportCache.files(for: session), !session.segments.isEmpty {
                        ShareLink(item: files.markdown) {
                            Label(L("마크다운으로 내보내기 (.md)", "Export as Markdown (.md)"), systemImage: "doc.richtext")
                        }
                        ShareLink(item: files.plainText) {
                            Label(L("텍스트로 내보내기 (.txt)", "Export as text (.txt)"), systemImage: "doc.plaintext")
                        }
                    }
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.system(size: 20, weight: .medium))
                        .foregroundStyle(ArcaTheme.ink)
                        .frame(width: 43, height: 43)
                        .arcaGlass(radius: 21.5)
                }
                .accessibilityLabel(L("더 보기", "More"))
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 4)
            .frame(maxWidth: .infinity)
            .background(ArcaTheme.bg)
        }
        .navigationTitle(displayTitle)
        .task(id: session.id) {
            guard !SidebarFixtureMode.isActive, ComposioCalendarReader.fromArcaConfig() != nil else { return }
            await loadCalendarAttendees()
        }
        .sheet(isPresented: $showingCalendarConnections, onDismiss: {
            Task { await loadCalendarAttendees() }
        }) {
            ProfileConnectionsSheet()
        }
        .sheet(item: $draftToReview) { reference in
            SessionDraftReview(taskID: reference.id) { draftToReview = nil }
        }
        #if DEBUG && targetEnvironment(simulator)
        .task(id: pendingTasks.map(\.uid)) {
            guard ProcessInfo.processInfo.arguments.contains("-arcaLibraryOpenDraftReview"),
                  !previewDraftPresented,
                  let task = LibraryPendingDrafts.tasks(for: session, from: pendingTasks).first else { return }
            previewDraftPresented = true
            draftToReview = DraftReference(id: task.uid)
        }
        #endif
        .sheet(isPresented: $showingMeetingChat) {
            MeetingChatSheet(session: session)
        }
        .alert(L("다시 요약하지 못했어요", "Couldn't summarize again"), isPresented: Binding(
            get: { resummarizeError != nil },
            set: { if !$0 { resummarizeError = nil } }
        )) {
            Button(L("확인", "OK")) { resummarizeError = nil }
        } message: {
            Text(resummarizeError ?? "")
        }
        .sheet(isPresented: $showingEmailSheet) {
            if let notes = meetingNotes {
                // Recomputed here on purpose: the sheet opens rarely and the
                // model built in `body` isn't in scope inside the closure.
                let sheetModel = makeTranscriptModel()
                EmailMinutesSheet(
                    session: session,
                    notes: notes,
                    participants: participants(names: sheetModel.speakerNames,
                                               emails: sheetModel.emailsByName),
                    fallbackRecipient: AccountDefaults.string("summaryEmailRecipient") ?? "",
                    calendarCandidates: calendarEvent?.attendees ?? [],
                    calendarIsLoading: calendarIsLoading,
                    calendarError: calendarError
                )
            }
        }
    }

    private var shareableAudioURL: URL? {
        let files = playback.files(for: audioSource) ?? []
        for channel in [CaptureChannel.mixed, .microphone, .systemAudio] {
            if let file = files.first(where: {
                $0.asset.channel == channel && FileManager.default.fileExists(atPath: $0.url.path)
            }) {
                return file.url
            }
        }
        return nil
    }

    private func loadCalendarAttendees() async {
        guard !calendarIsLoading else { return }
        calendarEvent = nil
        calendarError = nil
        calendarNeedsConnection = false
        calendarIsLoading = true
        defer { calendarIsLoading = false }

        var reader = ComposioCalendarReader.fromArcaConfig()
        if reader == nil, calendarHub.isConfigured {
            let accountID = AccountStore.currentAccountId()
            await calendarHub.refresh(includingIdentities: false)
            guard !Task.isCancelled, AccountStore.currentAccountId() == accountID else { return }
            if calendarHub.lastError != nil {
                calendarError = L("캘린더 연결을 확인하지 못했어요. 다시 시도해 주세요.",
                                  "Couldn’t check the calendar connection. Try again.")
                return
            }
            if let account = calendarHub.accounts["GOOGLECALENDAR"], let key = ArcaCloud.composioKey {
                reader = ComposioCalendarReader(apiKey: key,
                    userId: ArcaCloud.composioUserId ?? ArcaConfig.composioUserId(), connectedAccountId: account)
            }
        }
        guard let reader else {
            calendarNeedsConnection = true
            calendarError = L("설정의 연결된 앱에서 Google Calendar를 연결해 주세요.",
                              "Connect Google Calendar under Connected apps in Settings.")
            return
        }
        let start = session.createdAt
        let end = start.addingTimeInterval(max(session.duration, 60))
        do {
            let events = try await reader.eventsOverlapping(start: start, end: end)
            guard !Task.isCancelled else { return }
            let matches = events.filter {
                !$0.attendees.isEmpty && CalendarOverlapScorer.overlapSeconds(event: $0, start: start, end: end) > 0
            }
            if matches.count == 1 {
                calendarEvent = matches.first
            } else {
                calendarError = L("녹음과 겹치는 일정에서 참석자를 특정하지 못했어요.",
                                  "Couldn't identify attendees from a single overlapping event.")
            }
        } catch {
            if !Task.isCancelled {
                calendarError = L("캘린더 참석자를 불러오지 못했어요. 다시 시도해 주세요.",
                                  "Couldn’t load calendar attendees. Try again.")
            }
        }
    }


    private func draftSource(for task: TodoTask) -> String? {
        guard let data = session.note?.actionItemsJSON,
              let items = try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data),
              let item = items.first(where: { $0.todoTaskUID == task.uid.uuidString }),
              let name = item.assigneeName?.trimmingCharacters(in: .whitespacesAndNewlines),
              !name.isEmpty else { return nil }
        if MeetingDelegation.isMine(name) {
            return L("약속하신 내용을 바탕으로 후속 초안을 작성했어요.", "I drafted the follow-up from your commitment.")
        }
        return L("\(name)의 약속을 바탕으로 후속 초안을 작성했어요.",
                 "I drafted the follow-up from \(name)'s commitment.")
    }

    private var recordingDateLine: String {
        let locale = Locale(identifier: L("ko_KR", "en_US"))
        let time = session.createdAt.formatted(.dateTime.hour().minute().locale(locale))
        let date = Calendar.current.isDateInToday(session.createdAt)
            ? L("오늘", "Today")
            : session.createdAt.formatted(.dateTime.year().month(.abbreviated).day().locale(locale))
        let seconds = Int(max(0, session.duration))
        let length = seconds >= 60
            ? L("\(seconds / 60)분", "\(seconds / 60) min")
            : L("\(seconds)초", "\(seconds) sec")
        return "\(date) \(time) · \(length)"
    }

    private var header: some View {
        VStack(spacing: 4) {
            Text(displayTitle)
                .arcaTypography(size: 22, lineHeight: 28, weight: .semibold, tracking: -0.22)
                .foregroundStyle(ArcaTheme.ink)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
                .accessibilityAddTraits(.isHeader)
            Text(recordingDateLine)
                .arcaTypography(size: 12, lineHeight: 18)
                .foregroundStyle(ArcaTheme.mute)
            if session.source == .macMeeting {
                Label(session.meetingApp.map { L("영상 통화 · \($0)", "Video call · \($0)") }
                      ?? L("영상 통화", "Video call"), systemImage: "video.fill")
                    .arcaText(.caption)
                    .foregroundStyle(ArcaTheme.dim)
            }
        }
        .frame(maxWidth: .infinity)
    }


    @ViewBuilder private var actionRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) { actionChips }.fixedSize()
        }
    }

    @ViewBuilder private var actionChips: some View {
        if meetingNotes != nil {
            ShareLink(item: SessionClipboardText.text(for: session, as: .plain)) {
                Label(L("회의록 공유", "Share notes"), systemImage: "square.and.arrow.up")
            }
            .actionChip()
            if let pdf = exportCache.pdf(for: session) {
                ShareLink(item: pdf) {
                    Label("PDF", systemImage: "doc.richtext")
                }
                .actionChip()
            }
            Button { showingEmailSheet = true } label: {
                Label(L("받는 사람", "Recipients"), systemImage: "person.crop.circle")
            }
            .actionChip()
            CopyButton(text: { SessionClipboardText.text(for: session, as: .plain) },
                       title: L("회의록 복사", "Copy notes"))
                .actionChip()
        }
        if !session.segments.isEmpty {
            ShareLink(item: session.transcriptPlainText()) {
                Label(L("전사 공유", "Share transcript"), systemImage: "text.alignleft")
            }
            .actionChip()
            CopyButton(text: { SessionClipboardText.transcript(for: session) },
                       title: L("전사 복사", "Copy transcript"), symbolName: "doc.on.doc")
                .actionChip()
        }
    }


    private var quickSendLabel: String {
        switch quickSend {
        case .idle: return L("바로 보내기", "Send now")
        case .sending: return L("보내는 중", "Sending")
        case .sent: return L("보냈어요", "Sent")
        case .failed: return L("다시 보내기", "Try again")
        }
    }

    /// One tap: the finished note to the owner's own inbox. Same approve
    /// path as everything else (`MeetingShareSend`), so a meeting already
    /// shared from the iPhone isn't mailed again from here.
    private func sendNow() {
        guard let notes = meetingNotes else { return }
        guard let recipient = MeetingShareSend.ownerEmail else {
            quickSend = .failed(L("설정에서 내 메일 주소를 넣어 주세요", "Add your email in Settings"))
            return
        }
        quickSend = .sending
        Task { @MainActor in
            let outcome = await MeetingShareSend.approve(
                session: session, notes: notes, recipients: [recipient], slackChannel: nil, context: modelContext)
            if outcome.alreadySent {
                quickSend = .failed(L("이미 보낸 회의록이에요. 한 회의는 한 번만 보내요.", "These notes were already sent. Each meeting goes out once."))
            } else if let reason = outcome.blocked ?? outcome.saveError {
                quickSend = .failed(reason)
            } else if let receipt = outcome.receipts.first, !receipt.ok {
                quickSend = .failed(receipt.state == .unknown
                    ? L("갔는지 확인이 필요해요. 받은편지함을 먼저 확인해 주세요.", "Couldn't confirm it arrived. Check the inbox first.")
                    : (receipt.error ?? L("보내지 못했어요", "Couldn't send")))
            } else {
                quickSend = .sent
            }
            try? await Task.sleep(for: .seconds(2.5))
            if quickSend == .sent { quickSend = .idle }
        }
    }

    /// Only a complete initial paragraph can move into the summary card.
    static func splitLead(_ markdown: String) -> (lead: String?, rest: String) {
        guard case .paragraph(let first) = MarkdownBlockParser.parse(markdown).first,
              markdown.hasPrefix(first) else { return (nil, markdown) }
        return (first, String(markdown.dropFirst(first.count).drop(while: { $0.isNewline })))
    }

    private func meetingTopics(_ note: SessionNote) -> some View {
        ForEach(Array(note.relayTopics.enumerated()), id: \.offset) { _, topic in
            NoteCard(title: topic.title, icon: "text.alignleft", markdown: topic.body)
        }
    }

    @ViewBuilder
    private func notesSection(onReadTranscript: @escaping () -> Void) -> some View {
        if let note = session.note {
            decisionsCard(onReadTranscript: onReadTranscript)
            pendingDraftCards
            if let summary = note.summaryMarkdown, !summary.isEmpty {
                let parts = Self.splitLead(summary)
                if let lead = parts.lead {
                    ArcaTextBubble {
                        MarkdownText(lead, font: ArcaFont.font(16), tint: ArcaTheme.link)
                    }
                }
                if !parts.rest.isEmpty {
                    NoteCard(title: L("논의", "Discussion"), icon: "text.alignleft", markdown: parts.rest)
                }
            }
            meetingTopics(note)
            if let data = note.actionItemsJSON,
               let items = try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data),
               !items.isEmpty {
                ActionItemsCard(note: note, session: session)
                    #if DEBUG && targetEnvironment(simulator)
                    .id("preview-actions")
                    #endif
            }
            if let enhanced = note.enhancedMarkdown, !enhanced.isEmpty {
                NoteCard(title: L("내 노트 (정리됨)", "My notes (cleaned up)"),
                         icon: "sparkles", markdown: enhanced)
            } else if !note.roughMarkdown.isEmpty {
                NoteCard(title: L("내 노트", "My notes"),
                         icon: "square.and.pencil", markdown: note.roughMarkdown)
            }
        } else if session.state == .ready {
            ArcaTextBubble {
                Text(L("회의록이 아직 없어요. 받아쓰기가 있으면 다시 요약할 수 있어요.",
                       "No notes yet. If a transcript is available, you can summarize it again."))
            }
        }
    }


    @ViewBuilder private func decisionsCard(onReadTranscript: @escaping () -> Void) -> some View {
        if let note = session.note {
            if let data = note.decisionsJSON,
               let decisions = try? JSONDecoder().decode([String].self, from: data),
               !decisions.isEmpty {
                ArcaInfoCard {
                    Label(L("결정", "What you agreed"), systemImage: "checklist")
                        .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    Text(L("결정 \(decisions.count)개", decisions.count == 1 ? "1 decision" : "\(decisions.count) decisions"))
                        .arcaTypography(size: 13, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.dim)
                    ArcaInfoFields {
                        ForEach(Array(decisions.enumerated()), id: \.offset) { index, decision in
                            ArcaInfoField(label: L("결정 \(index + 1)", "Decision \(index + 1)"), value: decision, valueIsMarkdown: true)
                        }
                    }
                    Button(action: onReadTranscript) {
                        Text(L("원문 받아쓰기", "Read the transcript"))
                            .underline()
                            .arcaTypography(size: 15, lineHeight: 20)
                            .foregroundStyle(ArcaTheme.link)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    @ViewBuilder private var pendingDraftCards: some View {
            ForEach(LibraryPendingDrafts.tasks(for: session, from: pendingTasks)) { task in
                if let source = draftSource(for: task) {
                    ArcaTextBubble(joinsNext: true) {
                        Text(source)
                    }
                }
                ArcaActionCard(caption: task.title, symbol: "doc.text") {
                    Button { draftToReview = DraftReference(id: task.uid) } label: {
                        (Text(L("초안 · ", "Draft · ")).foregroundStyle(ArcaTheme.mute)
                            + Text(L("검토하기", "Review")).fontWeight(.medium))
                            .frame(maxWidth: .infinity, minHeight: 50)
                            .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                }
            }
    }

    /// "받아쓰는 중" until words exist, then "정리하는 중" while the notes are written.
    private var processingLine: String {
        if session.state == .recording {
            return L("녹음하는 중이에요", "Recording")
        }
        return session.segments.isEmpty
            ? L("받아쓰는 중이에요. 끝나면 알림을 보내요.", "Transcribing. I'll notify you when it's done.")
            : L("회의록을 정리하는 중이에요. 끝나면 알림을 보내요.", "Writing up the notes. I'll notify you when it's done.")
    }

    /// iOS emits rows into the page's lazy stack; macOS keeps its document spacing.
    @ViewBuilder
    private func transcriptSection(model: TranscriptModel) -> some View {
        if PhoneRelay.shared.hasTranscriptConflict(meeting: session.directoryName) {
            Label(L("Mac과 iPhone의 받아쓰기 변경 사항을 합칠 수 없어요. iPhone의 변경 사항은 아직 동기화되지 않았어요.",
                    "Transcript edits conflict with the Mac copy. Your iPhone edits have not been synced."),
                  systemImage: "exclamationmark.triangle")
                .font(.caption)
                .foregroundStyle(.orange)
        }
        if !model.segments.isEmpty {
            transcriptRows(model: model)
        } else if session.state == .ready {
            // An empty transcript has two very different causes and the user
            // deserves to know which one they're looking at: the recording had
            // nothing in it, or the pass still owes it a transcript. The second
            // one is recoverable, so it gets a button instead of a shrug.
            if let phase = FinalPassStatus.shared.phase(session.directoryName),
               !FinalPassRunner.isStalled(session.directoryName) {
                // The pass is running right now. Saying "no transcript yet,
                // retry" over a live upload is what made the button look dead.
                ContentUnavailableView {
                    Label(L("받아 적는 중이에요", "Transcribing"), systemImage: "waveform")
                } description: {
                    Text(FinalPassStatus.line(for: phase))
                } actions: {
                    if phase == .queued {
                        // Other owed recordings are ahead in the line; the one
                        // the user is looking at is the one they want.
                        Button(L("이 녹음 먼저 받아쓰기", "Do this one first")) {
                            FinalPassRunner.retry(
                                record: session,
                                ownerName: AppServices.shared.ownerName,
                                languageHints: TranscriptionPrefs.languageHints,
                                userInitiated: true)
                        }
                        .buttonStyle(.bordered)
                    } else {
                        ProgressView()
                    }
                }
            } else if session.qualityPassPending || FinalPassRunner.hasRecoverableAudio(session) {

                ContentUnavailableView {
                    Label(L("받아쓰기가 아직 없어요", "No transcript yet"),
                          systemImage: "arrow.trianglehead.2.clockwise")
                } description: {
                    Text(L("오디오는 이 기기에 있어요. 앱을 열어두면 자동으로 다시 받아 적어요. 지금 바로 시작해도 돼요.",
                           "The audio is still on this device. With Arca open it retries on its own, or you can start now."))
                        + Text(verbatim: "\n")
                        + Text(recoveryCostHint)
                } actions: {
                    Button(L("지금 다시 시도하기", "Try again now")) {
                        FinalPassRunner.retry(
                            record: session,
                            ownerName: AppServices.shared.ownerName,
                            languageHints: TranscriptionPrefs.languageHints,
                            userInitiated: true)
                    }
                    .buttonStyle(.borderedProminent)
                }
            } else {
                ContentUnavailableView(L("받아 적은 말이 없어요", "Nothing was transcribed"),
                                       systemImage: "waveform.slash")
            }
        }
    }

    @ViewBuilder
    private func transcriptRows(model: TranscriptModel) -> some View {
        Label(L("원문 받아쓰기", "Transcript"), systemImage: "waveform")
            .arcaText(.headline)

        let source = audioSource
        ForEach(model.segments, id: \.persistentModelID) { segment in
            let start = segment.start
            let channel = CaptureChannel(rawValue: segment.channelRaw) ?? .mixed
            let seek: (() -> Void)? = playback.canSeek(to: start, channel: channel, source: source)
                ? { playback.seek(to: start, channel: channel, source: source) } : nil
            TranscriptRow(
                segment: segment,
                color: model.colorsByKey[segment.speakerKey ?? segment.channelRaw] ?? .secondary,
                email: model.emailsByName[displayName(for: segment).lowercased()],
                speakerNames: model.speakerNames,
                onSaveSpeaker: saveSpeaker(oldName:newName:email:),
                onSeek: seek
            )
        }
    }

    /// How much audio a rebuild would send, shown before the button is pressed.
    ///
    /// Channels are summed rather than showing the meeting's wall-clock length,
    /// because transcription is billed per channel: a 50-minute call with mic and
    /// system audio is 100 minutes of billable audio, and quoting 50 would
    /// understate the cost by half.
    private var recoveryCostHint: String {
        let seconds = FinalPassRunner.billableAudioSeconds([session])
        guard seconds > 0 else { return "" }
        let minutes = max(1, Int((seconds / 60).rounded()))
        guard FinalPassRunner.usesCloud(session) else {
            return L("오디오 약 \(minutes)분을 이 기기에서 무료로 받아써요.",
                     "About \(minutes) min of audio, transcribed on this device for free.")
        }
        return L("다시 받아쓸 오디오는 약 \(minutes)분이에요. 채널별로 합산해 과금돼요.",
                 "About \(minutes) min of audio to transcribe again. Each channel is billed.")
    }

    private func displayName(for segment: StoredSegment) -> String {
        segment.relaySpeakerName ?? segment.speakerKey ?? (segment.channelRaw == "microphone" ? L("나", "Me") : L("상대", "Other"))
    }

    private var resplitButton: some View {
        Button { resplitSpeakers() } label: {
            Label(isResplitting ? L("화자를 나누는 중이에요", "Splitting speakers")
                                : L("화자 다시 나누기", "Redo speakers"),
                  systemImage: "person.2.wave.2")
        }
        .disabled(isResplitting || isResummarizing || session.segments.isEmpty)
    }

    /// Reruns voice separation over the saved audio. The words stay; who
    /// said them, and lines both channels heard, are redone.
    private func resplitSpeakers() {
        guard !isResplitting else { return }
        isResplitting = true
        Task { @MainActor in
            defer { isResplitting = false }
            do {
                let outcome = try await FinalPassRunner.resplitSpeakers(
                    session, ownerName: ownerName.isEmpty ? "Me" : ownerName)
            } catch {
                resummarizeError = error.localizedDescription
            }
        }
    }

    private func resummarize() {
        guard !isResummarizing else { return }
        guard let summarizer = EngineFactory.summarizer() else {
            resummarizeError = L("설정에서 Anthropic이나 OpenAI 키를 넣어주세요.", "Add an Anthropic or OpenAI key in Settings.")
            return
        }
        isResummarizing = true
        Task { @MainActor in
            defer { isResummarizing = false }
            do {
                _ = try await SessionResummarizer.resummarize(session, using: summarizer)
                FinalPassRunner.rememberNotes(of: session)
            } catch {
                resummarizeError = error.localizedDescription
            }
        }
    }

    private func transcribeAgain() {
        FinalPassRunner.transcribeAgain(session, ownerName: AppServices.shared.ownerName,
                                        languageHints: TranscriptionPrefs.languageHints)
    }

    private func copyTranscript() {
        let text = session.transcriptPlainText()
        UIPasteboard.general.string = text
    }

    private func renameSpeaker(oldName: String, newName: String) {
        for segment in session.segments where displayName(for: segment) == oldName {
            if segment.relaySpeakerName != nil {
                segment.relaySpeakerName = newName
            } else {
                segment.speakerKey = newName
            }
        }
        if let note = session.note,
           let data = note.actionItemsJSON,
           var items = try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: data) {
            var changed = false
            for index in items.indices where items[index].assigneeName == oldName {
                items[index].assigneeName = newName
                changed = true
            }
            if changed {
                note.actionItemsJSON = try? JSONEncoder().encode(items)
            }
        }

    }

    private func saveSpeaker(oldName: String, newName: String, email: String?) {
        let trimmedName = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedEmail = email?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedName.isEmpty else { return }
        renameSpeaker(oldName: oldName, newName: trimmedName)

        let record = speakerRecords.first {
            $0.name.caseInsensitiveCompare(oldName) == .orderedSame
                || $0.name.caseInsensitiveCompare(trimmedName) == .orderedSame
        } ?? SpeakerRecord(name: trimmedName, colorHex: SessionSpeakerStyle.hexColor(for: trimmedName))
        record.name = trimmedName
        record.colorHex = record.colorHex.isEmpty ? SessionSpeakerStyle.hexColor(for: trimmedName) : record.colorHex
        record.email = trimmedEmail?.isEmpty == false ? trimmedEmail : nil
        if record.modelContext == nil {
            modelContext.insert(record)
        }

        session.touch()
        try? modelContext.save()
        linkSpeakerToPerson(name: trimmedName, email: record.email)
    }

    /// docs/ARCA-PEOPLE.md §6 step 4: a speaker named with an email becomes
    /// (or matches) a person in ARCA Brain, with this meeting as an encounter.
    /// Name-only speakers are not sent — with no identity the server could not
    /// tell this 김철수 from last week's, and each meeting would mint another
    /// row. Fire-and-forget: the local rename already happened.
    private func linkSpeakerToPerson(name: String, email: String?) {
        guard let email, !email.isEmpty, PeopleClient.isAvailable else { return }
        let ref = session.directoryName
        let at = session.createdAt
        Task.detached {
            _ = await PeopleClient.linkSpeaker(name: name, email: email, meetingRef: ref, meetingAt: at)
        }
    }

    private func addParticipantOnly(name: String, email: String) {
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedEmail = email.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedName.isEmpty, !trimmedEmail.isEmpty else { return }
        let attendee = CalendarAttendeeInfo(email: trimmedEmail, displayName: trimmedName)
        if !participantOnlyAttendees.contains(attendee) {
            participantOnlyAttendees.append(attendee)
        }

        let record = speakerRecords.first {
            $0.email?.caseInsensitiveCompare(trimmedEmail) == .orderedSame
                || $0.name.caseInsensitiveCompare(trimmedName) == .orderedSame
        } ?? SpeakerRecord(name: trimmedName, colorHex: SessionSpeakerStyle.hexColor(for: trimmedName))
        record.name = trimmedName
        record.colorHex = record.colorHex.isEmpty ? SessionSpeakerStyle.hexColor(for: trimmedName) : record.colorHex
        record.email = trimmedEmail
        if record.modelContext == nil {
            modelContext.insert(record)
        }
        session.touch()
        try? modelContext.save()
    }
}

/// `ShareLink` needs a URL up front and `Menu` builds its content whenever the
/// view body runs, so the temp files are written once per transcript version
/// instead of on every redraw — a two-hour meeting is a few hundred KB.
@MainActor
private final class TranscriptExportCache {
    private var key: String?
    private var cached: (markdown: URL, plainText: URL)?

    func files(for session: RecordingSession) -> (markdown: URL, plainText: URL)? {
        let currentKey = "\(session.title)|\(session.segments.count)|\(session.updatedAt.timeIntervalSince1970)"
        if currentKey == key, let cached { return cached }

        let directory = FileManager.default.temporaryDirectory
        let stem = session.transcriptFileStem
        let markdown = directory.appendingPathComponent("\(stem).md")
        let plainText = directory.appendingPathComponent("\(stem).txt")
        do {
            try session.transcriptMarkdown().write(to: markdown, atomically: true, encoding: .utf8)
            try session.transcriptPlainText().write(to: plainText, atomically: true, encoding: .utf8)
        } catch {
            return nil
        }
        key = currentKey
        cached = (markdown, plainText)
        return cached
    }

    private var pdfKey = ""
    private var cachedPDF: URL?

    /// The notes PDF, rebuilt only when the session changes — not on every render.
    func pdf(for session: RecordingSession) -> URL? {
        let currentKey = "\(session.title)|\(session.updatedAt.timeIntervalSince1970)|\(session.note?.summaryMarkdown?.count ?? 0)"
        if currentKey == pdfKey { return cachedPDF }
        pdfKey = currentKey
        cachedPDF = SessionClipboardText.pdf(for: session)
        return cachedPDF
    }
}

private struct NoteCard: View {
    let title: String
    let icon: String
    let markdown: String

    var body: some View {
        ArcaInfoCard {
            Label(title, systemImage: icon)
                .arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
            MarkdownText(markdown, font: ArcaFont.font(16), tint: ArcaTheme.link)
                .arcaText(.document)
        }
    }
}

private struct TranscriptRow: View {
    let segment: StoredSegment
    let color: Color
    let email: String?
    let speakerNames: [String]
    let onSaveSpeaker: (String, String, String?) -> Void
    var onSeek: (() -> Void)? = nil

    @State private var editRequest: SpeakerEditRequest?
    @State private var hoveringSpeaker = false

    private var speakerName: String {
        segment.relaySpeakerName ?? segment.speakerKey ?? (segment.channelRaw == "microphone" ? L("나", "Me") : L("상대", "Other"))
    }

    private var transcriptSpacing: CGFloat {
        2
    }

    private var speakerSpacing: CGFloat {
        6
    }

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            VStack(alignment: .leading, spacing: transcriptSpacing) {
                HStack(spacing: speakerSpacing) {
                    Circle().fill(color).frame(width: 8, height: 8)
                    Button {
                        editRequest = SpeakerEditRequest(
                            mode: .existing(oldName: speakerName),
                            name: speakerName,
                            email: email ?? "",
                            selectedSpeakerName: speakerName
                        )
                    } label: {
                        Text(speakerName)
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(color)
                            .underline(hoveringSpeaker, color: color)
                    }
                    .buttonStyle(.arcaPress)
                    .accessibilityIdentifier("transcript-speaker")
                    .popover(item: $editRequest) { request in
                        SpeakerAssignmentPopover(
                            request: request,
                            speakerNames: speakerNames,
                            onCancel: { editRequest = nil },
                            onSave: { updated in
                                let email = updated.email.trimmingCharacters(in: .whitespacesAndNewlines)
                                onSaveSpeaker(speakerName, updated.name, email.isEmpty ? nil : email)
                                editRequest = nil
                            }
                        )
                        .frame(minWidth: 320)
                        .padding()
                        .presentationCompactAdaptation(.sheet)
                    }
                    timestamp
                    if !segment.isFinal {
                        Text(L("실시간", "Live"))
                            .font(.caption)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(.quaternary, in: Capsule())
                    }
                }
                transcriptText
            }
            Spacer(minLength: 0)
        }
    }

    @ViewBuilder private var transcriptText: some View {
        let text = Text(segment.text)
            .arcaText(.document)
            .textSelection(.enabled)
        if let onSeek {
            // A simple tap seeks; long presses and selection drags still belong to the text.
            text.simultaneousGesture(TapGesture().onEnded { onSeek() })
        } else {
            text
        }
    }

    @ViewBuilder private var timestamp: some View {
        let time = segment.start.isFinite && segment.start >= 0
            ? Duration.seconds(segment.start).formatted(.time(pattern: .minuteSecond)) : "–"
        if let onSeek {
            Button(action: onSeek) {
                HStack(spacing: 3) {
                    Image(systemName: "waveform").font(.caption)
                    timestampText(time)
                }
                .foregroundStyle(ArcaTheme.link)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L("\(time) 위치로 이동", "Seek to \(time)"))
        } else {
            timestampText(time).foregroundStyle(ArcaTheme.mute)
        }
    }

    private func timestampText(_ time: String) -> some View {
        Text(time)
        .font(.caption.monospacedDigit())
    }
}

private struct EmailMinutesSheet: View {
    let session: RecordingSession
    let notes: MeetingNotes
    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var modelContext
    @State private var selected: Set<String>
    @State private var extraEmails = ""
    @State private var isSending = false
    @State private var results: [EmailSendResult] = []
    @State private var errorMessage: String?

    private let options: [EmailRecipientOption]
    @State private var showingContactPicker = false
    @State private var showingGmailConnections = false
    @State private var gmailNeedsConnection = false
    @State private var contactEmails: [String] = []
    @State private var contactPhones: [String] = []
    private let calendarIsLoading: Bool
    private let calendarError: String?
    @Environment(\.openURL) private var openURL

    init(session: RecordingSession, notes: MeetingNotes,
         participants: [SessionParticipant], fallbackRecipient: String,
         calendarCandidates: [CalendarAttendeeInfo], calendarIsLoading: Bool,
         calendarError: String?) {
        self.session = session
        self.notes = notes
        self.calendarIsLoading = calendarIsLoading
        self.calendarError = calendarError
        var seen = Set<String>()
        var options = participants.compactMap { participant -> EmailRecipientOption? in
            guard let email = participant.email?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !email.isEmpty, seen.insert(email.lowercased()).inserted else { return nil }
            return EmailRecipientOption(name: participant.name, email: email, isFallback: false)
        }
        for attendee in calendarCandidates {
            let email = attendee.email.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !email.isEmpty, seen.insert(email.lowercased()).inserted else { continue }
            options.append(EmailRecipientOption(
                name: attendee.displayName ?? email, email: email, isFallback: false, isCalendar: true))
        }
        let fallback = fallbackRecipient.trimmingCharacters(in: .whitespacesAndNewlines)
        if !fallback.isEmpty,
           !options.contains(where: { $0.email.caseInsensitiveCompare(fallback) == .orderedSame }) {
            options.append(EmailRecipientOption(name: L("요약 받는 메일", "Summary email"),
                                               email: fallback, isFallback: true))
        }
        self.options = options
        _selected = State(initialValue: [])
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                HStack {
                    Label(L("회의록 보내기", "Email the notes"), systemImage: "envelope.fill")
                        .font(.headline)
                    Spacer()
                    Button(L("닫기", "Close")) { dismiss() }
                }

                if calendarIsLoading {
                    ProgressView(L("캘린더 참석자 찾는 중", "Finding calendar attendees"))
                        .font(.callout)
                } else if let calendarError {
                    Text(calendarError)
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }

                if options.isEmpty {
                    Text(L("메일 주소가 있는 참가자가 없어요. 아래에 직접 넣을 수 있어요.",
                           "No participants have an email. Add one below."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                } else {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(options) { option in
                            Toggle(isOn: Binding(
                                get: { selected.contains(option.email) },
                                set: { isOn in
                                    if isOn { selected.insert(option.email) }
                                    else { selected.remove(option.email) }
                                }
                            )) {
                                HStack(spacing: 8) {
                                    Text(option.name)
                                    Text(option.email)
                                        .foregroundStyle(.secondary)
                                    if option.isCalendar {
                                        Image(systemName: "calendar")
                                            .accessibilityLabel(L("캘린더 초대", "Calendar invite"))
                                    }
                                    if option.isFallback {
                                        Text(L("기본", "Default"))
                                            .font(.caption)
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 2)
                                            .background(.quaternary, in: Capsule())
                                    }
                                }
                            }
                        }
                    }
                }

                Button {
                    showingContactPicker = true
                } label: {
                    Label(L("연락처에서 고르기", "Choose from Contacts"), systemImage: "person.crop.circle")
                }
                ForEach(contactPhones, id: \.self) { phone in
                    if let url = URL(string: "tel:" + phone) {
                        Button {
                            openURL(url)
                        } label: {
                            Label(L("\(phone)에 전화", "Call \(phone)"), systemImage: "phone")
                        }
                    }
                }
                ForEach(contactEmails, id: \.self) { email in
                    Button(email) {
                        let separator = extraEmails.isEmpty ? "" : ", "
                        extraEmails += separator + email
                        contactEmails = []
                    }
                }

                TextField(L("메일 주소 더 넣기 (쉼표로 구분)", "More emails (separate with commas)"),
                          text: $extraEmails)
                    .textFieldStyle(.roundedBorder)

                if !results.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(results) { result in
                            HStack(spacing: 8) {
                                Image(systemName: result.success ? "checkmark.circle.fill" : "xmark.circle.fill")
                                    .foregroundStyle(result.success ? .green : .orange)
                                Text(result.recipient)
                                    .font(.caption)
                                if let error = result.errorDescription, !result.success {
                                    Text(error)
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                        .lineLimit(2)
                                }
                            }
                        }
                    }
                }

                if let errorMessage {
                    Text(errorMessage)
                        .font(.caption)
                        .foregroundStyle(.orange)
                }

                if gmailNeedsConnection {
                    Button(L("Gmail 연결하기", "Connect Gmail")) { showingGmailConnections = true }
                        .foregroundStyle(ArcaTheme.link)
                }

                HStack {
                    Spacer()
                    Button(L("취소", "Cancel")) { dismiss() }
                        .disabled(isSending)
                    Button {
                        send()
                    } label: {
                        if isSending {
                            ProgressView()
                                .controlSize(.small)
                        } else {
                            Text(L("보내기", "Send"))
                        }
                    }
                    .keyboardShortcut(.defaultAction)
                    .disabled(isSending || recipients.isEmpty)
                }
            }
            .padding()
        }
        .sheet(isPresented: $showingGmailConnections) {
            ProfileConnectionsSheet()
        }
        .sheet(isPresented: $showingContactPicker) {
            MeetingContactPicker(onPick: { contact in
                contactEmails = Array(Set(contact.emailAddresses.map { $0.value as String })).sorted()
                let phones = contact.phoneNumbers.map { entry in
                    entry.value.stringValue.filter { $0 == "+" || ("0"..."9").contains($0) }
                }
                contactPhones = Array(Set(phones.filter { $0.contains(where: \.isNumber) })).sorted()
            }, onFinish: {
                showingContactPicker = false
            })
        }
    }

    private var recipients: [String] {
        let extra = extraEmails
            .split(separator: ",")
            .map(String.init)
        return ComposioEmailSender.normalizedRecipients(Array(selected) + extra)
    }

    /// Same claim, ledger and relay check as the approve card: a meeting
    /// goes out once, whichever screen or device sends it.
    private func send() {
        errorMessage = nil
        results = []
        gmailNeedsConnection = false
        isSending = true
        let targetRecipients = recipients
        Task { @MainActor in
            let outcome = await MeetingShareSend.approve(
                session: session, notes: notes, recipients: targetRecipients, slackChannel: nil, context: modelContext)
            isSending = false
            let gmailMissing = ComposioEmailSender.EmailError.gmailNotConnected.localizedDescription
            let needsGmail = outcome.blocked == gmailMissing || outcome.failed.contains { $0.error == gmailMissing }
            gmailNeedsConnection = needsGmail
            if outcome.alreadySent {
                errorMessage = L("이미 보낸 회의록이에요. 한 회의는 한 번만 보내요.", "These notes were already sent. Each meeting goes out once.")
            } else if needsGmail {
                errorMessage = gmailMissing
            } else if outcome.saveError != nil {
                errorMessage = L("보낸 기록을 저장하지 못했어요. 다시 보내기 전에 받은편지함을 확인해 주세요.",
                                 "Couldn’t save the send status. Check the inbox before sending again.")
            } else if outcome.blocked != nil {
                errorMessage = L("메일을 보내지 못했어요. 받는 사람과 연결 상태를 확인해 주세요.",
                                 "Couldn’t send the email. Check the recipients and your connection.")
            }
            results = outcome.receipts.map { receipt in
                let message: String?
                if receipt.ok || receipt.error == gmailMissing {
                    message = nil
                } else if receipt.state == .unknown {
                    message = L("받은편지함에서 메일이 갔는지 확인해 주세요.", "Check the inbox to see whether it arrived.")
                } else {
                    message = L("보내지 못했어요. 다시 시도해 주세요.", "Couldn’t send. Try again.")
                }
                return EmailSendResult(recipient: receipt.target, success: receipt.ok, errorDescription: message)
            }
        }
    }
}

private struct EmailRecipientOption: Identifiable {
    var id: String { email.lowercased() }
    var name: String
    var email: String
    var isFallback: Bool
    var isCalendar = false
}

private struct MeetingContactPicker: UIViewControllerRepresentable {
    let onPick: (CNContact) -> Void
    let onFinish: () -> Void

    func makeUIViewController(context: Context) -> CNContactPickerViewController {
        let picker = CNContactPickerViewController()
        picker.delegate = context.coordinator
        picker.predicateForEnablingContact = NSPredicate(
            format: "emailAddresses.@count > 0 OR phoneNumbers.@count > 0")
        return picker
    }

    func updateUIViewController(_ controller: CNContactPickerViewController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(picker: self) }

    @MainActor
    final class Coordinator: NSObject, @preconcurrency CNContactPickerDelegate {
        let picker: MeetingContactPicker

        init(picker: MeetingContactPicker) { self.picker = picker }

        func contactPicker(_ controller: CNContactPickerViewController, didSelect contact: CNContact) {
            picker.onPick(contact)
            picker.onFinish()
        }

        func contactPickerDidCancel(_ controller: CNContactPickerViewController) {
            picker.onFinish()
        }
    }
}


/// Keeps note actions at their natural width inside the horizontal action row.
private struct ActionChipModifier: ViewModifier {
    func body(content: Content) -> some View {
        content
            .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
            .lineLimit(1)
            .padding(.horizontal, 12).padding(.vertical, 6)
            .background(ArcaTheme.surface2, in: Capsule())
            .overlay(Capsule().strokeBorder(ArcaTheme.line, lineWidth: 1))
            .foregroundStyle(ArcaTheme.ink)
            .buttonStyle(.arcaPress)
            .fixedSize()
    }
}

private extension View {
    func actionChip() -> some View { modifier(ActionChipModifier()) }
}


#if DEBUG
@MainActor
enum LibraryCraftPreviews {
    /// Explicit DEBUG launch fixtures; never used by normal recording flows.
    static func seed(in context: ModelContext) -> RecordingSession {
        let directoryName = "crafted-notes-preview"
        var descriptor = FetchDescriptor<RecordingSession>(
            predicate: #Predicate { $0.directoryName == directoryName })
        descriptor.fetchLimit = 1
        if let existing = (try? context.fetch(descriptor))?.first {
            return existing
        }
        let session = RecordingSession(
            title: L("투자사 미팅", "Investor call"), source: .voiceMemo,
            directoryName: directoryName,
            createdAt: Date(timeIntervalSince1970: 1_794_441_600))
        #if targetEnvironment(simulator)
        if UserDefaults.standard.bool(forKey: "arcaRecordingLongTitlePreview") {
            session.title = L("가상의 주니퍼 프로젝트 회의에서 논의한 다음 분기 제품 계획과 고객 인터뷰 결과 및 후속 작업 담당자 확인",
                              "Fictional Juniper project meeting about next quarter product plans, customer interview findings, and the owners of every follow-up action")
        }
        #endif
        session.state = .ready
        session.duration = 18 * 60 + 42
        let note = SessionNote()
        note.summaryMarkdown = L(
            "계약서 초안은 금요일까지 검토하고, 통화 후 회의 요약과 수정한 자료를 보내기로 했어요.",
            "The contract draft will be reviewed by Friday. The recap and revised deck will follow the call.")
        note.decisionsJSON = try? JSONEncoder().encode([
            L("김 대표가 금요일까지 계약서 초안을 검토해요.", "Kim reviews the contract draft by Friday."),
            L("민이 통화 후 회의 요약과 수정한 자료를 보내요.", "Min sends the recap and revised deck after the call.")
        ])
        note.actionItemsJSON = try? JSONEncoder().encode([
            MeetingNotes.ActionItem(
                text: L("계약서 초안 검토", "Review the contract draft"),
                assigneeName: L("김 대표", "Kim")),
            MeetingNotes.ActionItem(
                text: L("회의 요약과 수정한 자료 보내기", "Send the recap and revised deck"),
                assigneeName: L("민", "Min"))
        ])
        session.note = note
        session.segments = [
            StoredSegment(
                text: L("계약서 초안은 금요일까지 검토할게요.", "I'll review the contract draft by Friday."),
                start: 872, end: 878, channel: .microphone,
                speakerKey: L("김 대표", "Kim"), isFinal: true),
            StoredSegment(
                text: L("통화가 끝나면 회의 요약과 수정한 자료를 보낼게요.", "I'll send the recap and revised deck after the call."),
                start: 880, end: 887, channel: .microphone,
                speakerKey: L("민", "Min"), isFinal: true)
        ]
        context.insert(session)
        try? context.save()
        return session
    }

    #if targetEnvironment(simulator)
    static func seedTranscriptSeek(in context: ModelContext) throws -> RecordingSession {
        let directoryName = "fixture-recorded-meeting"
        let existing = FetchDescriptor<RecordingSession>(
            predicate: #Predicate { $0.directoryName == directoryName })
        if let session = try context.fetch(existing).first { return session }

        try SessionPaths.resetTranscriptSeekFixture()
        let session = RecordingSession(title: "Fictional recorded meeting", source: .voiceMemo,
                                       directoryName: directoryName)
        session.state = .ready
        session.duration = 65
        let directory = SessionPaths.directory(for: session.directoryName)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        for (channel, seconds) in [(CaptureChannel.systemAudio, 8), (.microphone, 65)] {
            let filename = "\(channel.rawValue).caf"
            try SessionAudioWaveformFixture.writeFixture(to: directory.appendingPathComponent(filename),
                                                        duration: seconds, level: 0)
            session.audioAssets.append(AudioAsset(channel: channel,
                relativePath: "\(session.directoryName)/\(filename)", duration: Double(seconds)))
        }
        // Long enough that seeking a late turn requires scrolling the player offscreen.
        session.segments = (0..<18).map { index in
            let start = Double(index * 3)
            return StoredSegment(text: "Fictional transcript segment \(index).", start: start,
                                 end: start + 1, channel: index == 13 ? .systemAudio : .microphone,
                                 speakerKey: index == 2 ? "Fictional speaker for segment two" : "Fixture speaker",
                                 isFinal: true)
        }
        context.insert(session)

        let missing = RecordingSession(title: "Fictional remote meeting", source: .voiceMemo,
                                       directoryName: "fixture-remote-meeting")
        missing.state = .ready
        missing.duration = 65
        missing.audioAssets = [AudioAsset(channel: .microphone,
            relativePath: "\(missing.directoryName)/microphone.caf", duration: 65)]
        missing.segments = [StoredSegment(text: "Fictional remote transcript.", start: 24, end: 25,
                                          channel: .microphone, isFinal: true)]
        context.insert(missing)
        try context.save()
        return session
    }
    #endif

    static func seedDraft(in context: ModelContext, assignee: String = "Juniper") -> RecordingSession {
        let directoryName = "phase-d-fictional-juniper"
        let descriptor = FetchDescriptor<RecordingSession>(predicate: #Predicate { $0.directoryName == directoryName })
        if let existing = (try? context.fetch(descriptor))?.first { return existing }
        let session = RecordingSession(title: "Juniper project review", source: .voiceMemo,
                                       directoryName: directoryName)
        session.state = .ready
        session.duration = 18 * 60 + 42
        let note = SessionNote()
        note.summaryMarkdown = "Juniper will send Rowan the fictional project recap."
        note.decisionsJSON = try? JSONEncoder().encode(["Review the fictional project recap on Friday."])
        let task = TodoTask(title: "Review the fictional follow-up", actionKind: .send,
                            source: "meeting:\(directoryName)")
        task.state = .needsUser
        task.resultMarkdown = "DEBUG fixture: the fictional recap is ready for review. Nothing has been sent."
        note.actionItemsJSON = try? JSONEncoder().encode([
            MeetingNotes.ActionItem(text: "Prepare the fictional recap", assigneeName: assignee,
                                    todoTaskUID: task.uid.uuidString)
        ])
        session.note = note
        context.insert(session)
        context.insert(task)
        try? context.save()
        return session
    }

    static func addAudio(to session: RecordingSession, deleted: Bool) throws {
        let directory = SessionPaths.directory(for: session.directoryName)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let filename = "waveform-debug.caf"
        let url = directory.appendingPathComponent(filename)
        if deleted {
            session.audioAssets = []
        } else {
            try SessionAudioWaveformFixture.writeFixture(to: url)
            session.duration = 1
            session.audioAssets = [AudioAsset(channel: .microphone,
                relativePath: "\(session.directoryName)/\(filename)", duration: 1)]
        }
    }


}
#endif


private struct SessionDraftReview: View {
    @Query private var tasks: [TodoTask]
    let onSent: () -> Void
    #if DEBUG && targetEnvironment(simulator)
    @Environment(\.modelContext) private var context
    #endif

    init(taskID: UUID, onSent: @escaping () -> Void) {
        _tasks = Query(filter: #Predicate<TodoTask> { $0.uid == taskID })
        self.onSent = onSent
    }

    var body: some View {
        Group {
            if let task = tasks.first {
                ActionsReviewScreen(subject: .task(task)) { _ in onSent() }
            } else {
                ChatUnavailableView()
            }
        }
        #if DEBUG && targetEnvironment(simulator)
        .task {
            if ProcessInfo.processInfo.arguments.contains("-arcaLibraryDeleteDraft"), let task = tasks.first {
                context.delete(task)
                try? context.save()
            }
        }
        #endif
    }
}
