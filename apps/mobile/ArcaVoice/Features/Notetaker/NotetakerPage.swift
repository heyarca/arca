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
        /// The first time this voice is heard. Only here does the page ask for a name.
        let isFirst: Bool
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
            let isFirst = seconds[name] == nil
            seconds[name, default: 0] += max(0, line.end - line.start)
            if colors[name] == nil { colors[name] = ArcaTheme.speakerColors[colors.count % ArcaTheme.speakerColors.count] }
            // A long speech still gets a time to jump to every few lines.
            if let last = turns.last, last.speaker == name, last.lines.count < 8,
               let previous = last.lines.last, previous.channelRaw == line.channelRaw, line.start - previous.end < 20 {
                turns[turns.count - 1].lines.append(line)
            } else {
                turns.append(Turn(id: line.persistentModelID, speaker: name, lines: [line], isFirst: isFirst))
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
    @State private var titleHeight = CGFloat.infinity
    @State private var titleIsGone = false
    @State private var mastheadHeight = CGFloat.infinity
    @State private var tabsArePinned = false
    @FocusState private var memoFocused: Bool

    private struct SharedText: Identifiable {
        let id = UUID()
        let text: String
    }

    private var audioSource: SessionAudioSource { SessionAudioSource(session: session) }
    private static let tabsID = "notetaker-tabs"

    var body: some View {
        let talk = NotetakerTalk(session)
        ScrollViewReader { proxy in
            ScrollView {
                // Only a long transcript is lazy. A long report in a lazy stack
                // made an earlier page hang for good.
                VStack(alignment: .leading, spacing: 0) {
                    masthead(talk)
                    tabs.id(Self.tabsID)
                        .opacity(tabsArePinned ? 0 : 1).accessibilityHidden(tabsArePinned)
                    Group {
                        switch tab {
                        case .report: report(talk) { open(at: $0, in: talk, proxy: proxy) }
                        case .memo: NotetakerMemo(session: session, focused: $memoFocused)
                        case .talk: transcript(talk)
                        }
                    }
                    .frame(maxWidth: ArcaReading.width, alignment: .leading)
                    .padding(.horizontal, ArcaReading.margin)
                    .frame(maxWidth: .infinity)
                }
                .padding(.bottom, 40)
                .animation(reduceMotion ? nil : .smooth(duration: 0.4), value: isWorking)
            }
            .scrollDismissesKeyboard(.interactively)
            // Under tabs that stay in place, the other part starts at its beginning.
            // A long transcript, being lazy, goes back to the title instead.
            .onChange(of: tab) { if tabsArePinned { proxy.scrollTo(Self.tabsID, anchor: .top) } }
            .onScrollGeometryChange(for: CGFloat.self) { max(0, $0.contentOffset.y + $0.contentInsets.top) } action: { _, offset in
                if titleIsGone != (offset > titleHeight) {
                    withAnimation(reduceMotion ? nil : .smooth(duration: 0.2)) { titleIsGone.toggle() }
                }
                if tabsArePinned != (offset > mastheadHeight) { tabsArePinned.toggle() }
            }
            .overlay(alignment: .top) { if tabsArePinned { tabs.background { NotetakerTabsBackdrop() } } }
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
                                       shown: request.shown, onlyTheseLines: onlyTheseLines,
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
                naming = request(for: turn.speaker, lines: turn.lines, canPickLines: true)
            }
        }
        #endif
    }

    // MARK: Header and ask bar

    private var title: String { SessionTitle.display(session.title, createdAt: session.createdAt) }

    private var header: some View {
        ArcaReadingHeader {
            if let onClose { onClose() } else { dismiss() }
        } center: {
            Text(title).arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15).lineLimit(1)
                .opacity(titleIsGone ? 1 : 0)
                .accessibilityHidden(true)
        } trailing: { menu }
        .background(ArcaTheme.bg)
    }

    /// What this is and who was there, above everything the page can show.
    private func masthead(_ talk: NotetakerTalk) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 4) {
                Text(dateLine).arcaText(.caption).monospacedDigit().foregroundStyle(ArcaTheme.mute)
                Text(title).arcaText(.title1)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { titleHeight = $0 }
            voices(talk).padding(.top, 10)
        }
        .frame(maxWidth: ArcaReading.width, alignment: .leading)
        .padding(.horizontal, ArcaReading.margin).padding(.top, 6)
        .frame(maxWidth: .infinity)
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { mastheadHeight = $0 }
    }

    private var tabs: some View {
        ArcaTextTabs(selection: $tab, options: NotetakerTab.options)
            .frame(maxWidth: ArcaReading.width)
            .padding(.horizontal, ArcaReading.margin).padding(.top, 8).padding(.bottom, 20)
            .frame(maxWidth: .infinity)
    }

    /// The year shows only when it is another one.
    private var dateLine: String {
        let locale = Locale(identifier: L("ko_KR", "en_US"))
        let isThisYear = Calendar.current.isDate(session.createdAt, equalTo: .now, toGranularity: .year)
        let style = Date.FormatStyle.dateTime.month().day().weekday(.abbreviated).hour().minute().locale(locale)
        let day = session.createdAt.formatted(isThisYear ? style : style.year())
        guard session.duration > 0 else { return day }
        return "\(day) · \(LibraryDuration.short(session.duration, korean: ArcaLanguageResolver.isKorean))"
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
            .disabled(isWorking || session.segments.isEmpty)
            Divider()
            Button(action: onShowDetail) {
                Label(L("보내기와 참석자 화면", "Sending and participants"), systemImage: "person.2")
            }
        } label: {
            ArcaPlainIcon(symbol: "ellipsis")
        }
        .accessibilityLabel(L("더 보기", "More"))
    }

    private var askBar: some View {
        Button { asksAboutMeeting = true } label: {
            Text(L("이 회의에 대해 물어보기", "Ask about this meeting"))
                .arcaText(.body).foregroundStyle(ArcaTheme.mute)
                .padding(.horizontal, 18).frame(maxWidth: ArcaReading.width, minHeight: 46, alignment: .leading)
                .background(ArcaTheme.surface, in: Capsule())
                .contentShape(Capsule())
        }
        .buttonStyle(.arcaPress)
        .padding(.horizontal, ArcaReading.margin).padding(.vertical, 8)
        .frame(maxWidth: .infinity)
        .background { NotetakerBarBackdrop() }
        .disabled(session.segments.isEmpty)
        .opacity(session.segments.isEmpty ? 0 : 1)
    }

    // MARK: Report

    @ViewBuilder private func report(_ talk: NotetakerTalk, onTime: @escaping (TimeInterval) -> Void) -> some View {
        let report = NotetakerReport(summary: session.note?.summaryMarkdown ?? "", decisions: decoded(session.note?.decisionsJSON))
        let items: [MeetingNotes.ActionItem] = decoded(session.note?.actionItemsJSON)

        VStack(alignment: .leading, spacing: 32) {
            status
            // Nothing to read yet, and the sound may be on another device.
            if session.segments.isEmpty, !isWorking, SyncCenter.expectsAudio(session) {
                SessionAudioBar(session: session, source: audioSource, playback: playback)
            }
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
            if !report.gist.isEmpty {
                MarkdownText(report.gist, font: ArcaFont.font(16), tint: ArcaTheme.link).lineSpacing(6)
            }
            if !report.decisions.isEmpty {
                NotetakerSection(title: L("정한 것", "Decisions")) {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(report.decisions.enumerated()), id: \.offset) { index, decision in
                            NotetakerDecision(decision: decision)
                            if index < report.decisions.count - 1 { ArcaHairline() }
                        }
                    }
                }
            }
            if let note = session.note, !items.isEmpty {
                NotetakerSection(title: L("할 일", "To-dos")) { NotetakerTodos(note: note, session: session) }
            }
            ForEach(Array(report.topics.enumerated()), id: \.offset) { NotetakerTopic(topic: $1, onTime: onTime) }
            ForEach(Array((session.note?.relayTopics ?? []).enumerated()), id: \.offset) { _, topic in
                NotetakerSection(title: topic.title) { MarkdownText(topic.body).lineSpacing(5) }
            }
            if !report.openQuestions.isEmpty {
                NotetakerSection(title: L("아직 정하지 못한 것", "Open questions")) {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(Array(report.openQuestions.enumerated()), id: \.offset) { NotetakerPoint(text: $1) }
                    }
                }
            }
        }
    }

    @ViewBuilder private func voices(_ talk: NotetakerTalk) -> some View {
        if !talk.voices.isEmpty {
            FlowRow(spacing: 14, lineSpacing: 2) {
                ForEach(talk.voices) { voice in
                    VoiceName(name: voice.name, color: talk.colors[voice.name] ?? ArcaTheme.mute) {
                        naming = request(for: voice.name, lines: sample(of: voice.name, in: talk), canPickLines: false)
                    }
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
            HStack(spacing: 12) {
                ArcaPet(size: 36, mood: .working)
                Text(workLine).arcaText(.body).foregroundStyle(ArcaTheme.dim).fixedSize(horizontal: false, vertical: true)
            }
            .accessibilityElement(children: .combine)
            .transition(.opacity)
        } else {
            if let error = session.processingError {
                Text(SessionRecovery.isStoredSilentRecordingError(error) ? FinalPassRunner.silentRecordingMessage : error)
                    .arcaTypography(size: 15, lineHeight: 22).foregroundStyle(ArcaTheme.o1)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("session-processing-error")
            }
            if session.state == .ready,
               session.qualityPassPending || session.segments.isEmpty && FinalPassRunner.hasRecoverableAudio(session) {
                NotetakerPrompt(text: retryText, action: FinalPassRunner.owesOnlyNotes(session)
                                ? L("리포트 쓰기", "Write the report") : L("지금 받아쓰기", "Transcribe now")) {
                    FinalPassRunner.retry(record: session, ownerName: AppServices.shared.ownerName,
                                          languageHints: TranscriptionPrefs.languageHints, userInitiated: true)
                }
            }
        }
    }

    /// What the button does: whether sound leaves this phone, and what that costs.
    private var retryText: String {
        if FinalPassRunner.owesOnlyNotes(session) {
            return L("기다리지 않고 지금 쓸 수도 있어요. 소리는 다시 보내지 않아요.",
                     "You don't have to wait. No audio is sent again.")
        }
        let minutes = max(1, Int((FinalPassRunner.billableAudioSeconds([session]) / 60).rounded()))
        guard FinalPassRunner.usesCloud(session) else {
            return L("받아쓰기가 아직 남았어요. 약 \(minutes)분을 이 iPhone에서 무료로 받아 적어요.",
                     "The transcript is still to come. This iPhone transcribes about \(minutes) min for free.")
        }
        return L("정확한 받아쓰기를 아직 못 했어요. 소리는 이 기기에 있어요. 보낼 오디오는 약 \(minutes)분이고 채널별로 합산해 과금돼요.",
                 "The accurate transcript is still missing. The audio is on this device. About \(minutes) min would be sent; each channel is billed.")
    }

    private func writeReport() {
        guard !isWorking else { return }
        isSummarizing = true
        Task { @MainActor in
            defer { isSummarizing = false }
            do {
                _ = try await SessionResummarizer.resummarize(session, using: FinalPassRunner.writer(for: session))
                // The app's own words: a better transcript may replace them.
                FinalPassRunner.rememberNotes(of: session)
            } catch { summaryError = error.localizedDescription }
        }
    }

    // MARK: Transcript

    /// A lazy stack guesses its height until its rows are laid out. For a short
    /// transcript the guess was too low, and the title ended up half under the header.
    @ViewBuilder private func transcript(_ talk: NotetakerTalk) -> some View {
        if talk.turns.count < 40 {
            VStack(alignment: .leading, spacing: 0) { transcriptRows(talk) }
        } else {
            LazyVStack(alignment: .leading, spacing: 0) { transcriptRows(talk) }
        }
    }

    @ViewBuilder private func transcriptRows(_ talk: NotetakerTalk) -> some View {
        if SyncCenter.expectsAudio(session) {
            SessionAudioBar(session: session, source: audioSource, playback: playback).padding(.bottom, 20)
        }
        if PhoneRelay.shared.hasTranscriptConflict(meeting: session.directoryName) {
            Label(L("Mac과 iPhone에서 고친 내용이 달라 아직 합치지 못했어요.",
                    "Edits on the Mac and iPhone differ and are not merged yet."), systemImage: "exclamationmark.triangle")
                .arcaText(.caption).foregroundStyle(ArcaTheme.o1).padding(.bottom, 16)
        }
        if talk.turns.isEmpty {
            VStack(alignment: .leading, spacing: 16) { status }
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
                    onName: { naming = request(for: turn.speaker, lines: turn.lines, canPickLines: true) },
                    onSeek: canSeek ? { playback.seek(to: turn.start, channel: turn.channel, source: source) } : nil)
                .padding(.bottom, 22)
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
            // A fifth of the way down: the top is under the tabs.
            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.25)) { proxy.scrollTo(turn.id, anchor: UnitPoint(x: 0.5, y: 0.2)) }
        }
    }

    // MARK: Names

    private func request(for speaker: String, lines: [StoredSegment], canPickLines: Bool) -> SpeakerNamingRequest {
        SpeakerNamingRequest(speaker: speaker, lines: lines, canPickLines: canPickLines, shown: ShownVoice(
            all: session.segments.filter { session.speakerLabel(for: $0) == speaker }, sample: lines))
    }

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
                .font(ArcaFont.font(16)).lineSpacing(7)
                .lineLimit(6...)
                .accessibilityIdentifier("notetaker-memo")
            if let enhanced = session.note?.enhancedMarkdown, !enhanced.isEmpty {
                NotetakerSection(title: L("대화를 보고 채운 메모", "Your notes, completed from the transcript")) {
                    MarkdownText(enhanced, font: ArcaFont.font(16), tint: ArcaTheme.link).lineSpacing(5)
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
        // Another device has changed it: typing goes on from there.
        .onChange(of: session.note?.roughMarkdown) { _, stored in
            if let stored, stored != text { text = stored }
        }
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
        if modelContext.hasChanges { try? modelContext.save() }
    }
}

/// Text slides away under the tabs instead of being cut at their line.
private struct NotetakerTabsBackdrop: View {
    var body: some View {
        LinearGradient(stops: [.init(color: ArcaTheme.bg, location: 0.75), .init(color: ArcaTheme.bg.opacity(0), location: 1)],
                       startPoint: .top, endPoint: .bottom)
            .allowsHitTesting(false).accessibilityHidden(true)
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
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).arcaTypography(size: 16, lineHeight: 22, weight: .semibold, tracking: -0.16)
                .accessibilityAddTraits(.isHeader)
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Something that waits for an answer.
private struct NotetakerPrompt: View {
    let text: String
    let action: String
    let perform: () -> Void

    var body: some View {
        ArcaOutlinedNotice {
            Text(text).arcaTypography(size: 15, lineHeight: 22).foregroundStyle(ArcaTheme.dim).fixedSize(horizontal: false, vertical: true)
            ArcaWordButton(title: action, prominent: true, action: perform)
        }
    }
}

struct NotetakerPoint: View {
    let text: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 11) {
            Circle().fill(ArcaTheme.mute.opacity(0.6)).frame(width: 4, height: 4).offset(y: -4).accessibilityHidden(true)
            MarkdownInlineText(text).arcaTypography(size: 16, lineHeight: 25)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct NotetakerTopic: View {
    let topic: MeetingNotes.Topic
    let onTime: (TimeInterval) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !topic.title.isEmpty {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    MarkdownInlineText(topic.title).arcaTypography(size: 16, lineHeight: 22, weight: .semibold, tracking: -0.16)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    Spacer(minLength: 0)
                    if let start = NotetakerReport.seconds(topic.timeRange) {
                        Button { onTime(start) } label: {
                            Text(Self.clock(start)).arcaText(.caption).monospacedDigit().foregroundStyle(ArcaTheme.mute)
                                .contentShape(.interaction, Rectangle().inset(by: -14))
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L("\(Self.clock(start))의 대화 보기", "Show the transcript at \(Self.clock(start))"))
                    }
                }
            }
            ForEach(Array(topic.keyPoints.enumerated()), id: \.offset) { NotetakerPoint(text: $1) }
            ForEach(Array(topic.quotes.enumerated()), id: \.offset) { _, quote in
                MarkdownInlineText(L("“\(quote)”", "“\(quote)”")).arcaTypography(size: 15, lineHeight: 23)
                    .foregroundStyle(ArcaTheme.mute)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 15)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    static func clock(_ seconds: TimeInterval) -> String {
        Duration.seconds(seconds).formatted(seconds >= 3600 ? .time(pattern: .hourMinuteSecond) : .time(pattern: .minuteSecond))
    }
}

struct NotetakerDecision: View {
    let decision: MeetingNotes.Decision

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            MarkdownInlineText(decision.decision).arcaTypography(size: 16, lineHeight: 24)
            if !detail.isEmpty {
                MarkdownInlineText(detail).arcaTypography(size: 13, lineHeight: 19).foregroundStyle(ArcaTheme.mute)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.vertical, 10).frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }

    /// Who settled it, and why.
    private var detail: String {
        [decision.decidedBy, decision.rationale].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// A voice on the page's first lines. A tap names it.
private struct VoiceName: View {
    let name: String
    let color: Color
    let action: () -> Void

    var body: some View {
        let needsName = SpeakerLabel.needsName(name)
        Button(action: action) {
            HStack(spacing: 6) {
                Circle().fill(color).frame(width: 6, height: 6)
                Text(name).foregroundStyle(needsName ? ArcaTheme.link : ArcaTheme.dim)
            }
            .arcaTypography(size: 14, lineHeight: 20, weight: .medium)
            .frame(minHeight: 30)
            .contentShape(.interaction, Rectangle().inset(by: -7))
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("notetaker-voice")
        .accessibilityHint(needsName ? L("이름을 넣어요", "Adds a name") : L("이름을 바꿔요", "Changes the name"))
    }
}

private struct TurnRow: View {
    let turn: NotetakerTalk.Turn
    let color: Color
    let isMarked: Bool
    let onName: () -> Void
    let onSeek: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 8) {
                Button(action: onName) {
                    HStack(spacing: 6) {
                        Circle().fill(color).frame(width: 6, height: 6)
                        Text(turn.speaker).arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                        if turn.isFirst, SpeakerLabel.needsName(turn.speaker) {
                            Text(L("이름 넣기", "Add name")).arcaText(.caption).foregroundStyle(ArcaTheme.link)
                        }
                    }
                    .contentShape(.interaction, Rectangle().inset(by: -12))
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("transcript-speaker")
                if let onSeek {
                    Button(action: onSeek) { time.contentShape(.interaction, Rectangle().inset(by: -12)) }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L("\(NotetakerTopic.clock(turn.start)) 위치로 이동", "Seek to \(NotetakerTopic.clock(turn.start))"))
                } else {
                    time
                }
            }
            Text(turn.text).arcaTypography(size: 16, lineHeight: 26)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        // Where a topic was opened. It reaches past the text, so the words stay in their column.
        .background {
            if isMarked {
                RoundedRectangle(cornerRadius: ArcaRadius.sm, style: .continuous).fill(ArcaTheme.surface).padding(-10)
            }
        }
    }

    private var time: some View {
        Text(NotetakerTopic.clock(max(0, turn.start))).arcaText(.caption).monospacedDigit().foregroundStyle(ArcaTheme.mute)
    }
}
