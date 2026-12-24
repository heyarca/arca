import SwiftUI
import SwiftData
import ArcaVoiceKit

struct SessionListView: View {
    @Binding var selection: RecordingSession?
    var embedded = false
    var searchText = ""
    var isSearching = false
    @State private var summarySearch = MarkdownSearchIndex<PersistentIdentifier>()
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" })
    private var pendingTasks: [TodoTask]
    @Environment(\.modelContext) private var modelContext
    @Query(sort: \RecordingSession.createdAt, order: .reverse)
    private var sessions: [RecordingSession]

    // Fetch one extra row so the oldest page needs no separate count query.
    init(selection: Binding<RecordingSession?>, embedded: Bool = false, searchText: String = "",
         isSearching: Bool = false, pageSize: Int = 50, loadMore: (() -> Void)? = nil) {
        _selection = selection
        self.embedded = embedded
        self.searchText = searchText
        self.isSearching = isSearching
        self.pageSize = pageSize
        self.loadMore = loadMore
        var request = FetchDescriptor<RecordingSession>(sortBy: [SortDescriptor(\.createdAt, order: .reverse)])
        if searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && loadMore != nil {
            request.fetchLimit = pageSize + 1
        }
        _sessions = Query(request)
    }

    private let pageSize: Int
    private let loadMore: (() -> Void)?


    private var filteredSessions: [RecordingSession] {
        sessions.filter { Self.matches($0, query: searchText) }
    }

    #if DEBUG && targetEnvironment(simulator)
    @MainActor
    static func seedWarningsPreview(in context: ModelContext) {
        do {
            for silent in [false, true] {
                let directoryName = warningPreviewDirectory(silent: silent)
                if try warningPreviewRecord(silent: silent, in: context) == nil {
                    let session = RecordingSession(
                        title: silent ? "Fictional silent recording" : "Fictional recoverable recording",
                        source: .voiceMemo, directoryName: directoryName)
                    session.state = .ready
                    try LibraryCraftPreviews.addAudio(to: session, deleted: false)
                    if silent, let asset = session.audioAssets.first {
                        let url = SessionPaths.resolve(relativePath: asset.relativePath)
                        let bytes = (try FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int) ?? 0
                        // Synthetic file metadata exercises the silence detector without capturing audio.
                        session.duration = max(3, Double(bytes) * 8 / 4_000)
                        asset.duration = session.duration
                        let note = SessionNote()
                        note.summaryMarkdown = "A fictional recording for checking sound warnings and deletion in the Library."
                        session.note = note
                    }
                    session.processingError = silent
                        ? "녹음에 소리가 전혀 들어오지 않았어요. 맥의 입력 장치가 가상 장치(BlackHole·Zoom/Teams 오디오 등)로 잡혀 있었을 가능성이 커요 — 시스템 설정 › 사운드 › 입력을 확인해주세요. 이 녹음은 복구할 수 없어요."
                        : "Fictional unrelated processing error."
                    assert(silent ? FinalPassRunner.isDigitallySilent(session) : FinalPassRunner.hasRecoverableAudio(session))
                    context.insert(session)
                }
            }
            try context.save()
        } catch {
            print("Library warning fixture failed: \(error)")
        }
    }

    @MainActor
    static func warningPreviewRecord(silent: Bool, in context: ModelContext) throws -> RecordingSession? {
        let directoryName = warningPreviewDirectory(silent: silent)
        let query = FetchDescriptor<RecordingSession>(predicate: #Predicate { $0.directoryName == directoryName })
        return try context.fetch(query).first
    }

    private static func warningPreviewDirectory(silent: Bool) -> String {
        silent ? "fixture-silent-warning" : "fixture-recovery-warning"
    }
    #endif

    static func matches(_ session: RecordingSession, query: String) -> Bool {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if query.isEmpty || SessionTitle.display(session.title, createdAt: session.createdAt).localizedStandardContains(query) {
            return true
        }
        guard let summary = session.note?.summaryMarkdown else { return false }
        let text = String(MarkdownInlineParser.compact(summary, allowsLinks: false).characters)
        return text.localizedStandardContains(query)
    }


    private static func hasSilentError(_ session: RecordingSession) -> Bool {
        session.processingError.map(SessionRecovery.isStoredSilentRecordingError) == true && session.segments.isEmpty
    }

    static func shortDuration(_ seconds: TimeInterval) -> String {
        LibraryDuration.short(seconds, korean: ArcaLanguageResolver.isKorean)
    }

    var body: some View {
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
        let hasMore = query.isEmpty && loadMore != nil && sessions.count > pageSize
        let visible = hasMore ? Array(sessions.prefix(pageSize)) : sessions
        let results = summarySearch.filter(visible, query: query, id: \.persistentModelID, title: {
            SessionTitle.display($0.title, createdAt: $0.createdAt)
        }, markdown: { $0.note?.summaryMarkdown })
        let work = SearchWork(sessionIDs: query.isEmpty ? [] : sessions.map(\.persistentModelID), pending: results.pending)
        embeddedList(results.matches, isSearchPending: !work.pending.isEmpty)
            .task(id: work) { await projectSearchSummaries(work) }
        if hasMore, let loadMore {
            Button(L("이전 녹음 더 보기", "Show older recordings"), action: loadMore)
        }
    }

    private struct SearchWork: Equatable, Sendable {
        let sessionIDs: [PersistentIdentifier]
        let pending: [MarkdownSearchIndex<PersistentIdentifier>.Pending]
    }

    @MainActor
    private func projectSearchSummaries(_ work: SearchWork) async {
        guard !Task.isCancelled else { return }
        summarySearch.retain(work.sessionIDs)
        guard !work.pending.isEmpty else { return }
        let worker = Task.detached(priority: .userInitiated) {
            try MarkdownSearchIndex<PersistentIdentifier>.project(work.pending)
        }
        let projected = await withTaskCancellationHandler {
            try? await worker.value
        } onCancel: {
            worker.cancel()
        }
        guard let projected, !Task.isCancelled else { return }
        summarySearch.merge(projected)
    }

    private func embeddedList(_ filteredSessions: [RecordingSession], isSearchPending: Bool = false) -> some View {
        LazyVStack(alignment: .leading, spacing: 12) {
            if sessions.isEmpty {
                ArcaInfoCard {
                    Text(L("녹음하면 여기에 회의록이 생겨요", "Record something and your notes show up here"))
                        .arcaText(.body).foregroundStyle(ArcaTheme.dim)
                    Button(L("녹음하기", "Record")) { AppServices.shared.startRecording() }
                        .foregroundStyle(ArcaTheme.o1)
                }
            }
            if isSearchPending && filteredSessions.isEmpty {
                ProgressView()
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
            } else if !sessions.isEmpty && filteredSessions.isEmpty {
                ArcaInfoCard {
                    Text(L("검색 결과가 없어요", "No matching recordings"))
                        .arcaText(.headline)
                    Text(L("다른 제목이나 요약으로 검색해 주세요.", "Try another title or a word from the summary."))
                        .arcaText(.body).foregroundStyle(ArcaTheme.mute)
                }
            }
            ForEach(Self.days(filteredSessions), id: \.day) { group in
                HStack {
                    if Calendar.current.isDateInToday(group.day) {
                        Text(L("오늘", "Today"))
                    } else {
                        Text(group.day, format: .dateTime.month().day().weekday(.wide))
                    }
                    Spacer()
                    Text(L("\(group.items.count)개", "\(group.items.count)"))
                }
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .monospacedDigit()
                .foregroundStyle(ArcaTheme.dim)
                .padding(.horizontal, 8)
                .padding(.bottom, 2)
                .accessibilityAddTraits(.isHeader)
                ArcaListCard {
                    ForEach(group.items) { session in
                        Button { selection = session } label: {
                            ArcaListRow(height: 58, showsSeparator: session.id != group.items.last?.id) {
                                row(session, silent: Self.hasSilentError(session)).frame(maxWidth: .infinity, alignment: .leading)
                            }
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }


    private struct DayGroup { let day: Date; var items: [RecordingSession] }

    /// Newest day first; sessions already arrive newest-first from the query.
    private static func days(_ sessions: [RecordingSession]) -> [DayGroup] {
        let cal = Calendar.current
        var out: [DayGroup] = []
        for session in sessions {
            let day = cal.startOfDay(for: session.createdAt)
            if out.last?.day == day {
                out[out.count - 1].items.append(session)
            } else {
                out.append(DayGroup(day: day, items: [session]))
            }
        }
        return out
    }

    private func delete(_ session: RecordingSession) {
        let accountID = ArcaVoiceApp.activeAccountId
        guard AccountStore.currentAccountId() == accountID else { return }
        FinalPassRunner.cancel(deleting: session.directoryName)
        MeetingLibrarySync.recordLocalDeletion(session.directoryName, accountID: accountID)
        if selection?.persistentModelID == session.persistentModelID { selection = nil }
        try? FileManager.default.removeItem(at: SessionPaths.directory(for: session.directoryName))
        modelContext.delete(session)
        // The audio is already gone. Until the store saves by itself, some seconds
        // later, closing the app would bring the row back with nothing behind it.
        try? modelContext.save()
    }

    /// The compact renderer projects the whole summary before the row's line cap.
    private static func excerpt(_ session: RecordingSession) -> String? {
        guard let summary = session.note?.summaryMarkdown, !summary.isEmpty else { return nil }
        return summary
    }

    private func row(_ session: RecordingSession, silent: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(SessionTitle.display(session.title, createdAt: session.createdAt))
                    .arcaText(.headline)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(1)
                if !LibraryPendingDrafts.tasks(for: session, from: pendingTasks).isEmpty {
                    Spacer(minLength: 0)
                    HStack(spacing: 4) {
                        Circle().fill(ArcaTheme.ember).frame(width: 5, height: 5)
                        Text(L("초안 준비됨", "Draft ready"))
                            .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                    }
                    .foregroundStyle(ArcaTheme.o1)
                }
            }
            if !silent, let excerpt = Self.excerpt(session) {
                MarkdownInlineText(excerpt, allowsLinks: false)
                    .font(ArcaFont.font(13))
                    .lineSpacing(2)
                    .foregroundStyle(ArcaTheme.mute)
                    .lineLimit(1)
            }
            HStack(spacing: 6) {
                if session.source == .macMeeting {
                    Image(systemName: "video")
                } else if session.source == .watchMemo {
                    Image(systemName: "applewatch")
                } else if session.source == .dayLog {
                    Image(systemName: "sun.horizon")
                } else if session.duration <= 0 {
                    Image(systemName: "doc.text")
                } else {
                    Image(systemName: "mic")
                }
                Text(session.createdAt, format: .dateTime.hour().minute())
                if session.duration > 0, !silent {
                    Text("·")
                    Text(Self.shortDuration(session.duration))
                }
                if let app = session.meetingApp {
                    Text("·")
                    BrandMark.meetingApp(app, size: 14)
                    Text(app)
                }
                if !silent { LibraryAudioChip(session: session).padding(.leading, 2) }
                if !silent { LibraryPassLabel(session: session) }
            }
            .font(ArcaFont.font(12, weight: .medium))
            .monospacedDigit()
            .foregroundStyle(ArcaTheme.mute)
            .padding(.top, 3)
        }
        .padding(.vertical, 13)
        // The empty part of a row opens it too, and brings up its menu.
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        // Copy without opening the record — the library is where you go
        // when you already know which note you want.
        .contextMenu {
            Button {
                ArcaClipboard.copy(SessionClipboardText.markdown(for: session))
            } label: {
                Label(L("회의록 복사", "Copy notes"), systemImage: "doc.on.doc")
            }
            Button {
                ArcaClipboard.copy(SessionClipboardText.transcript(for: session))
            } label: {
                Label(L("받아쓰기 복사", "Copy transcript"), systemImage: "text.alignleft")
            }
            .disabled(session.segments.isEmpty)
            ItemLinkCopyButton(kind: .note, id: session.directoryName)
            Button(role: .destructive) { delete(session) } label: {
                Label(L("삭제", "Delete"), systemImage: "trash")
            }
        }
    }

}

/// Where a recording without notes stands. Its own view, so a chunk that
/// finishes redraws one label and not the whole list.
private struct LibraryPassLabel: View {
    let session: RecordingSession

    var body: some View {
        if let label = FinalPassStatus.libraryLabel(for: session) {
            Circle().fill(ArcaTheme.ember).frame(width: 6, height: 6).padding(.leading, 4)
            ShimmerText(text: label, font: ArcaFont.font(12, weight: .medium),
                        base: ArcaTheme.o1, highlight: ArcaTheme.ink)
                .accessibilityIdentifier("library-pass-status")
        }
    }
}

struct LibraryRecordingWarnings: View, Equatable {
    let revision: Int
    nonisolated static func == (lhs: Self, rhs: Self) -> Bool { lhs.revision == rhs.revision }

    @Environment(\.modelContext) private var modelContext
    @State private var warnings = FinalPassRunner.LibraryWarnings()
    @State private var engine: TranscriptionEngine = .localFree
    @State private var hasFinalPassKey = false
    @State private var saveRevision = 0
    @State private var held: (count: Int, seconds: Double) = (0, 0)
    @State private var confirmsBacklog = false

    var body: some View {
        notices
            .onReceive(NotificationCenter.default.publisher(for: FinalPassRunner.backlogHoldChanged)) { _ in
                saveRevision += 1
            }
            .onReceive(NotificationCenter.default.publisher(for: ModelContext.didSave)) { notification in
                guard let context = notification.object as? ModelContext,
                      context.container === modelContext.container else { return }
                saveRevision += 1
            }
            .task(id: [revision, saveRevision]) {
                guard revision > 0 else { return }
                held = FinalPassRunner.heldBacklog(context: modelContext)
                let container = modelContext.container
                let root = SessionPaths.sessionsRoot
                let worker = Task.detached(priority: .utility) {
                    try FinalPassRunner.libraryWarnings(in: container, audioRoot: root)
                }
                let updated = await withTaskCancellationHandler {
                    try? await worker.value
                } onCancel: { worker.cancel() }
                guard let updated, !Task.isCancelled else { return }
                if updated.recoverableCount > 0 {
                    // The engine a rebuild uses, which for recordings made
                    // "on this device" isn't always today's.
                    engine = updated.onDeviceCount == updated.recoverableCount ? .localFree : EngineFactory.transcriptionEngine
                    hasFinalPassKey = engine == .localFree && EngineFactory.hasFinalPassKey
                }
                warnings = updated
            }
    }

    @ViewBuilder private var notices: some View {
        if held.count > 0 || warnings.recoverableCount > 0 || warnings.silentCount > 0 {
            VStack(alignment: .leading, spacing: 12) {
                if held.count > 0 {
                    backlogBanner
                } else if warnings.recoverableCount > 0 {
                    let seconds = warnings.billableSeconds + (engine == .localFree ? warnings.onDeviceSeconds : 0)
                    let minutes = max(1, Int((seconds / 60).rounded()))
                    recoveryBanner(count: warnings.recoverableCount, minutes: minutes, engine: engine,
                                   someStayHere: engine != .localFree && warnings.onDeviceCount > 0,
                                   hasFinalPassKey: hasFinalPassKey, modelContext: modelContext)
                }
                if warnings.silentCount > 0 {
                    let count = warnings.silentCount
                    VStack(alignment: .leading, spacing: 6) {
                        Label(L("소리가 녹음되지 않은 녹음 \(count)개", count == 1 ? "1 recording has no sound" : "\(count) recordings have no sound"),
                              systemImage: "speaker.slash")
                            .arcaText(.headline)
                        Text(FinalPassRunner.silentRecordingMessage)
                            .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                            .accessibilityIdentifier("library-silent-recording-guidance")
                    }
                }
            }
            .padding(.bottom, 12)
        }
    }

    private var backlogBanner: some View {
        let amount = Self.length(held.seconds)
        return VStack(alignment: .leading, spacing: 8) {
            Label(L("예전 녹음 \(held.count)개가 받아쓰기를 기다려요",
                    held.count == 1 ? "1 older recording is waiting to be transcribed" : "\(held.count) older recordings are waiting to be transcribed"),
                  systemImage: "tray.full")
                .arcaText(.headline)
            Text(L("합쳐서 약 \(amount)이에요. 클라우드로 보내면 비용이 들어서, 허락하기 전에는 보내지 않아요. 하나씩 보내려면 그 녹음을 열어 주세요.",
                   "About \(amount) in all. Sending them to the cloud costs money, so nothing is sent until you say so. To send just one, open that recording."))
                .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                .fixedSize(horizontal: false, vertical: true)
            Button { confirmsBacklog = true } label: {
                ArcaInsetPill { Text(L("모두 받아쓰기", "Transcribe all")) }.contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("library-backlog-transcribe-all")
        }
        .confirmationDialog(L("녹음 약 \(amount)을 클라우드로 보낼까요?", "Send about \(amount) of recordings to the cloud?"),
                            isPresented: $confirmsBacklog, titleVisibility: .visible) {
            Button(L("모두 보내기", "Send all")) {
                FinalPassRunner.releaseBacklog(context: modelContext, ownerName: AppServices.shared.ownerName,
                                               languageHints: TranscriptionPrefs.languageHints)
            }
            Button(L("나중에", "Not now"), role: .cancel) {}
        } message: {
            Text(L("받아쓰기와 정리에 비용이 들고, 채널마다 따로 계산해요. 이번 달 한도를 넘는 녹음은 다음 달에 이어서 해요.",
                   "Transcripts and notes are billed, each channel separately. Recordings over this month's limit continue next month."))
        }
    }

    static func length(_ seconds: Double) -> String {
        let minutes = max(1, Int((seconds / 60).rounded()))
        guard minutes >= 60 else { return L("\(minutes)분", "\(minutes) min") }
        let hours = Int((seconds / 3600).rounded())
        return L("\(hours)시간", hours == 1 ? "1 hour" : "\(hours) hours")
    }
}

/// Quotes the estimated audio minutes, then leaves the rebuild decision to the user.
@MainActor
private func recoveryBanner(count: Int, minutes: Int, engine: TranscriptionEngine, someStayHere: Bool,
                            hasFinalPassKey: Bool, modelContext: ModelContext) -> some View {
    return VStack(alignment: .leading, spacing: 8) {
        Label(L("받아쓰기가 빠진 녹음 \(count)개가 있어요. 오디오는 남아 있어요",
                count == 1 ? "1 recording has no transcript. The audio is still here" : "\(count) recordings have no transcript. The audio is still here"),
              systemImage: "arrow.trianglehead.2.clockwise")
            .font(.headline)

        // The cost sentence changes with the engine, because "about 400
        // minutes" means something very different when it's free.
        Text(engine == .localFree
             ? L("오디오 약 \(minutes)분을 이 기기에서 다시 받아써요. 무료이고 인터넷이 없어도 돼요. 시간이 조금 걸려요.",
                 "About \(minutes) min of audio, transcribed again on this device. Free, works offline. It takes a while.")
             : L("오디오 약 \(minutes)분을 클라우드로 보내요. 채널을 합친 시간만큼 요금이 나가요.",
                 "About \(minutes) min of audio goes to the cloud. You're billed for all channels combined.")
                + (someStayHere ? L(" '기기에서'를 고르고 녹음한 것은 이 기기에서 무료로 받아써요.",
                                    " Recordings made with \"On this device\" are transcribed here for free.") : ""))
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)

        HStack(spacing: 8) {
            Button(engine == .localFree
                   ? L("무료로 모두 복구하기", "Rebuild all for free")
                   : L("모두 복구하기", "Rebuild all")) {
                FinalPassRunner.recoverAll(
                    context: modelContext,
                    ownerName: AppServices.shared.ownerName,
                    languageHints: TranscriptionPrefs.languageHints)
            }
            .buttonStyle(.borderedProminent)

            if engine == .localFree, hasFinalPassKey {
                Button(L("클라우드에서 화자 구분해서 복구하기 (유료)", "Rebuild with speakers in the cloud (paid)")) {
                    FinalPassRunner.recoverAll(
                        context: modelContext,
                        ownerName: AppServices.shared.ownerName,
                        languageHints: TranscriptionPrefs.languageHints,
                        engine: .cloudDiarized)
                }
            }
        }
    }
    .padding(.vertical, 6)
    .selectionDisabled()
}

@MainActor
enum LibraryPendingDrafts {
    static func tasks(for session: RecordingSession, from tasks: [TodoTask]) -> [TodoTask] {
        guard !tasks.isEmpty else { return [] }
        let items = session.note?.actionItemsJSON.flatMap {
            try? JSONDecoder().decode([MeetingNotes.ActionItem].self, from: $0)
        } ?? []
        let linkedIDs = Set(items.compactMap(\.todoTaskUID))
        return tasks.filter { task in
            (task.sourceRaw == "meeting:\(session.directoryName)" || linkedIDs.contains(task.uid.uuidString))
                && task.state == .needsUser
                && [.draft, .send, .broad].contains(task.actionKind)
                && !(task.resultMarkdown ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
    }
}

/// What the recording's own page says when nothing was captured. Nothing
/// in the Library: the row simply has no duration.
enum SilentRecordingCopy {
    static var line: String { L("소리가 녹음되지 않았어요", "No sound was recorded") }
}
