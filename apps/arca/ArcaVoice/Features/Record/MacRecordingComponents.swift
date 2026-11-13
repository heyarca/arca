#if os(macOS)
import SwiftUI
import ArcaVoiceKit

struct MacRecordingColumns<Hero: View, Transcript: View, Notes: View>: View {
    @ViewBuilder var hero: () -> Hero
    @ViewBuilder var transcript: (CGFloat) -> Transcript
    @ViewBuilder var notes: () -> Notes

    var body: some View {
        GeometryReader { geometry in
            if geometry.size.width >= 848 {
                // 900pt reference window minus root border, header and stop footer.
                let referenceBodyHeight: CGFloat = 900 - 2 - 65 - 80
                let transcriptHeight = 196 + max(0, geometry.size.height - referenceBodyHeight)
                HStack(alignment: .top, spacing: 12) {
                    hero().frame(maxWidth: 394)
                    VStack(spacing: 12) {
                        transcript(transcriptHeight)
                        notes().fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: 0)
                    }
                    .frame(maxWidth: 394, maxHeight: .infinity, alignment: .top)
                }
                .frame(maxWidth: 800, maxHeight: .infinity, alignment: .top)
                .padding(.horizontal, 24).padding(.top, 12).padding(.bottom, 16)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            } else {
                ScrollView {
                    VStack(spacing: 14) {
                        hero()
                        transcript(196)
                        notes()
                    }
                    .frame(maxWidth: 394)
                    .padding(.horizontal, 24).padding(.top, 12).padding(.bottom, 16)
                    .frame(maxWidth: .infinity)
                }
            }
        }
    }
}

struct MacLiveTranscriptCard: View {
    let segments: [LiveSegment]
    let languageName: String?
    var height: CGFloat = 196

    var body: some View {
        ArcaInfoCard {
            HStack(spacing: 8) {
                Image(systemName: "captions.bubble")
                    .font(.system(size: 20)).frame(width: 20, height: 20)
                Text(L("실시간 받아쓰기", "Live transcript"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                Spacer(minLength: 8)
                if let languageName {
                    Text(languageName)
                        .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.dim)
                }
            }
            ScrollViewReader { proxy in
                ScrollView {
                    if segments.isEmpty {
                        Text(L("말씀하시면 여기에 받아 적어요", "Your words will appear here as you speak"))
                            .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                            .foregroundStyle(ArcaTheme.mute)
                            .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
                    } else {
                        VStack(alignment: .leading, spacing: 12) {
                            ForEach(segments) { segment in
                                LiveSegmentRow(segment: segment).id(segment.id)
                            }
                        }
                        .textSelection(.enabled)
                    }
                }
                .onAppear {
                    if let id = segments.last?.id { proxy.scrollTo(id, anchor: .bottom) }
                }
                .onChange(of: segments.last?.text) {
                    if let id = segments.last?.id {
                        withAnimation(.easeOut(duration: 0.2)) {
                            proxy.scrollTo(id, anchor: .bottom)
                        }
                    }
                }
            }
        }
        .frame(height: height)
    }
}

struct MacRecordingNotesCard: View {
    @Binding var notes: String

    var body: some View {
        ArcaInfoCard {
            HStack(spacing: 8) {
                Image(systemName: "square.and.pencil").font(.system(size: 20)).frame(width: 20, height: 20)
                Text(L("메모", "Rough notes"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
            }
            TextEditor(text: $notes)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .scrollContentBackground(.hidden)
                .frame(height: 80)
                .accessibilityLabel(L("메모", "Rough notes"))
            Text(L("이야기하며 메모하세요. 녹음을 멈추면 ARCA가 정리해요.",
                   "Type while you talk. ARCA cleans this up after you stop."))
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.mute)
        }
    }
}
#endif
