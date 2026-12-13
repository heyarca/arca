import SwiftUI
import SwiftData
import ArcaVoiceKit

struct SessionListView: View {
    @Binding var selection: RecordingSession?
    var embedded = false
    var searchText = ""
    var isSearching = false
    #if os(macOS)
    @Binding var showRecorder: Bool
    @FocusState private var listFocused: Bool
    @State private var peopleDirectory = LibraryPeopleDirectory.shared
    @State private var cardCache = LibraryCardCache()
    @Environment(RecordingCoordinator.self) private var coordinator
    #endif
    #if os(iOS)
    @State private var summarySearch = MarkdownSearchIndex<PersistentIdentifier>()
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" })
    private var pendingTasks: [TodoTask]
    #endif
    @Environment(\.modelContext) private var modelContext
    @Query(sort: \RecordingSession.createdAt, order: .reverse)
    private var sessions: [RecordingSession]

    #if os(iOS)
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
    #else
    init(selection: Binding<RecordingSession?>, embedded: Bool = false,
         searchText: String = "", isSearching: Bool = false,
         showRecorder: Binding<Bool> = .constant(false)) {
        self._selection = selection
        self.embedded = embedded
        self.searchText = searchText
        self.isSearching = isSearching
        self._showRecorder = showRecorder
    }
    #endif

    #if DEBUG && os(macOS)
    static func previewMarkdownRow(_ session: RecordingSession) -> some View {
        SessionListView(selection: .constant(nil)).macRow(session)
    }
    #endif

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

    #if os(macOS)
    /// Recordings whose transcript is missing while their audio is still here.
    /// Recomputed on each render off the query, so it clears itself as the
    /// rebuilds land instead of needing its own invalidation.
    private var recoverable: [RecordingSession] {
        sessions
            .filter { $0.state != .recording && $0.state != .processing }
            .filter { $0.segments.isEmpty }
            .filter(FinalPassRunner.hasRecoverableAudio)
    }

    /// Recordings that captured nothing at all — not recoverable, so they get
    /// an explanation instead of a rebuild button.
    private var silent: [RecordingSession] {
        sessions.filter(FinalPassRunner.isDigitallySilent)
    }
    #endif

    private static func hasSilentError(_ session: RecordingSession) -> Bool {
        session.processingError.map(SessionRecovery.isStoredSilentRecordingError) == true && session.segments.isEmpty
    }

    static func shortDuration(_ seconds: TimeInterval) -> String {
        LibraryDuration.short(seconds, korean: ArcaLanguageResolver.isKorean)
    }

    var body: some View {
        #if os(macOS)
        if embedded {
            embeddedList(filteredSessions)
        } else {
            macList
        }
        #else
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
        #endif
    }

    #if os(iOS)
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
    #endif

    private func embeddedList(_ filteredSessions: [RecordingSession], isSearchPending: Bool = false) -> some View {
        LazyVStack(alignment: .leading, spacing: 12) {
            #if os(macOS)
            if !recoverable.isEmpty { embeddedRecoveryBanner }
            if !silent.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Label(L("소리가 녹음되지 않은 녹음 \(silent.count)개", silent.count == 1 ? "1 recording has no sound" : "\(silent.count) recordings have no sound"),
                          systemImage: "speaker.slash")
                        .arcaText(.headline)
                    Text(FinalPassRunner.silentRecordingMessage)
                        .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                        .accessibilityIdentifier("library-silent-recording-guidance")
                }
            }
            #endif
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

    #if os(macOS)
    private var hasLiveRecording: Bool { coordinator.phase != .idle }

    private var macSessions: [RecordingSession] {
        filteredSessions.filter { $0.directoryName != coordinator.activeDirectoryName }
    }

    private var macGroups: [DayGroup] {
        var groups = Self.days(macSessions)
        if hasLiveRecording && !groups.contains(where: { Calendar.current.isDateInToday($0.day) }) {
            groups.insert(DayGroup(day: Calendar.current.startOfDay(for: .now), items: []), at: 0)
        }
        return groups
    }

    private var macList: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    if !recoverable.isEmpty { embeddedRecoveryBanner }
                    if sessions.isEmpty && !hasLiveRecording {
                        ArcaInfoCard {
                            Text(L("녹음하면 여기에 회의록이 생겨요", "Record something and your notes show up here"))
                                .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                            Button { AppServices.shared.startRecording() } label: {
                                ArcaInsetPill { Text(L("녹음하기", "Record")) }
                            }
                            .buttonStyle(.plain)
                            .arcaInteractiveCursor()
                            .accessibilityLabel(L("녹음하기", "Record"))
                        }
                    } else if macSessions.isEmpty && !hasLiveRecording {
                        Text(L("검색 결과가 없어요", "No matching recordings"))
                            .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.mute).padding(12)
                    }
                    ForEach(macGroups, id: \.day) { group in
                        VStack(spacing: 8) {
                            HStack {
                                Text(macDayTitle(group.day))
                                Spacer()
                                Text("\(group.items.count + (hasLiveRecording && Calendar.current.isDateInToday(group.day) ? 1 : 0))")
                                    .monospacedDigit()
                            }
                            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                            .foregroundStyle(ArcaTheme.mute).padding(.horizontal, 8)
                            .frame(height: 16)
                            .accessibilityAddTraits(.isHeader)
                            VStack(spacing: 2) {
                                if hasLiveRecording && Calendar.current.isDateInToday(group.day) { macLiveRow }
                                ForEach(group.items) { session in
                                    macRow(session, silent: Self.hasSilentError(session))
                                        .id(session.persistentModelID)
                                }
                            }
                            .padding(.horizontal, 6).padding(.vertical, 7)
                            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollIndicators(.hidden)
            .focusable()
            .focused($listFocused)
            .focusEffectDisabled()
            .onMoveCommand { direction in
                guard !macSessions.isEmpty else { return }
                let index = macSessions.firstIndex { $0.id == selection?.id }
                if direction == .down {
                    selection = macSessions[min((index ?? -1) + 1, macSessions.count - 1)]
                    showRecorder = false
                } else if direction == .up {
                    selection = macSessions[max((index ?? 1) - 1, 0)]
                    showRecorder = false
                }
            }
            .onDeleteCommand {
                if let selection, filteredSessions.contains(where: { $0.persistentModelID == selection.persistentModelID }) {
                    delete(selection)
                }
            }
            .onChange(of: selection?.persistentModelID) { _, selectedID in
                if let selectedID { proxy.scrollTo(selectedID) }
            }
            .task { await peopleDirectory.loadIfNeeded() }
        .onChange(of: sessions.map(\.id)) { _, ids in cardCache.retain(sessionIDs: Set(ids)) }
        }
    }

    private func macDayTitle(_ day: Date) -> String {
        if Calendar.current.isDateInToday(day) { return L("오늘", "Today") }
        if Calendar.current.isDateInYesterday(day) { return L("어제", "Yesterday") }
        return day.formatted(.dateTime.month().day().weekday(.wide))
    }

    private var macLiveRow: some View {
        Button {
            listFocused = true
            selection = nil
            showRecorder = true
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Circle().fill(ArcaTheme.ember).frame(width: 7, height: 7)
                    Text(L("녹음 중", "Recording now"))
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                        .lineLimit(1).frame(height: 20, alignment: .top)
                }
                .foregroundStyle(ArcaTheme.ink)
                Text(coordinator.phase == .stopping
                     ? L("녹음을 저장하고 있어요.", "Finishing up.")
                     : coordinator.captureHealth == .capturing
                        ? L("실시간으로 받아쓰고 있어요.", "Live transcript is running.")
                        : L("녹음이 일시 중지되었어요.", "Recording is paused."))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim).lineLimit(1)
                    .frame(height: 18)
                HStack(spacing: 6) {
                    Image(systemName: "mic").font(.system(size: 13)).frame(height: 14)
                    Group {
                        if coordinator.captureHealth != .capturing {
                            Text(verbatim: "\(L("일시 중지", "Paused")) · \(L("이 Mac", "This Mac"))")
                        } else if let startedAt = coordinator.startedAt {
                            Text("\(Text(startedAt, style: .timer).monospacedDigit()) · \(L("이 Mac", "This Mac"))")
                        } else {
                            Text(L("이 Mac", "This Mac"))
                        }
                    }
                    .lineLimit(1).fixedSize()
                }
                .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                .frame(height: 16, alignment: .bottom)
                .foregroundStyle(ArcaTheme.mute).padding(.top, 3)
            }
            .modifier(MacLibraryRowSurface(selected: showRecorder || selection == nil))
        }
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
    }

    private func macRow(_ session: RecordingSession, silent: Bool = false) -> some View {
        Button {
            selection = session
            showRecorder = false
            listFocused = true
        } label: {
            let card = cardCache.card(for: session, index: peopleDirectory.index,
                                      ownerName: RecordingCoordinator.ownerName, ownerEmails: peopleDirectory.ownerEmails)
            let lead = card.lead
            let people = card.people
            HStack(alignment: .top, spacing: 10) {
                LibraryTopicTile(topic: card.topic, capture: macCapture(session))
                VStack(alignment: .leading, spacing: 2) {
                    Text(card.title)
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                        .foregroundStyle(ArcaTheme.ink).lineLimit(1).frame(height: 20, alignment: .top)
                    if !silent, lead != nil || card.summary?.isEmpty == false {
                        Group {
                            if let lead { Text(verbatim: lead) }
                            else if let summary = card.summary { MarkdownInlineText(summary, allowsLinks: false) }
                        }.arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.dim).lineLimit(3).truncationMode(.tail)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    HStack(alignment: .bottom, spacing: 6) {
                        Image(systemName: macSourceSymbol(session)).font(.system(size: 13)).frame(height: 14)
                        // Faces take the row's right edge; the source app goes before the time does.
                        ViewThatFits(in: .horizontal) {
                            Text(macMetadata(session, silent: silent)).lineLimit(1).fixedSize()
                            Text(macMetadata(session, includesSource: false, silent: silent)).lineLimit(1).fixedSize()
                            Text(session.createdAt, format: .dateTime.hour().minute()).lineLimit(1).fixedSize()
                        }
                        if !silent { LibraryAudioChip(session: session) }
                        Spacer(minLength: 8)
                        if !people.isEmpty { LibraryParticipantStack(people: people) }
                    }
                    .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                    .monospacedDigit()
                    .frame(minHeight: 16, alignment: .bottom)
                    .foregroundStyle(ArcaTheme.mute).padding(.top, 4)
                    if session.state == .processing {
                        HStack(spacing: 4) {
                            Circle().fill(ArcaTheme.ember).frame(width: 6, height: 6)
                            ShimmerText(text: L("정리하는 중이에요", "Writing it up"),
                                        font: ArcaFont.font(12, weight: .medium),
                                        base: ArcaTheme.o1, highlight: ArcaTheme.ink)
                        }
                    }
                }
            }
            .modifier(MacLibraryRowSurface(selected: !showRecorder && selection?.id == session.id))
        }
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
        .contextMenu {
            Button {
                ArcaClipboard.copy(SessionClipboardText.markdown(for: session))
            } label: { Label(L("회의록 복사", "Copy notes"), systemImage: "doc.on.doc") }
            Button {
                ArcaClipboard.copy(SessionClipboardText.transcript(for: session))
            } label: { Label(L("받아쓰기 복사", "Copy transcript"), systemImage: "text.alignleft") }
            .disabled(session.segments.isEmpty)
            ItemLinkCopyButton(kind: .note, id: session.directoryName)
            Button(role: .destructive) { delete(session) } label: {
                Label(L("삭제", "Delete"), systemImage: "trash")
            }
        }
    }

    private func macCapture(_ session: RecordingSession) -> LibraryCard.Capture? {
        LibraryCard.capture(title: session.title, isScreenshot: session.source == .screenshot, isShared: session.source == .shared)
    }

    private func macSourceSymbol(_ session: RecordingSession) -> String {
        if let capture = macCapture(session) { return capture.symbol }
        if session.duration <= 0 { return "doc.text" }
        switch session.source {
        case .macMeeting: return "video"
        case .watchMemo: return "applewatch"
        case .dayLog: return "sunrise"
        default: return "mic"
        }
    }

    private func macMetadata(_ session: RecordingSession, includesSource: Bool = true, silent: Bool = false) -> String {
        let time = session.createdAt.formatted(.dateTime.hour().minute())
        if let capture = macCapture(session) { return "\(time) · \(capture.label)" }
        let duration = session.duration > 0 && !silent ? " · " + Self.shortDuration(session.duration) : ""
        guard includesSource else { return time + duration }
        let source: String
        if let app = session.meetingApp, !app.isEmpty { source = app }
        else {
            switch session.source {
            case .macMeeting: source = L("Mac 회의", "Mac meeting")
            case .watchMemo: source = "Apple Watch"
            case .dayLog: source = L("하루 기록", "Day log")
            default: source = L("음성 메모", "Voice memo")
            }
        }
        return time + duration + " · " + source
    }
    #endif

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
        #if os(iOS)
        let accountID = ArcaVoiceApp.activeAccountId
        guard AccountStore.currentAccountId() == accountID else { return }
        MeetingLibrarySync.recordLocalDeletion(session.directoryName, accountID: accountID)
        #endif
        if selection?.persistentModelID == session.persistentModelID { selection = nil }
        try? FileManager.default.removeItem(at: SessionPaths.directory(for: session.directoryName))
        modelContext.delete(session)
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
                #if os(iOS)
                if !LibraryPendingDrafts.tasks(for: session, from: pendingTasks).isEmpty {
                    Spacer(minLength: 0)
                    HStack(spacing: 4) {
                        Circle().fill(ArcaTheme.ember).frame(width: 5, height: 5)
                        Text(L("초안 준비됨", "Draft ready"))
                            .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                    }
                    .foregroundStyle(ArcaTheme.o1)
                }
                #endif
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
                if session.state == .processing {
                    Circle().fill(ArcaTheme.ember).frame(width: 6, height: 6).padding(.leading, 4)
                    ShimmerText(text: L("정리하는 중이에요", "Writing it up"), font: ArcaFont.font(12, weight: .medium),
                                base: ArcaTheme.o1, highlight: ArcaTheme.ink)
                }
            }
            .font(ArcaFont.font(12, weight: .medium))
            .monospacedDigit()
            .foregroundStyle(ArcaTheme.mute)
            .padding(.top, 3)
        }
        .padding(.vertical, 13)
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

    #if os(macOS)
    private var embeddedRecoveryBanner: some View {
        let records = recoverable
        let minutes = max(1, Int((FinalPassRunner.billableAudioSeconds(records) / 60).rounded()))
        let engine = EngineFactory.transcriptionEngine
        return recoveryBanner(count: records.count, minutes: minutes, engine: engine,
                              hasFinalPassKey: engine == .localFree && EngineFactory.hasFinalPassKey,
                              modelContext: modelContext)
    }

    #endif
}

#if os(iOS)
struct LibraryRecordingWarnings: View, Equatable {
    let revision: Int
    nonisolated static func == (lhs: Self, rhs: Self) -> Bool { lhs.revision == rhs.revision }

    @Environment(\.modelContext) private var modelContext
    @State private var warnings = FinalPassRunner.LibraryWarnings()
    @State private var engine: TranscriptionEngine = .localFree
    @State private var hasFinalPassKey = false
    @State private var saveRevision = 0

    var body: some View {
        notices
            .onReceive(NotificationCenter.default.publisher(for: ModelContext.didSave)) { notification in
                guard let context = notification.object as? ModelContext,
                      context.container === modelContext.container else { return }
                saveRevision += 1
            }
            .task(id: [revision, saveRevision]) {
                guard revision > 0 else { return }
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
                    engine = EngineFactory.transcriptionEngine
                    hasFinalPassKey = engine == .localFree && EngineFactory.hasFinalPassKey
                }
                warnings = updated
            }
    }

    @ViewBuilder private var notices: some View {
        if warnings.recoverableCount > 0 || warnings.silentCount > 0 {
            VStack(alignment: .leading, spacing: 12) {
                if warnings.recoverableCount > 0 {
                    let minutes = max(1, Int((warnings.billableSeconds / 60).rounded()))
                    recoveryBanner(count: warnings.recoverableCount, minutes: minutes, engine: engine,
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
}
#endif

/// Quotes the estimated audio minutes, then leaves the rebuild decision to the user.
@MainActor
private func recoveryBanner(count: Int, minutes: Int, engine: TranscriptionEngine,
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
                 "About \(minutes) min of audio goes to the cloud. You're billed for all channels combined."))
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
                    languageHints: TranscriptionPrefs.languageHints,
                    engine: engine)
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

#if os(macOS)
/// Offers to rebuild missing transcripts; the caller owns both rebuild actions.
struct MacRecoveryBanner: View {
    let count: Int
    let minutes: Int
    let isLocalFree: Bool
    let offersPaidRebuild: Bool
    let rebuildAll: () -> Void
    let rebuildWithSpeakers: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(L("받아쓰기가 빠진 녹음 \(count)개가 있어요. 오디오는 남아 있어요",
                    count == 1 ? "1 recording has no transcript. The audio is still here" : "\(count) recordings have no transcript. The audio is still here"),
                  systemImage: "arrow.trianglehead.2.clockwise")
                .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                .fixedSize(horizontal: false, vertical: true)

            // The cost sentence changes with the engine, because "about 400
            // minutes" means something very different when it's free.
            Text(isLocalFree
                 ? L("오디오 약 \(minutes)분을 이 기기에서 다시 받아써요. 무료이고 인터넷이 없어도 돼요. 시간이 조금 걸려요.",
                     "About \(minutes) min of audio, transcribed again on this device. Free, works offline. It takes a while.")
                 : L("오디오 약 \(minutes)분을 클라우드로 보내요. 채널을 합친 시간만큼 요금이 나가요.",
                     "About \(minutes) min of audio goes to the cloud. You're billed for all channels combined."))
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.mute)
                .fixedSize(horizontal: false, vertical: true)

            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) { actions }
                VStack(alignment: .leading, spacing: 8) { actions }
            }
        }
        .foregroundStyle(ArcaTheme.ink)
    }

    @ViewBuilder private var actions: some View {
        Button(isLocalFree ? L("무료로 모두 복구하기", "Rebuild all for free") : L("모두 복구하기", "Rebuild all"),
               action: rebuildAll)
            .buttonStyle(MacActionDialogButtonStyle(prominent: true))
            .fixedSize()
        if offersPaidRebuild {
            Button(L("화자 구분해서 복구하기 (유료)", "Rebuild with speakers (paid)"), action: rebuildWithSpeakers)
                .buttonStyle(MacActionDialogButtonStyle())
                .fixedSize()
        }
    }
}

#endif
#if os(iOS) || os(macOS)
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
#endif

/// What the recording's own page says when nothing was captured. Nothing
/// in the Library: the row simply has no duration.
enum SilentRecordingCopy {
    static var line: String { L("소리가 녹음되지 않았어요", "No sound was recorded") }
}
