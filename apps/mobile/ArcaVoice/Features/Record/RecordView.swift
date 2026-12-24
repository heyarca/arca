import SwiftUI
import SwiftData
import ArcaVoiceKit
import UIKit

/// Live capture, transcript and rough notes. Volatile text settles when finalized.
struct RecordView: View {
    @State private var idlePulse = false
    @State private var participantPrep = AppServices.shared.participantPrep
    @AppStorage("transcribeLocale") private var transcriptionLocale = "auto"
    @AppStorage("detectedSpeechLocale") private var detectedSpeechLocale = ""
    @State private var recentLevels = Array(repeating: Double.zero, count: 40)
    @FocusState private var notesFocused: Bool
    @Environment(RecordingCoordinator.self) private var coordinator
    @Environment(\.modelContext) private var modelContext
    @AppStorage("ownerName") private var ownerName = "Me"
    var onClose: (() -> Void)? = nil
    var onSaved: (RecordingSession) -> Void = { _ in }

    var body: some View {
        @Bindable var coordinator = coordinator

        Group {
            if let onClose {
                recorderContent
                    .toolbar(.hidden, for: .navigationBar)
                    .safeAreaInset(edge: .top, spacing: 0) {
                        ArcaFloatingHeader {
                            ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back"), action: onClose)
                        } center: {
                            recorderTitle
                        } trailing: { EmptyView() }
                        .padding(.horizontal, 16).padding(.bottom, 4)
                        .background(ArcaTheme.bg)
                    }
            } else {
                // A pushed recorder uses the navigation stack's Back control and edge swipe.
                recorderContent
                    .toolbar(.visible, for: .navigationBar)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar { ToolbarItem(placement: .principal) { recorderTitle } }
            }
        }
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

    private var recorderContent: some View {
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
    }

    private var recorderTitle: some View {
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
    }

    private var idleView: some View {
        VStack(spacing: 22) {
            Spacer()
            recordButton
            VStack(spacing: 6) {
                Text(L("녹음할 준비가 됐어요", "Ready to record"))
                    .arcaText(.title1)
                Text(L("Arca를 누르면 바로 들어요. 녹음을 멈추면 요약, 결정, 할 일을 정리해요.",
                       "Tap Arca to start listening. When you stop, you get the summary, decisions and to-dos."))
                    .arcaText(.body)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 380)
            }

            Spacer()
        }
        .padding()
    }

    @ViewBuilder private var recordingView: some View {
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
            guard !notesFocused else { return }
            if let id = coordinator.displaySegments.last?.id {
                withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .bottom) }
            }
        }
        }
    }

    private var transcriptCard: some View {
        ArcaInfoCard {
            HStack(alignment: .firstTextBaseline) {
                Label(L("실시간 받아쓰기", "Live transcript"), systemImage: "captions.bubble")
                    .arcaText(.headline)
                Spacer(minLength: 8)
                if let liveLanguageName {
                    Text(liveLanguageName)
                        .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                }
            }
            if let notice = coordinator.captionNotice {
                Label(notice, systemImage: "captions.bubble")
                    .arcaText(.caption)
                    .foregroundStyle(ArcaTheme.mute)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if coordinator.displaySegments.isEmpty && coordinator.captionNotice == nil {
                Text(L("말씀하시면 여기에 받아 적어요", "Your words will appear here as you speak"))
                    .arcaText(.body)
                    .foregroundStyle(ArcaTheme.mute)
                    .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
            } else {
                transcriptLines
            }
        }
    }

    private var transcriptLines: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(coordinator.displaySegments) { segment in
                LiveSegmentRow(segment: segment).id(segment.id)
            }
        }
    }


    private var recordingHero: some View {
        RecordingCaptureHero(isStopping: coordinator.phase == .stopping,
                             startedAt: coordinator.startedAt, isAudioFlowing: isAudioFlowing,
                             micLevel: coordinator.micLevel, recentLevels: recentLevels)
        #if DEBUG
        .onAppear {
            if coordinator.isInertPreview {
                recentLevels = Array(repeating: coordinator.micLevel, count: 40)
            }
        }
        #endif
        .onChange(of: coordinator.micLevel) { _, level in
            recentLevels.removeFirst()
            recentLevels.append(min(1, max(0, level)))
        }
    }

    private var recordingCaption: String {
        guard let meeting = participantPrep.detectedMeeting,
              let startedAt = coordinator.startedAt,
              meeting.start <= startedAt, startedAt < meeting.end else { return L("녹음", "Recording") }
        return meeting.title
    }

    private var liveLanguageName: String? {
        guard transcriptionLocale != "auto" || !detectedSpeechLocale.isEmpty else { return nil }
        let locale = TranscriptionPrefs.liveLocale
        let displayLocale = Locale(identifier: L("ko", "en"))
        let code = locale.language.languageCode?.identifier ?? locale.identifier
        return displayLocale.localizedString(forLanguageCode: code) ?? code
    }

    private func stopRecording() {
        UIImpactFeedbackGenerator(style: .rigid).impactOccurred()
        Task {
            if let saved = await coordinator.stop(modelContext: modelContext, ownerName: ownerName) {
                UINotificationFeedbackGenerator().notificationOccurred(.success)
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
                .accessibilityIdentifier("recording-capture-health-message")
            Spacer(minLength: 0)
        }
        .font(.caption)
        .foregroundStyle(tint)
        .padding(.horizontal)
        .padding(.bottom, 10)
    }


    private var notesEditor: some View {
        @Bindable var coordinator = coordinator
        return VStack(alignment: .leading, spacing: 8) {
            Label(L("메모", "Rough notes"), systemImage: "square.and.pencil")
                .arcaText(.caption)
                .foregroundStyle(.secondary)
                .padding([.top, .horizontal])
            TextEditor(text: $coordinator.roughNotes)
                .focused($notesFocused)
                .font(ArcaFont.font(16))
                .scrollContentBackground(.hidden)
                .padding(.horizontal, 12)
        }
    }

    private var recordButton: some View {
        Button {
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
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

struct RecordingCaptureHero: View {
    let isStopping: Bool
    let startedAt: Date?
    let isAudioFlowing: Bool
    let micLevel: Double
    let recentLevels: [Double]

    var body: some View {
        VStack(spacing: 10) {
            ArcaPet(size: 176, mood: isStopping ? .thinking : .listening,
                    level: heroMicLevel)
                .frame(width: 240, height: 196)
                .background {
                    Circle().fill(heroGlow.opacity(0.22))
                        .frame(width: 180, height: 180).blur(radius: 44)
                        .accessibilityHidden(true)
                }
            if let startedAt = startedAt {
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
                }
            }
            .frame(height: 34)
            .mask {
                LinearGradient(stops: [
                    .init(color: .white.opacity(0.25), location: 0),
                    .init(color: .white, location: 0.15),
                    .init(color: .white, location: 0.85),
                    .init(color: .white.opacity(0.25), location: 1)
                ], startPoint: .leading, endPoint: .trailing)
            }
            .accessibilityLabel(L("마이크 입력 수준", "Microphone input level"))
            .accessibilityValue("\(Int(heroMicLevel * 100))%")
            .accessibilityElement(children: .ignore)

        }
        .frame(maxWidth: .infinity)
    }

    private var heroMicLevel: Double {
        micLevel
    }

    private var heroGlow: Color {
        Color(hex: 0xFF8A3D)
    }

    private func displayedLevel(at index: Int) -> Double {
        recentLevels[index]
    }

}

struct LiveSegmentRow: View {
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
