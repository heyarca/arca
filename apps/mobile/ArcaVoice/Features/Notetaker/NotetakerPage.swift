import SwiftUI
import SwiftData
import ArcaVoiceKit
import UIKit

/// Opens a recording on the notetaker page. The detailed page, with sending and
/// participants, stays one menu item away, and a setting makes it the default.
struct RecordingPage: View {
    static let settingKey = "notetakerPage"

    let session: RecordingSession
    var onClose: (() -> Void)? = nil
    @AppStorage(RecordingPage.settingKey) private var usesNotetaker = true
    @State private var showsDetail = false

    /// Nothing was heard: the detailed page explains that and offers to delete it.
    private var isSilent: Bool {
        session.segments.isEmpty
            && session.processingError.map(SessionRecovery.isStoredSilentRecordingError) == true
    }

    var body: some View {
        if usesNotetaker, !showsDetail, !isSilent {
            NotetakerPage(session: session, onClose: onClose) { showsDetail = true }
        } else {
            SessionDetailView(session: session, onClose: onClose)
        }
    }
}

enum NotetakerTab: Hashable {
    case report, memo, talk

    static var options: [(NotetakerTab, String)] {
        [(.report, L("리포트", "Report")), (.memo, L("내 메모", "My notes")), (.talk, L("대화", "Transcript"))]
    }

    /// `-arcaNotetakerTab memo|talk` opens a page there, for Simulator screenshots.
    static func initial(_ fallback: NotetakerTab) -> NotetakerTab {
        #if DEBUG && targetEnvironment(simulator)
        switch UserDefaults.standard.string(forKey: "arcaNotetakerTab") {
        case "report": return .report
        case "memo": return .memo
        case "talk": return .talk
        default: break
        }
        #endif
        return fallback
    }
}

/// The transcript as people read it: turns, and the voices in them.
struct NotetakerTalk {
    struct Turn: Identifiable {
        let id: PersistentIdentifier
        let speaker: String
        var lines: [StoredSegment]
        var start: TimeInterval { lines[0].start }
        var channel: CaptureChannel { CaptureChannel(rawValue: lines[0].channelRaw) ?? .mixed }
        var text: String { lines.map(\.text).joined(separator: " ") }
    }

    struct Voice: Identifiable {
        let name: String
        var seconds: TimeInterval
        var id: String { name }
    }

    private(set) var turns: [Turn] = []
    /// Most talkative first.
    private(set) var voices: [Voice] = []
    /// In order of first speaking, so people in one meeting never share a colour
    /// until there are more of them than colours. A new name keeps its colour.
    private(set) var colors: [String: Color] = [:]
    private(set) var hasOnlyLiveText = false

    init(_ session: RecordingSession) {
        var seconds: [String: TimeInterval] = [:]
        for line in session.segments.sorted(by: { ($0.start, $0.end) < ($1.start, $1.end) }) {
            let name = session.speakerLabel(for: line)
            seconds[name, default: 0] += max(0, line.end - line.start)
            if colors[name] == nil { colors[name] = ArcaTheme.speakerColors[colors.count % ArcaTheme.speakerColors.count] }
            // A long speech still gets a time to jump to every few lines.
            if let last = turns.last, last.speaker == name, last.lines.count < 8,
               let previous = last.lines.last, previous.channelRaw == line.channelRaw, line.start - previous.end < 20 {
                turns[turns.count - 1].lines.append(line)
            } else {
                turns.append(Turn(id: line.persistentModelID, speaker: name, lines: [line]))
            }
        }
        voices = seconds.map(Voice.init).sorted { ($1.seconds, $0.name) < ($0.seconds, $1.name) }
        hasOnlyLiveText = !session.segments.isEmpty && !session.segments.contains(where: \.isFinal)
    }

    func turn(at time: TimeInterval) -> Turn? { turns.last { $0.start <= time } ?? turns.first }
}

/// One recording on one page: what came out of it, what the user typed, and
/// who said what. Naming a voice once changes all three.
struct NotetakerPage: View {
    let session: RecordingSession
    var onClose: (() -> Void)?
    let onShowDetail: () -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var modelContext
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Query private var speakerRecords: [SpeakerRecord]
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" })
    private var pendingTasks: [TodoTask]
    @State private var tab = NotetakerTab.initial(.report)
    @State private var playback = SessionPlayback()
    @State private var naming: SpeakerNamingRequest?
    @State private var asksAboutMeeting = false
    @State private var isSummarizing = false
    @State private var summaryError: String?
    @State private var marked: PersistentIdentifier?
    @State private var shared: SharedText?
    @FocusState private var memoFocused: Bool

    private struct SharedText: Identifiable {
        let id = UUID()
        let text: String
    }

    private var audioSource: SessionAudioSource { SessionAudioSource(session: session) }

    var body: some View {
        let talk = NotetakerTalk(session)
        ScrollViewReader { proxy in
            ScrollView {
                ZStack(alignment: .topLeading) {
                    switch tab {
                    case .report:
                        LazyVStack(alignment: .leading, spacing: 0) {
                            report(talk) { open(at: $0, in: talk, proxy: proxy) }
                        }
                        .transition(.opacity)
                        .animation(reduceMotion ? nil : .smooth(duration: 0.5), value: isWorking)
                    case .memo:
                        NotetakerMemo(session: session, focused: $memoFocused).transition(.opacity)
                    case .talk:
                        LazyVStack(alignment: .leading, spacing: 0) { transcript(talk) }.transition(.opacity)
                    }
                }
                .frame(maxWidth: 408, alignment: .leading)
                .padding(.horizontal, 16).padding(.top, 18).padding(.bottom, 32)
                .frame(maxWidth: .infinity)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .background { ArcaBackground() }
        .foregroundStyle(ArcaTheme.ink)
        .tint(ArcaTheme.link)
        .toolbar(.hidden, for: .navigationBar)
        .navigationBarBackButtonHidden()
        .navigationTitle(SessionTitle.display(session.title, createdAt: session.createdAt))
        .safeAreaInset(edge: .top, spacing: 0) { header }
        .safeAreaInset(edge: .bottom, spacing: 0) { if !memoFocused { askBar } }
        .modifier(SessionAudioLoading(source: audioSource, playback: playback))
        .analyticsPrivate()
        .sheet(item: $naming) { request in
            SpeakerNamingSheet(
                request: request, suggestions: suggestions(for: request, talk: talk), colors: talk.colors,
                listen: listen(to: request.lines.first)) { name, email, onlyTheseLines in
                    SpeakerNaming.save(session, oldName: request.speaker, newName: name, email: email,
                                       lines: onlyTheseLines ? request.lines : nil,
                                       records: speakerRecords, context: modelContext)
                }
        }
        .sheet(isPresented: $asksAboutMeeting) { MeetingChatSheet(session: session) }
        .sheet(item: $shared) { ShareSheet(text: $0.text).presentationDetents([.medium, .large]) }
        .alert(L("리포트를 만들지 못했어요", "Couldn't write the report"), isPresented: Binding(
            get: { summaryError != nil }, set: { if !$0 { summaryError = nil } }
        )) {
            Button(L("확인", "OK")) { summaryError = nil }
        } message: { Text(summaryError ?? "") }
        #if DEBUG && targetEnvironment(simulator)
        .task {
            if UserDefaults.standard.bool(forKey: "arcaNotetakerNaming"),
               let turn = talk.turns.first(where: { SpeakerLabel.needsName($0.speaker) }) {
                naming = SpeakerNamingRequest(speaker: turn.speaker, lines: turn.lines, canPickLines: true)
            }
        }
        #endif
    }

    // MARK: Header and ask bar

    private var header: some View {
        VStack(spacing: 10) {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) {
                    if let onClose { onClose() } else { dismiss() }
                }
            } center: {
                ArcaHeaderTitlePill(title: dateLine)
            } trailing: { menu }
            ArcaSegmented(selection: $tab, options: NotetakerTab.options)
        }
        .padding(.horizontal, 16).padding(.bottom, 6)
        .frame(maxWidth: .infinity)
        .background(ArcaTheme.bg)
    }

    private var dateLine: String {
        let locale = Locale(identifier: L("ko_KR", "en_US"))
        let day = session.createdAt.formatted(.dateTime.month(.abbreviated).day().locale(locale))
        let minutes = Int(max(0, session.duration)) / 60
        return minutes > 0 ? L("\(day) · \(minutes)분", "\(day) · \(minutes) min") : day
    }

    private var menu: some View {
        Menu {
            // Built on tap: a menu's content is evaluated with every redraw of the page.
            Button { shared = MeetingNoteExport.text(for: session, as: .plain).map(SharedText.init) } label: {
                Label(L("리포트 공유", "Share report"), systemImage: "square.and.arrow.up")
            }
            .disabled(session.note?.summaryMarkdown?.isEmpty != false)
            Button { UIPasteboard.general.string = session.transcriptPlainText() } label: {
                Label(L("대화 복사", "Copy transcript"), systemImage: "doc.on.doc")
            }
            .disabled(session.segments.isEmpty)
            Button(action: writeReport) {
                Label(L("리포트 다시 만들기", "Write the report again"), systemImage: "arrow.clockwise")
            }
            .disabled(isSummarizing || session.segments.isEmpty)
            Divider()
            Button(action: onShowDetail) {
                Label(L("보내기와 참석자 화면", "Sending and participants"), systemImage: "person.2")
            }
        } label: {
            Image(systemName: "ellipsis").font(.system(size: 20, weight: .medium))
                .foregroundStyle(ArcaTheme.ink)
                .frame(width: 43, height: 43).arcaGlass(radius: 21.5)
        }
        .accessibilityLabel(L("더 보기", "More"))
    }

    private var askBar: some View {
        Button { asksAboutMeeting = true } label: {
            HStack(spacing: 10) {
                Image(systemName: "sparkles").foregroundStyle(ArcaTheme.ember)
                Text(L("이 회의에 대해 물어보기", "Ask about this meeting")).foregroundStyle(ArcaTheme.mute)
                Spacer(minLength: 0)
            }
            .arcaText(.body)
            .padding(.horizontal, 18).frame(maxWidth: 408, minHeight: 50)
            .arcaGlass(radius: 25, floating: true)
            .contentShape(Capsule())
        }
        .buttonStyle(.arcaPress)
        .padding(.horizontal, 16).padding(.vertical, 8)
        .frame(maxWidth: .infinity)
        .background { NotetakerBarBackdrop() }
        .disabled(session.segments.isEmpty)
        .opacity(session.segments.isEmpty ? 0 : 1)
    }

    // MARK: Report

    @ViewBuilder private func report(_ talk: NotetakerTalk, onTime: @escaping (TimeInterval) -> Void) -> some View {
        let report = NotetakerReport(summary: session.note?.summaryMarkdown ?? "", decisions: decoded(session.note?.decisionsJSON))
        let items: [MeetingNotes.ActionItem] = decoded(session.note?.actionItemsJSON)

        Text(SessionTitle.display(session.title, createdAt: session.createdAt))
            .arcaText(.title1)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityAddTraits(.isHeader)
        if !report.gist.isEmpty {
            MarkdownText(report.gist, font: ArcaFont.font(17), tint: ArcaTheme.link)
                .lineSpacing(5).foregroundStyle(ArcaTheme.dim)
                .padding(.top, 10)
        }
        voices(talk).padding(.top, 18)
        status
        let drafts = LibraryPendingDrafts.tasks(for: session, from: pendingTasks).count
        if drafts > 0 {
            NotetakerPrompt(text: L("보내기 전에 확인할 초안이 \(drafts)개 있어요.",
                                   drafts == 1 ? "One draft is waiting for your review." : "\(drafts) drafts are waiting for your review."),
                           action: L("초안 보기", "Review"), perform: onShowDetail)
        }

        if report.isEmpty, items.isEmpty, !isWorking, session.state == .ready, !session.segments.isEmpty {
            NotetakerPrompt(text: L("대화는 있고 리포트는 아직 없어요.", "There is a transcript, but no report yet."),
                           action: L("리포트 만들기", "Write the report"), perform: writeReport)
        }
        let relayed = session.note?.relayTopics ?? []
        if !report.topics.isEmpty || !relayed.isEmpty {
            NotetakerSection(title: L("이야기한 주제", "Topics")) {
                VStack(alignment: .leading, spacing: 28) {
                    ForEach(Array(report.topics.enumerated()), id: \.offset) { NotetakerTopic(topic: $1, onTime: onTime) }
                    ForEach(Array(relayed.enumerated()), id: \.offset) { _, topic in
                        VStack(alignment: .leading, spacing: 6) {
                            Text(topic.title).arcaText(.headline)
                            MarkdownText(topic.body)
                        }
                    }
                }
            }
        }
        if !report.decisions.isEmpty {
            NotetakerSection(title: L("정한 것", "Decisions")) {
                VStack(spacing: 8) {
                    ForEach(Array(report.decisions.enumerated()), id: \.offset) { NotetakerDecision(decision: $1, colors: talk.colors) }
                }
            }
        }
        if let note = session.note, !items.isEmpty {
            ActionItemsCard(note: note, session: session, colors: talk.colors).padding(.top, 30)
        }
        let dated = items.compactMap { item in item.resolvedDue.map { (day: $0, item: item) } }.sorted { $0.day < $1.day }
        if !dated.isEmpty {
            NotetakerSection(title: L("일정", "Dates")) {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(Array(dated.enumerated()), id: \.offset) { NotetakerDate(day: $1.day, item: $1.item) }
                }
            }
        }
        if !report.openQuestions.isEmpty {
            NotetakerSection(title: L("아직 정하지 못한 것", "Open questions")) {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(Array(report.openQuestions.enumerated()), id: \.offset) { _, question in
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Image(systemName: "questionmark.circle").foregroundStyle(ArcaTheme.o1).accessibilityHidden(true)
                            MarkdownInlineText(question).arcaTypography(size: 16, lineHeight: 23)
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private func voices(_ talk: NotetakerTalk) -> some View {
        if !talk.voices.isEmpty {
            let total = max(1, talk.voices.reduce(0) { $0 + $1.seconds })
            let unnamed = talk.voices.filter { SpeakerLabel.needsName($0.name) }.count
            VStack(alignment: .leading, spacing: 10) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(talk.voices) { voice in
                            VoiceChip(name: voice.name, color: talk.colors[voice.name] ?? ArcaTheme.mute, share: voice.seconds / total) {
                                naming = SpeakerNamingRequest(
                                    speaker: voice.name, lines: sample(of: voice.name, in: talk), canPickLines: false)
                            }
                        }
                    }
                    .padding(.horizontal, 16)
                }
                .padding(.horizontal, -16)
                if unnamed > 0 {
                    Text(L("이름이 없는 목소리가 \(unnamed)명 있어요. 한 번 넣으면 리포트와 대화가 함께 바뀌어요.",
                           unnamed == 1 ? "One voice has no name yet. Add it once and the report and transcript both change."
                               : "\(unnamed) voices have no name yet. Add one once and the report and transcript both change."))
                        .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                }
            }
        }
    }

    // MARK: Progress and errors

    private var phase: FinalPassStatus.Phase? {
        FinalPassRunner.isStalled(session.directoryName) ? nil : FinalPassStatus.shared.phase(session.directoryName)
    }

    private var isWorking: Bool {
        phase != nil || isSummarizing || session.state == .processing || session.state == .recording
    }

    private var workLine: String {
        if let phase { return FinalPassStatus.line(for: phase) }
        if isSummarizing { return L("리포트를 쓰는 중이에요.", "Writing the report.") }
        if session.state == .recording { return L("녹음하는 중이에요.", "Recording.") }
        return session.segments.isEmpty
            ? L("받아쓰는 중이에요. 끝나면 알림을 보내요.", "Transcribing. I'll notify you when it's done.")
            : L("리포트를 쓰는 중이에요. 끝나면 알림을 보내요.", "Writing the report. I'll notify you when it's done.")
    }

    @ViewBuilder private var status: some View {
        if isWorking {
            VStack(spacing: 18) {
                ArcaPet(size: 84, mood: .working)
                ShimmerText(text: workLine, base: ArcaTheme.mute, highlight: ArcaTheme.ink)
            }
            .frame(maxWidth: .infinity).padding(.vertical, 40)
            .transition(.opacity)
        } else {
            if let error = session.processingError {
                Label(SessionRecovery.isStoredSilentRecordingError(error) ? FinalPassRunner.silentRecordingMessage : error,
                      systemImage: "exclamationmark.triangle.fill")
                    .arcaText(.body).foregroundStyle(ArcaTheme.o1)
                    .padding(16).frame(maxWidth: .infinity, alignment: .leading)
                    .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
                    .padding(.top, 18)
                    .accessibilityIdentifier("session-processing-error")
            }
            if session.state == .ready,
               session.qualityPassPending || session.segments.isEmpty && FinalPassRunner.hasRecoverableAudio(session) {
                NotetakerPrompt(text: retryText, action: L("지금 받아쓰기", "Transcribe now")) {
                    FinalPassRunner.retry(record: session, ownerName: AppServices.shared.ownerName,
                                          languageHints: TranscriptionPrefs.languageHints, userInitiated: true)
                }
            }
        }
    }

    private var retryText: String {
        let minutes = max(1, Int((FinalPassRunner.billableAudioSeconds([session]) / 60).rounded()))
        return L("정확한 받아쓰기를 아직 못 했어요. 소리는 이 기기에 있어요. 보낼 오디오는 약 \(minutes)분이고 채널별로 합산해 과금돼요.",
                 "The accurate transcript is still missing. The audio is on this device. About \(minutes) min would be sent; each channel is billed.")
    }

    private func writeReport() {
        guard !isSummarizing else { return }
        guard let summarizer = EngineFactory.summarizer() else {
            summaryError = L("설정에서 Anthropic이나 OpenAI 키를 넣어주세요.", "Add an Anthropic or OpenAI key in Settings.")
            return
        }
        isSummarizing = true
        Task { @MainActor in
            defer { isSummarizing = false }
            do { _ = try await SessionResummarizer.resummarize(session, using: summarizer) }
            catch { summaryError = error.localizedDescription }
        }
    }

    // MARK: Transcript

    @ViewBuilder private func transcript(_ talk: NotetakerTalk) -> some View {
        if SyncCenter.expectsAudio(session) {
            SessionAudioBar(session: session, source: audioSource, playback: playback).padding(.bottom, 20)
        }
        if PhoneRelay.shared.hasTranscriptConflict(meeting: session.directoryName) {
            Label(L("Mac과 iPhone에서 고친 내용이 달라 아직 합치지 못했어요.",
                    "Edits on the Mac and iPhone differ and are not merged yet."), systemImage: "exclamationmark.triangle")
                .arcaText(.caption).foregroundStyle(ArcaTheme.o1).padding(.bottom, 16)
        }
        if talk.turns.isEmpty {
            status
            if !isWorking, session.processingError == nil {
                Text(L("받아 적은 말이 없어요.", "Nothing was transcribed."))
                    .arcaText(.body).foregroundStyle(ArcaTheme.mute)
            }
        }
        if talk.hasOnlyLiveText {
            Text(L("녹음하면서 바로 받아 적은 글이에요. 정확한 받아쓰기가 끝나면 바뀌어요.",
                   "This is the live text. It changes when the accurate transcript is ready."))
                .arcaText(.caption).foregroundStyle(ArcaTheme.mute).padding(.bottom, 16)
        }
        let source = audioSource
        ForEach(talk.turns) { turn in
            let canSeek = playback.canSeek(to: turn.start, channel: turn.channel, source: source)
            TurnRow(turn: turn, color: talk.colors[turn.speaker] ?? ArcaTheme.mute, isMarked: marked == turn.id,
                    onName: { naming = SpeakerNamingRequest(speaker: turn.speaker, lines: turn.lines, canPickLines: true) },
                    onSeek: canSeek ? { playback.seek(to: turn.start, channel: turn.channel, source: source) } : nil)
                .padding(.bottom, 20)
                .id(turn.id)
        }
    }

    private func open(at time: TimeInterval, in talk: NotetakerTalk, proxy: ScrollViewProxy) {
        guard let turn = talk.turn(at: time) else { return }
        withAnimation(reduceMotion ? nil : .smooth(duration: 0.28)) { tab = .talk }
        marked = turn.id
        playback.seek(to: time, channel: turn.channel, source: audioSource)
        Task { @MainActor in
            // The rows exist only after the tab changed.
            try? await Task.sleep(for: .milliseconds(80))
            withAnimation(.easeOut(duration: 0.25)) { proxy.scrollTo(turn.id, anchor: .top) }
        }
    }

    // MARK: Names

    /// The longest thing a voice said is the easiest to recognize.
    private func sample(of name: String, in talk: NotetakerTalk) -> [StoredSegment] {
        talk.turns.filter { $0.speaker == name }.max { $0.text.count < $1.text.count }?.lines ?? []
    }

    private func listen(to line: StoredSegment?) -> (() -> Void)? {
        let source = audioSource
        guard let line, let channel = CaptureChannel(rawValue: line.channelRaw),
              playback.canSeek(to: line.start, channel: channel, source: source) else { return nil }
        return {
            playback.seek(to: line.start, channel: channel, source: source)
            if !playback.isPlaying { playback.toggle(source: source) }
        }
    }

    private func suggestions(for request: SpeakerNamingRequest, talk: NotetakerTalk) -> [SpeakerSuggestion] {
        var seen: Set<String> = [request.speaker.lowercased()]
        var found: [SpeakerSuggestion] = []
        func add(_ name: String, _ email: String?, _ reason: String) {
            guard !name.isEmpty, !SpeakerLabel.needsName(name), seen.insert(name.lowercased()).inserted else { return }
            found.append(SpeakerSuggestion(name: name, email: email, reason: reason))
        }
        let emails = Dictionary(speakerRecords.map { ($0.name.lowercased(), $0.email) }, uniquingKeysWith: { $0 ?? $1 })
        for person in session.participants {
            add(person.name, person.email ?? emails[person.name.lowercased()] ?? nil, L("참석 예정", "Expected"))
        }
        for voice in talk.voices {
            add(voice.name, emails[voice.name.lowercased()] ?? nil, L("이 회의에서 말한 사람", "Spoke in this meeting"))
        }
        for record in speakerRecords.sorted(by: { $0.name.localizedStandardCompare($1.name) == .orderedAscending }) {
            add(record.name, record.email, L("다른 회의에서 이름을 넣은 사람", "Named in another meeting"))
        }
        return found
    }

    private func decoded<T: Decodable>(_ data: Data?) -> [T] {
        data.flatMap { try? JSONDecoder().decode([T].self, from: $0) } ?? []
    }
}

// MARK: - Parts

/// Typing here redraws only this view, not the whole transcript behind it.
private struct NotetakerMemo: View {
    let session: RecordingSession
    @FocusState.Binding var focused: Bool
    @Environment(\.modelContext) private var modelContext
    @State private var text: String

    init(session: RecordingSession, focused: FocusState<Bool>.Binding) {
        self.session = session
        _focused = focused
        _text = State(initialValue: session.note?.roughMarkdown ?? "")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            TextField(L("적어 둘 것을 쓰세요. 리포트를 다시 만들면 이 메모도 함께 읽어요.",
                        "Write anything you want to keep. The next report reads these notes too."),
                      text: $text, axis: .vertical)
                .focused($focused)
                .font(ArcaFont.font(17)).lineSpacing(6)
                .lineLimit(6...)
                .accessibilityIdentifier("notetaker-memo")
            if let enhanced = session.note?.enhancedMarkdown, !enhanced.isEmpty {
                NotetakerSection(title: L("대화를 보고 채운 메모", "Your notes, completed from the transcript"), top: 0) {
                    MarkdownText(enhanced, font: ArcaFont.font(16), tint: ArcaTheme.link).lineSpacing(4)
                }
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .keyboard) {
                Spacer()
                Button(L("완료", "Done")) { focused = false }
            }
        }
        .onChange(of: text) { keep() }
        .task(id: text) {
            // Typing pauses, then the note goes to disk.
            try? await Task.sleep(for: .milliseconds(700))
            if !Task.isCancelled { save() }
        }
        .onDisappear(perform: save)
    }

    private func keep() {
        guard !session.isDeleted, session.modelContext != nil, text != session.note?.roughMarkdown ?? "" else { return }
        if let note = session.note { note.roughMarkdown = text } else { session.note = SessionNote(roughMarkdown: text) }
        session.touch()
    }

    private func save() {
        keep()
        if modelContext.hasChanges { try? modelContext.save() }
    }
}

/// Text scrolling under a floating bar fades out instead of showing around it.
struct NotetakerBarBackdrop: View {
    var body: some View {
        LinearGradient(stops: [.init(color: ArcaTheme.bg.opacity(0), location: 0), .init(color: ArcaTheme.bg, location: 0.45)],
                       startPoint: .top, endPoint: .bottom)
            .padding(.top, -14)
            .ignoresSafeArea(edges: .bottom)
            .allowsHitTesting(false).accessibilityHidden(true)
    }
}

private struct ShareSheet: UIViewControllerRepresentable {
    let text: String
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [text], applicationActivities: nil)
    }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

struct NotetakerSection<Content: View>: View {
    let title: String
    var top: CGFloat = 40
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title).arcaText(.eyebrow).foregroundStyle(ArcaTheme.mute).accessibilityAddTraits(.isHeader)
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.top, top)
    }
}

private struct NotetakerPrompt: View {
    let text: String
    let action: String
    let perform: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(text).arcaText(.body).foregroundStyle(ArcaTheme.dim).fixedSize(horizontal: false, vertical: true)
            Button(action: perform) {
                ArcaInsetPill { Text(action) }.contentShape(Capsule())
            }
            .buttonStyle(.plain)
        }
        .padding(16).frame(maxWidth: .infinity, alignment: .leading)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
        .padding(.top, 18)
    }
}

private struct NotetakerTopic: View {
    let topic: MeetingNotes.Topic
    let onTime: (TimeInterval) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !topic.title.isEmpty {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    MarkdownInlineText(topic.title).arcaTypography(size: 17, lineHeight: 23, weight: .semibold)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    if let start = NotetakerReport.seconds(topic.timeRange) {
                        Button { onTime(start) } label: {
                            Text(Self.clock(start)).font(.caption.monospacedDigit().weight(.medium))
                                .foregroundStyle(ArcaTheme.link)
                                .padding(.horizontal, 9).frame(minHeight: 26)
                                .background(ArcaTheme.surface, in: Capsule())
                                .contentShape(.interaction, Rectangle().inset(by: -9))
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L("\(Self.clock(start))의 대화 보기", "Show the transcript at \(Self.clock(start))"))
                    }
                }
            }
            ForEach(Array(topic.keyPoints.enumerated()), id: \.offset) { _, point in
                HStack(alignment: .firstTextBaseline, spacing: 9) {
                    Circle().fill(ArcaTheme.mute).frame(width: 4, height: 4).offset(y: -4).accessibilityHidden(true)
                    MarkdownInlineText(point).arcaTypography(size: 16, lineHeight: 25)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            ForEach(Array(topic.quotes.enumerated()), id: \.offset) { _, quote in
                HStack(spacing: 11) {
                    Capsule().fill(ArcaTheme.ember.opacity(0.6)).frame(width: 3)
                    MarkdownInlineText(quote).arcaTypography(size: 15, lineHeight: 22).foregroundStyle(ArcaTheme.dim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    static func clock(_ seconds: TimeInterval) -> String {
        Duration.seconds(seconds).formatted(seconds >= 3600 ? .time(pattern: .hourMinuteSecond) : .time(pattern: .minuteSecond))
    }
}

private struct NotetakerDecision: View {
    let decision: MeetingNotes.Decision
    let colors: [String: Color]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            MarkdownInlineText(decision.decision).arcaTypography(size: 16, lineHeight: 23, weight: .semibold)
            if let reason = decision.rationale {
                MarkdownInlineText(reason).arcaTypography(size: 15, lineHeight: 22).foregroundStyle(ArcaTheme.dim)
            }
            if let name = decision.decidedBy {
                Label {
                    Text(L("\(name) 결정", "Decided by \(name)"))
                } icon: {
                    Circle().fill(colors[name] ?? ArcaTheme.mute).frame(width: 7, height: 7)
                }
                .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(16).frame(maxWidth: .infinity, alignment: .leading)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}

private struct NotetakerDate: View {
    let day: Date
    let item: MeetingNotes.ActionItem

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            Text(day.formatted(.dateTime.month(.abbreviated).day().weekday(.abbreviated).locale(Locale(identifier: L("ko_KR", "en_US")))))
                .arcaTypography(size: 14, lineHeight: 20, weight: .semibold).foregroundStyle(ArcaTheme.o1)
                .frame(minWidth: 92, alignment: .leading)
            VStack(alignment: .leading, spacing: 2) {
                MarkdownInlineText(item.text).arcaTypography(size: 16, lineHeight: 22)
                if let name = item.assigneeName, !name.isEmpty {
                    Text(name).arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }
}

private struct VoiceChip: View {
    let name: String
    let color: Color
    let share: Double
    let action: () -> Void

    var body: some View {
        let needsName = SpeakerLabel.needsName(name)
        Button(action: action) {
            HStack(spacing: 7) {
                Circle().fill(color).frame(width: 8, height: 8)
                Text(name).foregroundStyle(ArcaTheme.ink)
                if needsName {
                    Text(L("이름 넣기", "Add name")).foregroundStyle(ArcaTheme.link)
                } else {
                    Text(share.formatted(.percent.precision(.fractionLength(0)))).foregroundStyle(ArcaTheme.mute)
                }
            }
            .arcaTypography(size: 14, lineHeight: 18, weight: .medium)
            .padding(.horizontal, 13).frame(height: 36)
            .background(needsName ? .clear : ArcaTheme.surface, in: Capsule())
            .overlay {
                if needsName { Capsule().strokeBorder(ArcaTheme.mute.opacity(0.5), style: StrokeStyle(lineWidth: 1, dash: [4, 3])) }
            }
            .contentShape(.interaction, Rectangle().inset(by: -4))
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("notetaker-voice")
        .accessibilityHint(L("이름을 바꿔요", "Changes the name"))
    }
}

private struct TurnRow: View {
    let turn: NotetakerTalk.Turn
    let color: Color
    let isMarked: Bool
    let onName: () -> Void
    let onSeek: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 7) {
                Button(action: onName) {
                    HStack(spacing: 6) {
                        Circle().fill(color).frame(width: 8, height: 8)
                        Text(turn.speaker).arcaTypography(size: 14, lineHeight: 18, weight: .semibold)
                        if SpeakerLabel.needsName(turn.speaker) {
                            Text(L("이름 넣기", "Add name")).arcaText(.caption).foregroundStyle(ArcaTheme.link)
                        }
                    }
                    .contentShape(.interaction, Rectangle().inset(by: -10))
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("transcript-speaker")
                if let onSeek {
                    Button(action: onSeek) { time.foregroundStyle(ArcaTheme.link) }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L("\(NotetakerTopic.clock(turn.start)) 위치로 이동", "Seek to \(NotetakerTopic.clock(turn.start))"))
                } else {
                    time.foregroundStyle(ArcaTheme.mute)
                }
            }
            Text(turn.text).arcaTypography(size: 16, lineHeight: 25)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(isMarked ? 12 : 0)
        .background(isMarked ? ArcaTheme.surface : .clear, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    private var time: some View {
        Text(NotetakerTopic.clock(max(0, turn.start))).font(.caption.monospacedDigit())
    }
}
