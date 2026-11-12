import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// The recording surface: live transcript on the left, the user's rough notes
/// on the right (stacked on iPhone). Volatile text breathes at lower opacity
/// and settles when finalized.
struct RecordView: View {
    @State private var idlePulse = false
    @Environment(\.dismiss) private var dismiss
    @Environment(RecordingCoordinator.self) private var coordinator
    @Environment(\.modelContext) private var modelContext
    @AppStorage("ownerName") private var ownerName = "Me"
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
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) { dismiss() }
            } center: {
                ArcaHeaderTitlePill(title: coordinator.phase == .idle
                    ? L("새 녹음", "New Recording") : L("녹음 중", "Recording"))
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
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 380)
            }

            #if os(macOS)
            Button {
                coordinator.includeSystemAudio.toggle()
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: coordinator.includeSystemAudio ? "checkmark.circle.fill" : "circle")
                        .foregroundStyle(coordinator.includeSystemAudio ? ArcaSkins.current.mid : .secondary)
                    Image(systemName: "speaker.wave.2.fill").foregroundStyle(.secondary)
                    Text(L("상대방 목소리도 녹음하기 (영상 통화·회의)", "Record the other side too (calls and meetings)"))
                        .font(.system(.callout, design: .rounded, weight: .medium))
                }
                .padding(.horizontal, 14).padding(.vertical, 9)
                .background(.white.opacity(coordinator.includeSystemAudio ? 0.10 : 0.05), in: Capsule())
                .overlay(Capsule().strokeBorder(coordinator.includeSystemAudio ? ArcaSkins.current.mid.opacity(0.5) : .white.opacity(0.08)))
            }
            .buttonStyle(.arcaPress)
            .padding(.top, 4)
            #endif
            Spacer()
        }
        .padding()
    }

    private var recordingView: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                VStack(spacing: 10) {
                    ArcaPet(size: 176, mood: coordinator.phase == .stopping ? .thinking : .listening,
                            level: coordinator.micLevel)
                        .frame(width: 240, height: 196)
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
                    ProgressView(value: Double(coordinator.micLevel))
                        .tint(ArcaTheme.o1)
                        .frame(width: 240)
                        .accessibilityLabel(L("마이크 입력 수준", "Microphone input level"))
                }
                .frame(maxWidth: .infinity)
                captureHealthBanner
                ArcaInfoCard {
                    Label(L("실시간 받아쓰기", "Live transcript"), systemImage: "captions.bubble")
                        .arcaText(.headline)
                    if coordinator.displaySegments.isEmpty {
                        Text(L("말씀하시면 여기에 받아 적어요", "Your words will appear here as you speak"))
                            .arcaText(.body).foregroundStyle(ArcaTheme.mute)
                            .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
                    } else {
                        liveTranscript.frame(height: 180)
                    }
                }
                ArcaActionCard(caption: L("녹음", "Recording"), symbol: "mic") {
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

    private var liveTranscript: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(coordinator.displaySegments) { segment in
                        LiveSegmentRow(segment: segment)
                            .id(segment.id)
                    }
                }
                .padding()
            }
            .onChange(of: coordinator.displaySegments.last?.text) {
                if let lastID = coordinator.displaySegments.last?.id {
                    withAnimation(.easeOut(duration: 0.2)) {
                        proxy.scrollTo(lastID, anchor: .bottom)
                    }
                }
            }
        }
    }

    private var notesEditor: some View {
        @Bindable var coordinator = coordinator
        return VStack(alignment: .leading, spacing: 8) {
            Label(L("메모", "Rough notes"), systemImage: "square.and.pencil")
                .font(.caption)
                .foregroundStyle(.secondary)
                .padding([.top, .horizontal])
            TextEditor(text: $coordinator.roughNotes)
                .font(.body)
                .scrollContentBackground(.hidden)
                .padding(.horizontal, 12)
        }
    }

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
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: segment.channel == .microphone ? "person.fill" : "person.2.fill")
                .font(.caption)
                .foregroundStyle(segment.channel == .microphone ? ArcaTheme.idle : .orange)
                .frame(width: 18)
                .padding(.top, 3)

            Text(segment.text)
                .arcaTypography(size: 15, lineHeight: 20)
                .foregroundStyle(ArcaTheme.ink)
                .opacity(segment.isVolatile ? 0.45 : 1.0)
                .animation(.easeOut(duration: 0.25), value: segment.isVolatile)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
