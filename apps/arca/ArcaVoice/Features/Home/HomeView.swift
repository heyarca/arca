#if os(iOS)
import SwiftUI
import SwiftData
import Photos
import UIKit
import os
import ArcaVoiceKit

/// Library's companion hero and recording index. A tap records, a hold talks,
/// and screenshots can be turned into saved notes with explicit permission.
struct HomeView: View {
    @Binding var selection: RecordingSession?
    private enum Pane: Hashable { case meetings, wiki }
    @State private var pane: Pane = .meetings

    var searchText: String
    var isSearching: Bool

    init(selection: Binding<RecordingSession?>, searchText: String = "", isSearching: Bool = false) {
        _selection = selection
        self.searchText = searchText
        self.isSearching = isSearching
    }
    @State private var services = AppServices.shared
    @State private var vitals = VitalsEngine.shared
    @Environment(\.modelContext) private var context
    @Environment(\.scenePhase) private var scenePhase
    /// Shown only when the calendar says this is a meeting — see `tapFace`.
    @State private var showingParticipantPrep = false
    @State private var readingShot = false
    @State private var isVisible = false
    @State private var toasts: [ArcaToast] = []
    /// When the pet last saw you; coming back after hours earns a greeting.
    @AppStorage("petLastSeen") private var petLastSeen: Double = 0
    @State private var greetUntil: Date?
    /// Brief happy bounce after a recording is wrapped up.
    @State private var doneUntil: Date?
    @Query(Self.recentSessions) private var recentSessions: [RecordingSession]
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "done" },
           sort: \TodoTask.updatedAt, order: .reverse)
    private var doneTasks: [TodoTask]

    private static var recentSessions: FetchDescriptor<RecordingSession> {
        var d = FetchDescriptor<RecordingSession>(sortBy: [SortDescriptor(\.createdAt, order: .reverse)])
        d.fetchLimit = 40
        return d
    }
    /// Which section the home is presenting. One piece of state for all of them
    /// so the phone and the Mac reach the same places by the same names.
    @State private var openSection: ArcaSection?
    @State private var openedDaySession: RecordingSession?

    private var phase: RecordingCoordinator.Phase { services.coordinator.phase }


    private func holdFace() {
        guard phase == .idle else { return }
        // The same route the Action Button uses: Chat tab, voice turn open.
        services.pendingRoute = "talk"
    }

    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "open" && $0.actionKindRaw != "manual" },
           sort: \TodoTask.createdAt, order: .reverse)
    private var askingTasks: [TodoTask]
    @State private var showingTasks = false

    /// "대신 처리할 수 있는 일 N개" — the one card that leads to 할 일.
    private var delegationCard: some View {
        Button { showingTasks = true } label: {
            HStack(spacing: 12) {
                ArcaAvatarView(size: 40)
                VStack(alignment: .leading, spacing: 2) {
                    Text(L("대신 처리할 수 있는 일이 \(askingTasks.count)개 있어요", askingTasks.count == 1 ? "1 thing I can handle for you" : "\(askingTasks.count) things I can handle for you"))
                        .arcaText(.headline)
                        .foregroundStyle(ArcaTheme.ink)
                    Text(askingTasks.first?.title ?? "")
                        .arcaText(.sub)
                        .foregroundStyle(ArcaTheme.mute)
                        .lineLimit(1)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right")
                    .foregroundStyle(ArcaTheme.mute)
            }
            .padding(.horizontal, 16).padding(.vertical, 15)
            .frame(maxWidth: .infinity, alignment: .leading)
            .arcaCard()
            .analyticsPrivate()
        }
        .buttonStyle(.plain)
        .sheet(isPresented: $showingTasks) { TaskListView() }
    }

    private var petMood: PetMood {
        switch phase {
        case .recording: return .listening
        case .stopping: return .thinking
        case .idle: break
        }
        if readingShot { return .thinking }
        let now = Date.now
        if let greetUntil, now < greetUntil { return .excited }
        if let doneUntil, now < doneUntil { return .done }
        if askingTasks.contains(where: { $0.state == .running }) { return .working }
        let hour = Calendar.current.component(.hour, from: now)
        return (0..<6).contains(hour) ? .sleeping : .idle
    }

    private var todaysSessions: Int {
        recentSessions.filter { Calendar.current.isDateInToday($0.createdAt) }.count
    }

    private var tasksDoneToday: Int {
        doneTasks.prefix(50).filter { Calendar.current.isDateInToday($0.updatedAt) }.count
    }

    /// One line from the pet, grounded in what is really on the phone.
    private var moodLine: String {
        switch petMood {
        case .excited: return L("다시 왔네요! 기다리고 있었어요", "You're back! I missed you")
        case .sleeping: return L("졸려요… 누르면 바로 일어나서 들을게요", "Sleepy… tap and I'll wake up to listen")
        case .working: return L("맡겨주신 일을 하고 있어요", "Working on what you handed me")
        case .done: return L("다 들었어요. 회의록을 정리할게요", "Got it all. I'll write up the notes")
        default: break
        }
        if tasksDoneToday > 0 { return L("오늘 할 일 \(tasksDoneToday)개를 대신 끝냈어요", "Finished \(tasksDoneToday) tasks for you today") }
        if todaysSessions == 0 { return L("오늘은 아직 들은 이야기가 없어요", "Nothing recorded yet today") }
        return L("오늘 \(todaysSessions)번 같이 들었어요", todaysSessions == 1 ? "We've recorded 1 time today" : "We've recorded \(todaysSessions) times today")
    }

    private func expire(_ until: Date?, _ clear: () -> Void) async {
        guard let until else { return }
        try? await Task.sleep(for: .seconds(max(0, until.timeIntervalSinceNow)))
        if !Task.isCancelled { clear() }
    }

    /// Coming back after 6+ hours: the pet hops for a few seconds.
    private func greetIfAway() {
        let now = Date.now.timeIntervalSince1970
        if petLastSeen > 0, now - petLastSeen > 6 * 3600 {
            greetUntil = .now.addingTimeInterval(3.5)
        }
        petLastSeen = now
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                if !isSearching {
                    VStack(spacing: 12) {
                        ArcaPet(size: 176, mood: petMood, level: services.coordinator.micLevel,
                                onTap: tapFace, onLongPress: holdFace)
                            .frame(width: 240, height: 196)
                            .background {
                                Circle().fill(Color(hex: 0xFF8A3D).opacity(0.22))
                                    .frame(width: 180, height: 180).blur(radius: 44)
                                    .accessibilityHidden(true)
                            }
                            .accessibilityElement()
                            .accessibilityLabel(L("ARCA", "ARCA"))
                            .accessibilityHint(phase == .recording
                                ? L("누르면 녹음을 끝내요", "Tap to stop recording")
                                : L("누르면 녹음해요. 길게 누르면 대화해요.", "Tap to record. Hold to talk."))
                            .accessibilityAddTraits(.isButton)
                            .accessibilityAction { tapFace() }
                            .accessibilityAction(named: Text(L("대화하기", "Talk"))) { holdFace() }
                        LibraryProgressPill()
                        statusLine
                    }
                    if !askingTasks.isEmpty { delegationCard }
                    conditionCard
                    ArcaSegmented(selection: $pane, options: [
                        (.meetings, L("회의록", "Recordings")), (.wiki, L("위키", "Wiki"))
                    ])
                }
                if isSearching || pane == .meetings {
                    SessionListView(selection: $selection, embedded: true, searchText: searchText, isSearching: isSearching)
                } else {
                    WikiIndexView()
                }
            }
            .frame(maxWidth: 408)
            .padding(.horizontal, 16)
            .padding(.top, 6)
            .padding(.bottom, 24)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(ArcaTheme.bg)
        .onChange(of: searchText) { _, text in
            if !text.isEmpty { pane = .meetings }
        }
        .overlay(alignment: .bottom) {
            ArcaToastStack(toasts: $toasts)
                .padding(.horizontal, 16).padding(.bottom, 12)
        }
        .sheet(item: $openSection) { section in
            NavigationStack {
                sectionScreen(section)
                    .background(ArcaTheme.spiritNight.ignoresSafeArea())
                    .arcaLegacyDark()
                    .navigationTitle(section.title)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button(L("닫기", "Close")) { openSection = nil }
                        }
                    }
                    .navigationDestination(item: $openedDaySession) { session in
                        SessionDetailView(session: session)
                    }
            }
        }
        .onReceive(NotificationCenter.default.publisher(
            for: UIApplication.userDidTakeScreenshotNotification)) { _ in
            guard phase == .idle, !readingShot else { return }
            let offer = ArcaToast(text: L("방금 찍은 스크린샷을 읽을까요?", "Read the screenshot you just took?"),
                                  actionTitle: L("읽기", "Read"), action: { readLatestScreenshot() })
            toasts.append(offer)
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(12))
                toasts.removeAll { $0.id == offer.id }
            }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { greetIfAway() }
            else if phase == .background { petLastSeen = Date.now.timeIntervalSince1970 }
        }
        .onAppear { isVisible = true; greetIfAway() }
        .onDisappear { isVisible = false }
        .onChange(of: services.pendingRoute) { _, route in
            if route == "talk" || route == "chat" || route == "home" {
                openSection = nil
                showingParticipantPrep = false
                showingTasks = false
            }
        }
        .onChange(of: phase) { old, new in
            if old == .stopping, new == .idle, services.coordinator.errorMessage == nil {
                doneUntil = .now.addingTimeInterval(3)
            }
        }
        // Timed moods end by themselves.
        .task(id: greetUntil) { await expire(greetUntil) { greetUntil = nil } }
        .task(id: doneUntil) { await expire(doneUntil) { doneUntil = nil } }
        .sheet(isPresented: $showingParticipantPrep) {
            ParticipantPrepView(
                prep: services.participantPrep,
                meetingLabel: services.participantPrep.detectedMeeting?.title,
                ownerName: services.ownerName,
                onStart: {
                    let planned = services.participantPrep.participants
                    showingParticipantPrep = false
                    services.startRecording(participants: planned)
                },
                onCancel: { showingParticipantPrep = false })
                .presentationDetents([.medium, .large])
        }
        .alert(L("녹음하지 못했어요", "Couldn't record"), isPresented: Binding(
            get: { isVisible && services.coordinator.errorMessage != nil },
            set: { if !$0 { services.coordinator.errorMessage = nil } }
        )) {
            Button(L("확인", "OK")) { services.coordinator.errorMessage = nil }
        } message: {
            Text(services.coordinator.errorMessage ?? "")
        }
    }

    // MARK: - Face interactions

    private func tapFace() {
        switch phase {
        case .idle:
            // A meeting gets one chance to collect names; everything else keeps
            // the one-tap behaviour the whole screen is built around.
            if services.participantPrep.shouldOfferPrep() {
                services.participantPrep.reset()
                services.participantPrep.markOffered()
                showingParticipantPrep = true
            } else {
                services.startRecording()
            }
        case .recording: services.stopRecording()
        case .stopping: break
        }
    }

    @ViewBuilder private var statusLine: some View {
        switch phase {
        case .recording:
            VStack(spacing: 10) {
                if let startedAt = services.coordinator.startedAt {
                    Text(startedAt, style: .timer)
                        .arcaTypography(size: 26, lineHeight: 32, weight: .semibold, tracking: -0.26)
                        .monospacedDigit()
                        .foregroundStyle(ArcaTheme.ink)
                }
                if case .interrupted = services.coordinator.captureHealth {
                    Text(L("소리가 잠깐 끊겼어요. 다시 이어서 녹음하고 있어요", "Audio paused for a moment — resuming"))
                        .arcaText(.sub).foregroundStyle(ArcaTheme.o1)
                        .multilineTextAlignment(.center)
                }
                // A plain, unmissable stop — tapping the pet also works.
                Button { services.stopRecording() } label: {
                    Label(L("녹음 끝내기", "Stop recording"), systemImage: "stop.fill")
                        .arcaText(.headline)
                        .foregroundStyle(ArcaTheme.ink)
                        .padding(.horizontal, 22).padding(.vertical, 12)
                        .background(ArcaTheme.surface, in: Capsule())
                }
                .buttonStyle(.plain)
            }
        case .stopping:
            VStack(spacing: 6) {
                Text(L("들은 내용을 정리하고 있어요", "Wrapping up what I heard"))
                    .arcaText(.headline).foregroundStyle(ArcaTheme.ink)
                Text(L("회의록이 준비되면 라이브러리에 놓아둘게요", "The notes will be waiting in Library"))
                    .arcaText(.sub).foregroundStyle(ArcaTheme.mute)
            }
            .multilineTextAlignment(.center)
        case .idle:
            VStack(spacing: 10) {
                if readingShot {
                    Text(L("스크린샷을 읽는 중이에요", "Reading your screenshot"))
                        .arcaText(.headline)
                        .foregroundStyle(ArcaTheme.ink)
                } else {
                    Text(moodLine)
                        .arcaText(.caption)
                        .foregroundStyle(ArcaTheme.dim)
                    // Two plain sentences: what a tap does, what a hold does.
                    VStack(spacing: 2) {
                        Text(L("누르면 녹음해요", "Tap to record")).foregroundStyle(ArcaTheme.ink)
                        Text(L("길게 누르면 대화해요", "Hold to talk")).foregroundStyle(ArcaTheme.ember)
                    }
                    .arcaTypography(size: 26, lineHeight: 32, weight: .bold, tracking: -0.624)
                }
            }
            .multilineTextAlignment(.center)
        }
    }

    /// The next step when nothing is waiting on you: today's condition, or
    /// the one tap that connects Health. Same card shape as the delegation card.
    @ViewBuilder private var conditionCard: some View {
        if let score = vitals.ringScore {
            nextStep(title: vitals.ringIsLive
                         ? L("몰입 깊이 \(score) · \(vitals.ringLabel)", "Focus depth \(score) · \(vitals.ringLabel)")
                         : L("오늘 컨디션 \(score) · \(vitals.ringLabel)", "Today's condition \(score) · \(vitals.ringLabel)"),
                     sub: L("눌러서 자세히 보기", "Tap for details")) { openSection = .condition }
        } else if vitals.needsPermissionPrompt {
            nextStep(title: L("건강 데이터 연결하기", "Connect Health data"),
                     sub: L("연결하면 컨디션에 맞춰 할 일 순서를 정해요.", "I'll order your to-dos around how you feel.")) {
                Task {
                    await vitals.requestPermission()
                    openSection = .condition
                }
            }
        } else {
            nextStep(title: L("컨디션", "Condition"),
                     sub: L("눌러서 자세히 보기", "Tap for details")) { openSection = .condition }
        }
    }

    private func nextStep(title: String, sub: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).arcaText(.headline).monospacedDigit().foregroundStyle(ArcaTheme.ink)
                    Text(sub).arcaText(.sub).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.right").foregroundStyle(ArcaTheme.mute)
            }
            .padding(.horizontal, 16).padding(.vertical, 15)
            .frame(maxWidth: .infinity, alignment: .leading)
            .arcaCard()
        }
        .buttonStyle(.plain)
    }

    // MARK: - Vitals

    /// The one-line read on the body, and the way into the full 컨디션 screen.
    /// Says "측정을 시작할까요?" rather than showing a zero when nothing is measured.
    /// Routes a section to its screen. The same view types the Mac companion
    /// shows in its sidebar, so a section can't quietly mean two things.
    @ViewBuilder
    private func sectionScreen(_ section: ArcaSection) -> some View {
        switch section {
        case .condition:
            VitalsView()
        case .day:
            DayLogView { session in openedDaySession = session }
        case .wiki:
            UserWikiScreen()
        case .skills:
            SkillsView()
        case .shop:
            ShopView()
        case .home, .chat, .tasks, .memory, .library:
            // Reached only if the card list grows; these have their own tabs.
            VitalsView()
        }
    }

    // MARK: - Screenshot flow

    /// Grabs the newest screenshot from Photos and runs the vision pipeline —
    /// same magic as the Mac notch, one tap instead of zero.
    private func readLatestScreenshot() {
        readingShot = true
        RecordingActivityController.shared.note(
            L("스크린샷을 읽는 중이에요", "Reading your screenshot"), for: 45)
        Task { @MainActor in
            defer { readingShot = false }
            let status = await PHPhotoLibrary.requestAuthorization(for: .readWrite)
            guard status == .authorized || status == .limited else {
                showShotResult(L("설정에서 사진 접근을 허용하면 스크린샷을 읽을 수 있어요.",
                                 "Allow Photos access in Settings to read screenshots."),
                               failed: true)
                return
            }
            guard let key = ArcaCloud.anthropicKey, !key.isEmpty else {
                showShotResult(L("설정에서 Anthropic 키를 넣으면 스크린샷을 읽을 수 있어요.",
                                 "Add your Anthropic key in Settings to read screenshots."),
                               failed: true)
                return
            }
            let options = PHFetchOptions()
            options.sortDescriptors = [NSSortDescriptor(key: "creationDate", ascending: false)]
            options.fetchLimit = 1
            options.predicate = NSPredicate(
                format: "(mediaSubtype & %d) != 0",
                PHAssetMediaSubtype.photoScreenshot.rawValue)
            guard let asset = PHAsset.fetchAssets(with: .image, options: options).firstObject else {
                showShotResult(L("사진에서 스크린샷을 찾지 못했어요.",
                                 "Couldn't find a screenshot in Photos."),
                               failed: true)
                return
            }
            let image = await Self.loadFullQualityImage(for: asset)
            guard let jpeg = image?.jpegData(compressionQuality: 0.7) else {
                showShotResult(L("스크린샷을 불러오지 못했어요. iCloud 연결을 확인해 주세요.",
                                 "Couldn't load the screenshot. Check your iCloud connection."),
                               failed: true)
                return
            }
            do {
                let plan = try await ClaudeVisionPlanner(apiKey: key)
                    .plan(imageData: jpeg, mediaType: "image/jpeg")
                let record = RecordingSession(title: "📸 \(plan.title)", source: .screenshot)
                record.state = .ready
                let note = SessionNote()
                note.summaryMarkdown = plan.insightMarkdown
                note.actionItemsJSON = try? JSONEncoder().encode(plan.actionItems)
                record.note = note
                context.insert(record)
                try? context.save()
                showShotResult(plan.offerLine, failed: false)
            } catch {
                showShotResult(String(UserFacingError.message(for: error).prefix(140)), failed: true)
            }
        }
    }

    private func showShotResult(_ text: String, failed: Bool) {
        UINotificationFeedbackGenerator().notificationOccurred(failed ? .warning : .success)
        toasts.append(ArcaToast(text: text, failed: failed))
        RecordingActivityController.shared.note(
            failed ? L("스크린샷을 읽지 못했어요", "Couldn't read that screenshot") : text, for: 15)
    }

    /// Fetches the full-quality image, resuming exactly once no matter what
    /// Photos delivers — degraded frame, iCloud error, cancellation, or
    /// nothing at all (a 20s timeout backstops the continuation).
    private static func loadFullQualityImage(for asset: PHAsset) async -> UIImage? {
        await withCheckedContinuation { continuation in
            let resumed = OSAllocatedUnfairLock(initialState: false)
            @Sendable func finish(_ image: UIImage?) {
                let first = resumed.withLock { done -> Bool in
                    if done { return false }
                    done = true
                    return true
                }
                if first { continuation.resume(returning: image) }
            }
            let req = PHImageRequestOptions()
            req.deliveryMode = .highQualityFormat
            req.isNetworkAccessAllowed = true
            PHImageManager.default().requestImage(
                for: asset, targetSize: CGSize(width: 1600, height: 1600),
                contentMode: .aspectFit, options: req
            ) { image, info in
                let degraded = (info?[PHImageResultIsDegradedKey] as? Bool) ?? false
                let failed = info?[PHImageErrorKey] != nil
                    || ((info?[PHImageCancelledKey] as? Bool) ?? false)
                if failed {
                    finish(nil)
                } else if !degraded {
                    finish(image)
                }
            }
            Task {
                try? await Task.sleep(for: .seconds(20))
                finish(nil)
            }
        }
    }
}

struct LibraryProgressPill: View {
    @State private var progress = CompanionProgress.shared

    var body: some View {
        HStack(spacing: 9) {
            Text(L("레벨 \(progress.level)", "Lv \(progress.level)"))
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
            GeometryReader { geometry in
                Capsule().fill(Color.adaptive(light: 0xDADCE2, dark: 0x353536))
                Capsule().fill(ArcaTheme.ember)
                    .frame(width: geometry.size.width * CGFloat(progress.xpIntoLevel) / CGFloat(progress.xpPerLevel))
            }
            .frame(width: 96, height: 4)
            .accessibilityHidden(true)
            Text("\(progress.xpIntoLevel) / \(progress.xpPerLevel) XP")
                .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                .foregroundStyle(ArcaTheme.mute)
        }
        .foregroundStyle(ArcaTheme.ink)
        .padding(.horizontal, 13).padding(.vertical, 7)
        .arcaGlass(radius: 15)
        .accessibilityElement(children: .combine)
    }
}
#endif
