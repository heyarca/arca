import SwiftUI
import SwiftData
import ArcaVoiceKit
import UIKit

/// The same three-part page while the recording is still running. Notes typed
/// here are the ones the finished page shows.
struct NotetakerLivePage: View {
    var onClose: (() -> Void)?
    let onSaved: (RecordingSession) -> Void

    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var modelContext
    @Environment(RecordingCoordinator.self) private var coordinator
    @AppStorage("ownerName") private var ownerName = "Me"
    @State private var participantPrep = AppServices.shared.participantPrep
    @State private var tab = NotetakerTab.initial(.talk)
    @Namespace private var character
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    #if DEBUG
    @State private var previewLevel: Double?
    #endif
    @FocusState private var memoFocused: Bool

    var body: some View {
        @Bindable var coordinator = coordinator
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    if let title = meetingTitle { Text(title).arcaText(.title1) }
                    healthNotice
                    switch tab {
                    case .report:
                        listening(L("녹음을 끝내면 주제, 정한 것, 할 일, 일정이 여기에 정리돼요.",
                                    "When you stop, topics, decisions, to-dos and dates are written up here."))
                    case .memo:
                        TextField(L("중요한 말만 적어 두세요. 나머지는 대화에서 채워요.",
                                    "Jot down what matters. The rest comes from the transcript."),
                                  text: $coordinator.roughNotes, axis: .vertical)
                            .focused($memoFocused)
                            .font(ArcaFont.font(16)).lineSpacing(7).lineLimit(8...)
                            .accessibilityIdentifier("notetaker-memo")
                    case .talk:
                        if coordinator.displaySegments.isEmpty {
                            listening(coordinator.captionNotice
                                      ?? L("말씀하시면 여기에 받아 적어요.", "Your words will appear here as you speak."))
                        }
                        ForEach(LiveParagraph.all(coordinator.displaySegments)) { LiveParagraphRow(paragraph: $0, isLast: $0.isLast) }
                        // Text that has stopped moving looks like a recording that has.
                        if let notice = coordinator.captionNotice, !coordinator.displaySegments.isEmpty {
                            Text(notice).arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                                .fixedSize(horizontal: false, vertical: true)
                                .accessibilityIdentifier("live-caption-notice")
                        }
                        Color.clear.frame(height: 1).id(Self.bottom)
                    }
                }
                .frame(maxWidth: ArcaReading.width, alignment: .leading)
                .padding(.horizontal, ArcaReading.margin).padding(.vertical, 20)
                .frame(maxWidth: .infinity)
            }
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: coordinator.displaySegments.last?.text) {
                guard tab == .talk else { return }
                withAnimation(.smooth(duration: 0.35)) { proxy.scrollTo(Self.bottom, anchor: .bottom) }
            }
        }
        .background { ArcaBackground() }
        .foregroundStyle(ArcaTheme.ink)
        .toolbar(.hidden, for: .navigationBar)
        .navigationBarBackButtonHidden()
        .safeAreaInset(edge: .top, spacing: 0) { header }
        .safeAreaInset(edge: .bottom, spacing: 0) { recordingBar }
        .analyticsPrivate()
        .animation(reduceMotion ? nil : .smooth(duration: 0.45), value: showsHero)
        #if DEBUG
        .task { await previewSpeech() }
        #endif
    }

    private static let bottom = "live-bottom"

    /// The character is big while there is nothing to read, and moves down into
    /// the bar when the words arrive.
    private var showsHero: Bool {
        !memoFocused && (tab == .report || tab == .talk && coordinator.displaySegments.isEmpty)
    }

    private var level: Double {
        #if DEBUG
        previewLevel ?? coordinator.micLevel
        #else
        coordinator.micLevel
        #endif
    }

    private func listening(_ text: String) -> some View {
        VStack(spacing: 20) {
            ArcaListeningCharacter(size: 84, level: level, isListening: isAudioFlowing)
                .matchedGeometryEffect(id: "character", in: character)
            Text(text).arcaTypography(size: 15, lineHeight: 23).foregroundStyle(ArcaTheme.mute)
                .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: 260)
        }
        .frame(maxWidth: .infinity).padding(.top, 120)
    }

    #if DEBUG
    /// Something like speech for the Simulator, which has no recording running:
    /// a few syllables a second, and a pause after every sentence.
    private func previewSpeech() async {
        guard coordinator.isInertPreview, isAudioFlowing else { return }
        while !Task.isCancelled {
            let time = Date.now.timeIntervalSinceReferenceDate
            let speaks = time.truncatingRemainder(dividingBy: 5) < 3.6
            previewLevel = speaks ? 0.35 + 0.3 * abs(sin(time * 7)) + 0.2 * abs(sin(time * 2.3)) : 0.03
            try? await Task.sleep(for: .milliseconds(100))
        }
    }
    #endif

    private var isAudioFlowing: Bool { coordinator.captureHealth == .capturing }

    private var meetingTitle: String? {
        guard let meeting = participantPrep.detectedMeeting, let startedAt = coordinator.startedAt,
              meeting.start <= startedAt, startedAt < meeting.end else { return nil }
        return meeting.title
    }

    private var header: some View {
        VStack(spacing: 0) {
            ArcaReadingHeader {
                if let onClose { onClose() } else { dismiss() }
            } center: {
                HStack(spacing: 7) {
                    Circle().fill(isAudioFlowing ? ArcaTheme.rec : ArcaTheme.mute).frame(width: 7, height: 7)
                    Text(isAudioFlowing ? L("녹음 중", "Recording") : L("일시정지", "Paused"))
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                }
                .accessibilityElement(children: .combine)
            } trailing: { EmptyView() }
            ArcaTextTabs(selection: $tab, options: NotetakerTab.options)
                .frame(maxWidth: ArcaReading.width).padding(.horizontal, ArcaReading.margin)
        }
        .frame(maxWidth: .infinity)
        .background(ArcaTheme.bg)
    }

    private var recordingBar: some View {
        HStack(spacing: 12) {
            if !showsHero {
                ArcaListeningCharacter(size: 30, level: level, isListening: isAudioFlowing)
                    .matchedGeometryEffect(id: "character", in: character)
            }
            ArcaVoiceMeter(level: level, isListening: isAudioFlowing)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(L("마이크 입력 수준", "Microphone input level"))
                .accessibilityValue("\(Int(coordinator.micLevel * 100))%")
            if let startedAt = coordinator.startedAt, isAudioFlowing {
                Text(startedAt, style: .timer).arcaTypography(size: 15, lineHeight: 20, weight: .medium).monospacedDigit()
                    .foregroundStyle(ArcaTheme.dim)
            }
            Spacer(minLength: 0)
            Button(action: stop) {
                Text(coordinator.phase == .stopping ? L("마무리 중", "Finishing") : L("끝내기", "Stop"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                    .foregroundStyle(ArcaTheme.primaryGlyph)
                    .padding(.horizontal, 20).frame(minHeight: 40)
                    .background(ArcaTheme.primaryButton, in: Capsule())
                    .contentShape(.interaction, Rectangle().inset(by: -6))
            }
            .buttonStyle(.arcaPress)
            .disabled(coordinator.phase == .stopping)
            .accessibilityIdentifier("notetaker-stop")
        }
        .padding(.leading, 16).padding(.trailing, 6).frame(maxWidth: ArcaReading.width, minHeight: 52)
        .background(ArcaTheme.surface, in: Capsule())
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .padding(.horizontal, ArcaReading.margin).padding(.vertical, 8)
        .frame(maxWidth: .infinity)
        .background { NotetakerBarBackdrop() }
    }

    /// Dead audio under a running page must be said out loud.
    @ViewBuilder private var healthNotice: some View {
        switch coordinator.captureHealth {
        case .capturing: EmptyView()
        case .interrupted(let reason), .stopped(let reason):
            Text(reason).arcaTypography(size: 15, lineHeight: 22).foregroundStyle(ArcaTheme.o1)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("recording-capture-health-message")
        }
    }

    private func stop() {
        UIImpactFeedbackGenerator(style: .rigid).impactOccurred()
        memoFocused = false
        Task {
            if let saved = await coordinator.stop(modelContext: modelContext, ownerName: ownerName) {
                UINotificationFeedbackGenerator().notificationOccurred(.success)
                onSaved(saved)
            }
        }
    }
}

/// Neighbouring pieces of live text read as one paragraph.
struct LiveParagraph: Identifiable {
    let id: UUID
    let start: TimeInterval
    /// Nil when only the microphone is heard: then there is nobody to tell apart.
    let speaker: String?
    private(set) var settled: String
    /// What the recognizer may still change.
    private(set) var open = ""
    private(set) var isLast = false

    static func all(_ segments: [LiveSegment]) -> [LiveParagraph] {
        let channels = Set(segments.map(\.channel))
        var paragraphs: [LiveParagraph] = [], last: LiveSegment?
        for segment in segments where !segment.text.isEmpty {
            if let last, last.channel == segment.channel, segment.start - last.end < 4,
               paragraphs[paragraphs.count - 1].settled.count < 160, !last.isVolatile {
                paragraphs[paragraphs.count - 1].add(segment)
            } else {
                var paragraph = LiveParagraph(
                    id: segment.id, start: segment.start,
                    speaker: channels.count < 2 ? nil
                        : segment.channel == .microphone ? L("마이크", "Microphone") : L("상대", "Other"),
                    settled: "")
                paragraph.add(segment)
                paragraphs.append(paragraph)
            }
            last = segment
        }
        if !paragraphs.isEmpty { paragraphs[paragraphs.count - 1].isLast = true }
        return paragraphs
    }

    private mutating func add(_ segment: LiveSegment) {
        let space = settled.isEmpty ? "" : " "
        if segment.isVolatile { open = space + segment.text } else { settled += space + segment.text }
    }

    var text: AttributedString {
        var tail = AttributedString(open)
        tail.foregroundColor = ArcaTheme.mute.opacity(0.7)
        return AttributedString(settled) + tail
    }
}

private struct LiveParagraphRow: View {
    let paragraph: LiveParagraph
    let isLast: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 7) {
                if let speaker = paragraph.speaker { Text(speaker).fontWeight(.semibold) }
                Text(Duration.seconds(paragraph.start).formatted(.time(pattern: .minuteSecond))).monospacedDigit()
            }
            .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
            Text(paragraph.text).arcaTypography(size: 16, lineHeight: 26, tracking: -0.16)
                .foregroundStyle(isLast ? ArcaTheme.ink : ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .transition(.opacity.combined(with: .offset(y: 10)))
    }
}
