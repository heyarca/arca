import SwiftUI
import SwiftData
import ArcaVoiceKit
import UIKit

/// Live capture, transcript and rough notes. Volatile text settles when finalized.
struct RecordView: View {
    @State private var participantPrep = AppServices.shared.participantPrep
    @AppStorage("transcribeLocale") private var transcriptionLocale = "auto"
    @AppStorage("detectedSpeechLocale") private var detectedSpeechLocale = ""
    @State private var recentLevels = Array(repeating: Double.zero, count: 40)
    @FocusState private var notesFocused: Bool
    @Environment(RecordingCoordinator.self) private var coordinator
    @Environment(\.modelContext) private var modelContext
    @Environment(\.dismiss) private var dismiss
    @AppStorage("ownerName") private var ownerName = "Me"
    var onClose: (() -> Void)? = nil
    var onSaved: (RecordingSession) -> Void = { _ in }

    var body: some View {
        @Bindable var coordinator = coordinator

        recorderContent
            .toolbar(.hidden, for: .navigationBar)
            .navigationBarBackButtonHidden()
            .safeAreaInset(edge: .top, spacing: 0) {
                ArcaReadingHeader {
                    if let onClose { onClose() } else { dismiss() }
                } center: { recorderTitle } trailing: { EmptyView() }
                .background(ArcaTheme.bg)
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
        HStack(spacing: 7) {
            if coordinator.phase != .idle {
                Circle().fill(isAudioFlowing ? ArcaTheme.rec : ArcaTheme.mute).frame(width: 7, height: 7)
                    .accessibilityLabel(isAudioFlowing ? L("녹음 중", "Recording") : L("일시정지", "Paused"))
            }
            Text(coordinator.phase == .idle ? L("새 녹음", "New Recording") : L("녹음 중", "Recording"))
                .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                .lineLimit(1).minimumScaleFactor(0.7)
        }
    }

    /// Where the character waits is where it listens on the next page.
    private var idleView: some View {
        VStack(spacing: 0) {
            Spacer(minLength: 0)
            ArcaListeningCharacter(size: 84, level: 0)
            Text(L("녹음할 준비가 됐어요", "Ready to record"))
                .arcaText(.title2).padding(.top, 20)
            Text(L("끝내면 요약, 정한 것, 할 일을 정리해 둘게요.", "When you stop, you get the summary, decisions and to-dos."))
                .arcaTypography(size: 15, lineHeight: 23).foregroundStyle(ArcaTheme.mute)
                .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: 260).padding(.top, 6)
            Spacer(minLength: 0)
            Spacer(minLength: 0)
            recordButton
        }
        .frame(maxWidth: ArcaReading.width)
        .padding(.horizontal, ArcaReading.margin).padding(.vertical, 8)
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
            Text(L("녹음하기", "Record")).arcaTypography(size: 16, lineHeight: 22, weight: .semibold, tracking: -0.16)
                .foregroundStyle(ArcaTheme.primaryGlyph)
                .frame(maxWidth: .infinity, minHeight: 52)
                .background(ArcaTheme.primaryButton, in: Capsule())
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
