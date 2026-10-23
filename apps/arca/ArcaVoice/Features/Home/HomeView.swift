#if os(iOS)
import SwiftUI
import SwiftData
import Photos
import UIKit
import os
import ArcaVoiceKit

/// iPhone home: ARCA itself. The spirit floats mid-screen — tap it and it
/// listens (recording + live transcription), tap again to wrap up. Take a
/// screenshot anywhere while the app is open and ARCA offers to read it.
struct HomeView: View {
    @State private var services = AppServices.shared
    @State private var vitals = VitalsEngine.shared
    @Environment(\.modelContext) private var context
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage("onboarded") private var onboarded = false
    @State private var screenshotOffered = false
    /// Shown only when the calendar says this is a meeting — see `tapFace`.
    @State private var showingParticipantPrep = false
    @State private var readingShot = false
    @State private var shotResult: String?
    @State private var shotFailed = false
    @State private var tapBounce = false
    /// Which section the home is presenting. One piece of state for all of them
    /// so the phone and the Mac reach the same places by the same names.
    @State private var openSection: ArcaSection?
    @State private var openedDaySession: RecordingSession?
    /// What ARCA is doing between your taps ("간식 먹는 중") — same life as the Mac.
    @State private var activity: SpiritFace.Activity?

    private var phase: RecordingCoordinator.Phase { services.coordinator.phase }

    @Query(sort: \RecordingSession.createdAt) private var allSessions: [RecordingSession]
    @Query private var memories: [MemoryFact]

    /// "함께한 지 D+12일 · 기억 34개" — what ARCA and you have built so far.
    private var togetherLine: String {
        guard let first = allSessions.first?.createdAt else { return "" }
        let days = CompanionHomeLogic.dayCount(since: first)
        return memories.isEmpty
            ? L("함께한 지 D+\(days)일", "D+\(days) together")
            : L("함께한 지 D+\(days)일 · 기억 \(memories.count)개", "D+\(days) together · \(memories.count) memories")
    }

    private func holdFace() {
        guard phase == .idle else { return }
        UIImpactFeedbackGenerator(style: .heavy).impactOccurred()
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
                Image(ArcaMascot.avatar.rawValue)
                    .resizable().scaledToFill()
                    .frame(width: 40, height: 40)
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                VStack(alignment: .leading, spacing: 2) {
                    Text(L("제가 대신 처리할 수 있는 일 \(askingTasks.count)개", "\(askingTasks.count) things I can handle for you"))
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

    private var mood: SpiritFace.Mood {
        switch phase {
        case .recording: return .listening
        case .stopping: return .thinking
        case .idle: return readingShot ? .thinking : .idle
        }
    }

    var body: some View {
        ZStack {
            ArcaBackground(glow: .init(x: 0.5, y: 0.34), intensity: 0.55)

            // Scrolls now that the home carries the morning card and the section
            // list. The hero still owns the first screenful; the cards peeking
            // below are what tell you there's more down there.
            GeometryReader { geo in
            ScrollView {
                VStack(spacing: 22) {
                    Spacer(minLength: 10)

                // ARCA sits inside your focus ring: the companion and the state
                // of your body are one object, not a widget bolted next to one.
                ZStack {
                    // An empty grey ring around the face read as a broken
                    // widget to anyone without a Watch — draw it only with data.
                    if vitals.ringScore != nil {
                        FocusRing(score: vitals.ringScore, isLive: vitals.ringIsLive,
                                  lineWidth: 7, trackOpacity: 0.07)
                            .frame(width: 250, height: 250)
                            .allowsHitTesting(false)
                    }
                    // v5: the rendered mascot is the idle hero; the pixel face keeps
                    // the live states (listening / thinking) it animates well.
                    Group {
                        if mood == .idle {
                            ArcaMascot.hero.image(width: 168)
                        } else {
                            SpiritFace(mood: mood, size: 190, activities: true,
                                       onActivity: { a in withAnimation(.easeInOut(duration: 0.3)) { activity = a } })
                        }
                    }
                        .scaleEffect(tapBounce ? 0.88 : 1.0)
                        // The whole face is the button, not only its painted pixels.
                        .contentShape(Circle())
                        // Hold to talk (like the Watch), tap to record. One
                        // gesture, hold decided first — two separate modifiers
                        // raced and the hold was lost about half the time.
                        .gesture(
                            LongPressGesture(minimumDuration: 0.45)
                                .onEnded { _ in holdFace() }
                                .exclusively(before: TapGesture().onEnded { tapFace() }))
                }
                // Room for the ring, and for the laptop/TV ARCA sets down
                // below itself, with or without Health data.
                .frame(height: 236)

                statusLine

                if phase == .idle {
                    conditionChip
                }

                if phase == .idle, !togetherLine.isEmpty {
                    Text(togetherLine)
                        .arcaText(.caption)
                        .monospacedDigit()
                        .foregroundStyle(ArcaTheme.mute)
                }

                Spacer(minLength: 10)

                // The beta home is the core loop only: tap to record, and
                // whatever ARCA is waiting to hear "네" on. Condition, 하루 and
                // 위키 stay reachable from their own screens.
                if !askingTasks.isEmpty {
                    delegationCard
                }

                if let shotResult {
                    resultCard(shotResult)
                }
                if screenshotOffered {
                    screenshotBanner
                }
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 28)
                // The first screenful is the hero, centred: ARCA sat in the
                // top third with a void under it.
                .frame(maxWidth: .infinity, minHeight: geo.size.height)
            }
            }
        }
        .task { await vitals.refresh() }
        .fullScreenCover(isPresented: Binding(get: { !onboarded }, set: { _ in })) {
            OnboardingView { onboarded = true }
        }
        .sheet(item: $openSection) { section in
            NavigationStack {
                sectionScreen(section)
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
            withAnimation(.spring(duration: 0.35)) { screenshotOffered = true }
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(12))
                withAnimation { screenshotOffered = false }
            }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { RecordingActivityController.shared.startCompanion() }
        }
        .onAppear { RecordingActivityController.shared.startCompanion() }
        // Looked up ahead of the tap, never during it: the phone's recording
        // gesture has to stay instant.
        .task { await services.participantPrep.refreshDetectedMeeting() }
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
        .alert(L("녹음 오류", "Recording error"), isPresented: Binding(
            get: { services.coordinator.errorMessage != nil },
            set: { if !$0 { services.coordinator.errorMessage = nil } }
        )) {
            Button(L("확인", "OK")) { services.coordinator.errorMessage = nil }
        } message: {
            Text(services.coordinator.errorMessage ?? "")
        }
    }

    // MARK: - Face interactions

    private func tapFace() {
        let haptic = UIImpactFeedbackGenerator(style: .medium)
        haptic.impactOccurred()
        withAnimation(.spring(duration: 0.16)) { tapBounce = true }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(140))
            withAnimation(.spring(duration: 0.3, bounce: 0.5)) { tapBounce = false }
        }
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
            VStack(spacing: 6) {
                if let startedAt = services.coordinator.startedAt {
                    Text(startedAt, style: .timer)
                        .font(.system(.title2, design: .monospaced, weight: .semibold))
                        .foregroundStyle(.white)
                }
                Text(L("듣고 있어요 — 누르면 마무리할게요", "Listening — tap me to wrap up"))
                    .font(.subheadline)
                    .foregroundStyle(ArcaFace.ember)
            }
        case .stopping:
            Text(L("마무리하는 중…", "Wrapping up…"))
                .font(.subheadline)
                .foregroundStyle(.secondary)
        case .idle:
            VStack(spacing: 4) {
                if readingShot {
                    Text(L("스크린샷을 읽고 있어요…", "Reading your screenshot…"))
                        .arcaText(.headline)
                        .foregroundStyle(ArcaTheme.ink)
                } else {
                    // One screen, one strong line.
                    (Text(L("누르면 녹음,\n", "Tap to record,\n")).foregroundStyle(ArcaTheme.ink)
                     + Text(L("꾹 누르면 대화.", "hold to talk.")).foregroundStyle(ArcaTheme.ember))
                        .arcaText(.display)
                        .multilineTextAlignment(.center)
                }
                if let activity, !readingShot {
                    Text(activity.caption)
                        .font(.subheadline)
                        .foregroundStyle(ArcaFace.ember.opacity(0.85))
                        .transition(.opacity)
                }
            }
        }
    }

    /// Says what the ring around ARCA is, and opens 컨디션. Without Health
    /// access it's the one-tap way to connect it.
    @ViewBuilder private var conditionChip: some View {
        if let score = vitals.ringScore {
            Button { openSection = .condition } label: {
                ArcaChip(text: vitals.ringIsLive
                         ? L("몰입 깊이 \(score) · \(vitals.ringLabel)", "Focus depth \(score) · \(vitals.ringLabel)")
                         : L("오늘 컨디션 \(score) · \(vitals.ringLabel)", "Today's condition \(score) · \(vitals.ringLabel)"),
                         dot: FocusRing.tint(for: score), chevron: true)
            }
            .buttonStyle(.plain)
        } else if vitals.needsPermissionPrompt {
            Button {
                Task {
                    await vitals.requestPermission()
                    openSection = .condition
                }
            } label: {
                Label(L("건강 데이터 연결하기", "Connect Health data"), systemImage: "heart.fill")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.white.opacity(0.85))
                    .padding(.horizontal, 14).padding(.vertical, 8)
                    .background(.white.opacity(0.08), in: Capsule())
            }
            .buttonStyle(.plain)
        }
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

    private var screenshotBanner: some View {
        HStack(spacing: 10) {
            Image(systemName: "camera.viewfinder")
                .foregroundStyle(.orange)
            Text(L("좋은 스크린샷이네요. 읽어볼까요?", "Nice shot. Want me to read it?"))
                .font(.subheadline.weight(.medium))
                .foregroundStyle(.white)
            Spacer()
            Button(L("읽어줘", "Read it")) {
                withAnimation { screenshotOffered = false }
                readLatestScreenshot()
            }
            .buttonStyle(.borderedProminent)
            .tint(ArcaFace.ember)
            .controlSize(.small)
        }
        .padding(14)
        .background(.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 16))
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    private func resultCard(_ text: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Label(shotFailed
                        ? L("끝까지 못 갔어요", "Couldn't finish that")
                        : L("액션 플랜을 저장했어요", "Action plan saved"),
                      systemImage: shotFailed ? "exclamationmark.triangle" : "sparkles")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(shotFailed ? .orange : ArcaFace.ember)
                Spacer()
                Button {
                    withAnimation { shotResult = nil }
                } label: {
                    Image(systemName: "xmark").font(.caption2)
                        .foregroundStyle(.white.opacity(0.5))
                }
            }
            Text(text)
                .font(.caption)
                .foregroundStyle(.white.opacity(0.85))
                .lineLimit(4)
        }
        .padding(14)
        .background(.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 16))
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    /// Grabs the newest screenshot from Photos and runs the vision pipeline —
    /// same magic as the Mac notch, one tap instead of zero.
    private func readLatestScreenshot() {
        readingShot = true
        RecordingActivityController.shared.note(
            L("스크린샷을 읽고 있어요…", "Reading your screenshot…"), for: 45)
        Task { @MainActor in
            defer { readingShot = false }
            let status = await PHPhotoLibrary.requestAuthorization(for: .readWrite)
            guard status == .authorized || status == .limited else {
                showShotResult(L("사진 접근 권한이 필요해요 — 설정에서 허용하고 다시 시도해 주세요.",
                                 "Photos access needed — allow it in Settings and try again."),
                               failed: true)
                return
            }
            guard let key = ArcaCloud.anthropicKey, !key.isEmpty else {
                showShotResult(L("Anthropic 키가 필요해요 — 설정을 확인해 주세요.",
                                 "Anthropic key needed — check Settings."),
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
                                 "Couldn't find the screenshot in Photos."),
                               failed: true)
                return
            }
            let image = await Self.loadFullQualityImage(for: asset)
            guard let jpeg = image?.jpegData(compressionQuality: 0.7) else {
                showShotResult(L("스크린샷을 불러오지 못했어요 — iCloud에 연결돼 있나요?",
                                 "Couldn't load the screenshot — is iCloud reachable?"),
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
        shotFailed = failed
        withAnimation(.spring(duration: 0.35)) { shotResult = text }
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
#endif
