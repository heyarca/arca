import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// Live capture, transcript and rough notes. Volatile text settles when finalized.
struct RecordView: View {
    @State private var idlePulse = false
    #if os(macOS)
    @AppStorage("transcribeLocale") private var transcriptionLocale = "auto"
    @AppStorage("detectedSpeechLocale") private var detectedSpeechLocale = ""
    @State private var recentLevels = Array(repeating: Double.zero, count: 40)
    #endif
    #if os(iOS)
    @State private var participantPrep = AppServices.shared.participantPrep
    @AppStorage("transcribeLocale") private var transcriptionLocale = "auto"
    @AppStorage("detectedSpeechLocale") private var detectedSpeechLocale = ""
    @State private var recentLevels = Array(repeating: Double.zero, count: 40)
    @Environment(\.dismiss) private var dismiss
    #endif
    @Environment(RecordingCoordinator.self) private var coordinator
    @Environment(\.modelContext) private var modelContext
    @AppStorage("ownerName") private var ownerName = "Me"
    #if os(iOS)
    var onClose: (() -> Void)? = nil
    #endif
    var onSaved: (RecordingSession) -> Void = { _ in }

    var body: some View {
        @Bindable var coordinator = coordinator

        VStack(spacing: 0) {
            switch coordinator.phase {
            case .idle:
                idleView
            case .recording, .stopping:
                recordingView
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .foregroundStyle(ArcaTheme.ink)
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        .safeAreaInset(edge: .top, spacing: 0) {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) {
                    if let onClose { onClose() } else { dismiss() }
                }
            } center: {
                HStack(spacing: 8) {
                    if coordinator.phase != .idle {
                        Circle().fill(isAudioFlowing ? ArcaTheme.ember : Color.orange)
                            .frame(width: 8, height: 8)
                            .accessibilityLabel(isAudioFlowing ? L("녹음 중", "Recording") : L("일시정지", "Paused"))
                    }
                    Text(coordinator.phase == .idle ? L("새 녹음", "New Recording") : L("녹음 중", "Recording"))
                        .arcaTypography(size: 17, lineHeight: 22, weight: .medium, tracking: -0.17)
                        .lineLimit(1).minimumScaleFactor(0.7)
                }
                .padding(.horizontal, 16).frame(height: 42)
                .arcaGlass(radius: 21)
                .dynamicTypeSize(...DynamicTypeSize.xxLarge)
            } trailing: { EmptyView() }
            .padding(.horizontal, 16).padding(.bottom, 4)
            .background(ArcaTheme.bg)
        }
        #endif
        // Keep the same quiet backdrop across recording states.
        .background {
            ArcaBackground()
        }
        .alert(L("녹음하지 못했어요", "Couldn't record"), isPresented: Binding(
            get: { coordinator.errorMessage != nil },
            set: { if !$0 { coordinator.errorMessage = nil } }
        )) {
            Button(L("확인", "OK")) { coordinator.errorMessage = nil }
        } message: {
            Text(coordinator.errorMessage ?? "")
        }
    }

    private var idleView: some View {
        VStack(spacing: 22) {
            Spacer()
            recordButton
            VStack(spacing: 6) {
                Text(L("녹음할 준비가 됐어요", "Ready to record"))
                    .arcaText(.title1)
                Text(L("ARCA를 누르면 바로 들어요. 녹음을 멈추면 요약, 결정, 할 일을 정리해요.",
                       "Tap ARCA to start listening. When you stop, you get the summary, decisions and to-dos."))
                    #if os(macOS)
                    .font(.callout)
                    #else
                    .arcaText(.body)
                    #endif
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 380)
            }

            #if os(macOS)
            macSystemAudioControl
                .padding(.top, 4)
            #endif
            Spacer()
        }
        .padding()
    }

    @ViewBuilder private var recordingView: some View {
        #if os(macOS)
        macRecordingView
        #else
        ScrollViewReader { proxy in
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                recordingHero
                captureHealthBanner
                transcriptCard
                ArcaActionCard(caption: recordingCaption, symbol: "mic") {
                    Button(action: stopRecording) {
                        Text(coordinator.phase == .stopping
                             ? L("마무리하는 중이에요", "Finishing up")
                             : L("녹음 끝내기", "Stop and save"))
                            .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                            .frame(maxWidth: .infinity, minHeight: 50)
                    }
                    .buttonStyle(.plain)
                    .disabled(coordinator.phase == .stopping)
                }
                ArcaInfoCard { notesEditor.frame(minHeight: 120) }
            }
            .frame(maxWidth: 408, alignment: .leading)
            .padding(.horizontal, 16).padding(.bottom, 24)
            .frame(maxWidth: .infinity)
        }
        .onChange(of: coordinator.displaySegments.last?.text) {
            if let id = coordinator.displaySegments.last?.id {
                withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .bottom) }
            }
        }
        }
        #endif
    }

    private var transcriptCard: some View {
        ArcaInfoCard {
            #if os(macOS)
            HStack(spacing: 8) {
                Image(systemName: "captions.bubble")
                    .font(.system(size: 20))
                Text(L("실시간 받아쓰기", "Live transcript"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                Spacer(minLength: 8)
                if let liveLanguageName {
                    Text(liveLanguageName)
                        .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.dim)
                }
            }
            #else
            HStack(alignment: .firstTextBaseline) {
                Label(L("실시간 받아쓰기", "Live transcript"), systemImage: "captions.bubble")
                    .arcaText(.headline)
                Spacer(minLength: 8)
                if let liveLanguageName {
                    Text(liveLanguageName)
                        .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                }
            }
            #endif
            if coordinator.displaySegments.isEmpty {
                Text(L("말씀하시면 여기에 받아 적어요", "Your words will appear here as you speak"))
                    #if os(macOS)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    #else
                    .arcaText(.body)
                    #endif
                    .foregroundStyle(ArcaTheme.mute)
                    .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(coordinator.displaySegments) { segment in
                        LiveSegmentRow(segment: segment).id(segment.id)
                    }
                }
                #if os(macOS)
                .textSelection(.enabled)
                #endif
            }
        }
    }

    private var recordingHero: some View {
        VStack(spacing: 10) {
            ArcaPet(size: 176, mood: coordinator.phase == .stopping ? .thinking : .listening,
                    level: heroMicLevel)
                .frame(width: 240, height: 196)
                .background {
                    Circle().fill(heroGlow.opacity(0.22))
                        .frame(width: 180, height: 180).blur(radius: 44)
                        .accessibilityHidden(true)
                }
            if let startedAt = coordinator.startedAt {
                Group {
                    if isAudioFlowing {
                        Text(startedAt, style: .timer)
                    } else {
                        Text(L("일시정지", "Paused"))
                    }
                }
                .arcaTypography(size: 26, lineHeight: 32, weight: .semibold, tracking: -0.26)
                .monospacedDigit()
            }
            HStack(spacing: 3) {
                ForEach(recentLevels.indices, id: \.self) { index in
                    Capsule().fill(ArcaTheme.ember)
                        .frame(width: 3, height: 5 + CGFloat(displayedLevel(at: index)) * 29)
                        #if os(macOS)
                        .opacity(0.38 + 0.62 * sin(Double(index) / Double(recentLevels.count - 1) * .pi))
                        #endif
                }
            }
            .frame(height: 34)
            #if os(iOS)
            .mask {
                LinearGradient(stops: [
                    .init(color: .white.opacity(0.25), location: 0),
                    .init(color: .white, location: 0.15),
                    .init(color: .white, location: 0.85),
                    .init(color: .white.opacity(0.25), location: 1)
                ], startPoint: .leading, endPoint: .trailing)
            }
            #endif
            .accessibilityLabel(L("마이크 입력 수준", "Microphone input level"))
            .accessibilityValue("\(Int(heroMicLevel * 100))%")
            .accessibilityElement(children: .ignore)
            #if os(macOS)
            .onAppear {
                recentLevels = Array(repeating: min(1, max(0, coordinator.micLevel)), count: 40)
            }
            #else
            #if DEBUG
            .onAppear {
                if coordinator.isInertPreview {
                    recentLevels = Array(repeating: coordinator.micLevel, count: 40)
                }
            }
            #endif
            #endif
            .onChange(of: coordinator.micLevel) { _, level in
                recentLevels.removeFirst()
                recentLevels.append(min(1, max(0, level)))
            }
        }
        .frame(maxWidth: .infinity)
    }

    private var heroMicLevel: Double {
        #if os(macOS)
        isAudioFlowing ? coordinator.micLevel : 0
        #else
        coordinator.micLevel
        #endif
    }

    private var heroGlow: Color {
        #if os(macOS)
        ArcaTheme.ember
        #else
        Color(hex: 0xFF8A3D)
        #endif
    }

    private func displayedLevel(at index: Int) -> Double {
        #if os(macOS)
        isAudioFlowing ? recentLevels[index] : 0
        #else
        recentLevels[index]
        #endif
    }

    #if os(iOS)
    private var recordingCaption: String {
        guard let meeting = participantPrep.detectedMeeting,
              let startedAt = coordinator.startedAt,
              meeting.start <= startedAt, startedAt < meeting.end else { return L("녹음", "Recording") }
        return meeting.title
    }
    #endif

    private var liveLanguageName: String? {
        guard transcriptionLocale != "auto" || !detectedSpeechLocale.isEmpty else { return nil }
        let locale = TranscriptionPrefs.liveLocale
        let displayLocale = Locale(identifier: L("ko", "en"))
        let code = locale.language.languageCode?.identifier ?? locale.identifier
        return displayLocale.localizedString(forLanguageCode: code) ?? code
    }

    private func stopRecording() {
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .rigid).impactOccurred()
        #endif
        Task {
            if let saved = await coordinator.stop(modelContext: modelContext, ownerName: ownerName) {
                #if os(iOS)
                UINotificationFeedbackGenerator().notificationOccurred(.success)
                #endif
                onSaved(saved)
            }
        }
    }

    /// A ticking timer over dead audio is the one thing this surface must never
    /// show: the user walks away believing the meeting is being recorded.
    private var isAudioFlowing: Bool { coordinator.captureHealth == .capturing }

    @ViewBuilder private var captureHealthBanner: some View {
        switch coordinator.captureHealth {
        case .capturing:
            EmptyView()
        case .interrupted(let reason):
            healthNotice(reason, systemImage: "pause.circle.fill", tint: .orange)
        case .stopped(let reason):
            healthNotice(reason, systemImage: "exclamationmark.triangle.fill", tint: .red)
        }
    }

    private func healthNotice(_ text: String, systemImage: String, tint: Color) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: systemImage)
            Text(text)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .font(.caption)
        .foregroundStyle(tint)
        .padding(.horizontal)
        .padding(.bottom, 10)
    }

    #if os(macOS)
    private var macRecordingView: some View {
        VStack(spacing: 0) {
            macHeader
            captureHealthBanner
            GeometryReader { geometry in
                ScrollViewReader { proxy in
                    ScrollView {
                        let layout = geometry.size.width >= 848
                            ? AnyLayout(HStackLayout(alignment: .top, spacing: 12))
                            : AnyLayout(VStackLayout(alignment: .center, spacing: 14))
                        layout {
                            VStack(spacing: 14) {
                                recordingHero
                                macSystemAudioControl
                            }
                            .frame(maxWidth: 394)
                            VStack(spacing: 12) {
                                transcriptCard
                                macNotesCard
                            }
                            .frame(maxWidth: 394)
                        }
                        .frame(maxWidth: geometry.size.width >= 848 ? 800 : 394)
                        .padding(.horizontal, 24)
                        .padding(.top, 12)
                        .padding(.bottom, 16)
                        .frame(maxWidth: .infinity)
                    }
                    .onChange(of: coordinator.displaySegments.last?.text) {
                        if let id = coordinator.displaySegments.last?.id {
                            withAnimation(.easeOut(duration: 0.2)) {
                                proxy.scrollTo(id, anchor: .bottom)
                            }
                        }
                    }
                }
            }
            Button(action: stopRecording) {
                Text(coordinator.phase == .stopping
                     ? L("마무리하는 중이에요", "Finishing up")
                     : L("녹음 끝내기", "Stop and save"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .foregroundStyle(ArcaTheme.primaryGlyph)
                    .frame(width: 220, height: 52)
                    .background(ArcaTheme.primaryButton, in: Capsule())
            }
            .buttonStyle(.plain)
            .disabled(coordinator.phase == .stopping)
            .padding(.horizontal, 24).padding(.top, 8).padding(.bottom, 20)
        }
    }

    private var macHeader: some View {
        ZStack {
            HStack(spacing: 8) {
                Circle().fill(isAudioFlowing ? ArcaTheme.ember : Color.orange)
                    .frame(width: 8, height: 8)
                Text(isAudioFlowing ? L("녹음 중", "Recording") : L("일시정지", "Paused"))
                    .arcaTypography(size: 17, lineHeight: 22, weight: .medium, tracking: -0.17)
            }
            .padding(.leading, 14).padding(.trailing, 16)
            .frame(height: 42)
            .arcaGlass(radius: 21, desktop: true)
            HStack {
                Spacer()
                Menu {
                    Button(L("녹음 끝내기", "Stop and save"), action: stopRecording)
                        .disabled(coordinator.phase == .stopping)
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.system(size: 20, weight: .medium))
                        .frame(width: 43, height: 43)
                        .arcaGlass(radius: 21.5, desktop: true)
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden)
                .fixedSize()
                .accessibilityLabel(L("더 보기", "More"))
            }
        }
        .frame(height: 43)
        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8)
    }

    @ViewBuilder private var macSystemAudioControl: some View {
        Group {
            if coordinator.phase == .idle {
                Button { coordinator.includeSystemAudio.toggle() } label: { macSystemAudioLabel }
                    .buttonStyle(.plain).disabled(coordinator.isStarting)
            } else {
                macSystemAudioLabel
            }
        }
        .help(L("녹음 전에 설정할 수 있어요.", "Set this before starting a recording."))
        .accessibilityValue(coordinator.includeSystemAudio ? L("켬", "On") : L("끔", "Off"))
    }

    private var macSystemAudioLabel: some View {
            HStack(spacing: 10) {
                Image(systemName: coordinator.includeSystemAudio ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 20))
                    .frame(width: 20, height: 20)
                Text(L("상대방 목소리도 녹음하기", "Record the other side too"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(L("통화 및 회의", "Calls and meetings"))
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
            }
            .foregroundStyle(ArcaTheme.ink)
            .padding(.leading, 14).padding(.trailing, 16)
            .frame(maxWidth: 394, minHeight: 50)
            .background(ArcaTheme.surface, in: Capsule())
    }

    private var macNotesCard: some View {
        @Bindable var coordinator = coordinator
        return ArcaInfoCard {
            HStack(spacing: 8) {
                Image(systemName: "square.and.pencil").font(.system(size: 20))
                Text(L("메모", "Rough notes"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
            }
            TextField(L("메모를 입력하세요", "Write a note"), text: $coordinator.roughNotes, axis: .vertical)
                .textFieldStyle(.plain)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .lineLimit(1...12)
                .accessibilityLabel(L("메모", "Rough notes"))
            Text(L("이야기하며 메모하세요. 녹음을 멈추면 ARCA가 정리해요.",
                   "Type while you talk. ARCA cleans this up after you stop."))
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.mute)
        }
    }
    #endif

    #if os(iOS)
    private var notesEditor: some View {
        @Bindable var coordinator = coordinator
        return VStack(alignment: .leading, spacing: 8) {
            Label(L("메모", "Rough notes"), systemImage: "square.and.pencil")
                .arcaText(.caption)
                .foregroundStyle(.secondary)
                .padding([.top, .horizontal])
            TextEditor(text: $coordinator.roughNotes)
                .font(ArcaFont.font(16))
                .scrollContentBackground(.hidden)
                .padding(.horizontal, 12)
        }
    }
    #endif

    private var recordButton: some View {
        Button {
            #if os(iOS)
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            #endif
            Task {
                await coordinator.start(
                    modelContext: modelContext,
                    locale: TranscriptionPrefs.liveLocale,
                    languageHints: TranscriptionPrefs.languageHints)
            }
        } label: {
            ZStack {
                // Breathing ring, then ARCA itself — the companion is the button.
                Circle()
                    .strokeBorder(ArcaSkins.current.mid.opacity(0.35), lineWidth: 2)
                    .frame(width: 196, height: 196)
                    .scaleEffect(idlePulse ? 1.06 : 0.96)
                    .opacity(idlePulse ? 0.25 : 0.7)
                Circle()
                    .fill(ArcaSkins.current.mid.opacity(0.10))
                    .frame(width: 176, height: 176)
                ArcaPet(size: 176, mood: .idle)
                Label(L("녹음하기", "Record"), systemImage: "waveform")
                    .font(.system(.caption, design: .rounded, weight: .bold))
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .background(ArcaSkins.current.mid, in: Capsule())
                    .foregroundStyle(.black)
                    .offset(y: 92)
            }
            .frame(width: 200, height: 220)
            .onAppear {
                withAnimation(.easeInOut(duration: 1.6).repeatForever(autoreverses: true)) { idlePulse = true }
            }
        }
        .buttonStyle(.arcaPress)
    }
}

private struct LiveSegmentRow: View {
    let segment: LiveSegment

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 7) {
                Image(systemName: segment.channel == .microphone ? "person.fill" : "person.2.fill")
                    .font(.system(size: 10))
                    .frame(width: 22, height: 22)
                    .background(ArcaTheme.surface2, in: Circle())
                Text(segment.channel == .microphone ? L("마이크", "Microphone") : L("상대", "Other"))
                    .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                Text(Duration.seconds(segment.start).formatted(.time(pattern: .minuteSecond)))
                    .arcaTypography(size: 12, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
            }
            Text(segment.text)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .opacity(segment.isVolatile ? 0.45 : 1)
                .animation(.easeOut(duration: 0.25), value: segment.isVolatile)
        }
        .foregroundStyle(ArcaTheme.ink)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
