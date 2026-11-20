#if os(macOS)
import SwiftUI
import ArcaVoiceKit

struct MacRecordingColumns<Hero: View, Transcript: View, Notes: View>: View {
    @ViewBuilder var hero: () -> Hero
    @ViewBuilder var transcript: (CGFloat) -> Transcript
    @ViewBuilder var notes: () -> Notes
    @State private var notesHeight: CGFloat = 0

    var body: some View {
        GeometryReader { geometry in
            if geometry.size.width >= 848 {
                let transcriptHeight = max(0, geometry.size.height - 12 - 16 - notesHeight - 12)
                HStack(alignment: .top, spacing: 12) {
                    hero().frame(maxWidth: 394)
                    VStack(spacing: 12) {
                        transcript(transcriptHeight)
                        notes().fixedSize(horizontal: false, vertical: true)
                            .background {
                                GeometryReader { geometry in
                                    Color.clear.preference(key: MacRecordingNotesHeight.self,
                                                           value: geometry.size.height)
                                }
                            }
                        Spacer(minLength: 0)
                    }
                    .frame(maxWidth: 394, maxHeight: .infinity, alignment: .top)
                    .onPreferenceChange(MacRecordingNotesHeight.self) { notesHeight = $0 }
                }
                .frame(maxWidth: 800, maxHeight: .infinity, alignment: .top)
                .padding(.horizontal, 24).padding(.top, 12).padding(.bottom, 16)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            } else {
                ScrollView {
                    VStack(spacing: 14) {
                        hero()
                        transcript(max(0, geometry.size.height - 12 - 16))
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
    let height: CGFloat
    @State private var contentHeight: CGFloat = 0
    @State private var headerHeight: CGFloat = 20

    var body: some View {
        ArcaInfoCard {
            HStack(spacing: 8) {
                Image(systemName: "text.rectangle")
                    .font(.system(size: 15, weight: .medium)).frame(width: 20, height: 20)
                Text(L("실시간 받아쓰기", "Live transcript"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                Spacer(minLength: 8)
                if let languageName {
                    Text(languageName)
                        .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.dim)
                }
            }
            .background {
                GeometryReader { geometry in
                    Color.clear.preference(key: MacTranscriptHeights.self,
                                           value: ["header": geometry.size.height])
                }
            }
            ScrollViewReader { proxy in
                ScrollView {
                    Group {
                        if segments.isEmpty {
                            Text(L("말씀하시면 여기에 받아 적어요", "Your words will appear here as you speak"))
                                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                                .foregroundStyle(ArcaTheme.mute)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        } else {
                            VStack(alignment: .leading, spacing: 12) {
                                ForEach(segments) { segment in
                                    LiveSegmentRow(segment: segment).id(segment.id)
                                }
                            }
                            .textSelection(.enabled)
                        }
                    }
                    .background {
                        GeometryReader { geometry in
                            Color.clear.preference(key: MacTranscriptHeights.self,
                                                   value: ["content": geometry.size.height])
                        }
                    }
                }
                .frame(height: min(contentHeight, max(0, height - 21 - 18 - headerHeight - 12)))
                .onAppear {
                    if let id = segments.last?.id { proxy.scrollTo(id, anchor: .bottom) }
                }
                .onChange(of: contentHeight) {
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
        .onPreferenceChange(MacTranscriptHeights.self) { heights in
            if let value = heights["content"] { contentHeight = value }
            if let value = heights["header"] { headerHeight = value }
        }
    }
}

private struct MacRecordingNotesHeight: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

private struct MacTranscriptHeights: PreferenceKey {
    static let defaultValue: [String: CGFloat] = [:]
    static func reduce(value: inout [String: CGFloat], nextValue: () -> [String: CGFloat]) {
        value.merge(nextValue(), uniquingKeysWith: { _, next in next })
    }
}

struct MacRecordingNotesCard: View {
    @Binding var notes: String
    @State private var focusRequest = 0

    var body: some View {
        ArcaInfoCard {
            HStack(spacing: 8) {
                Image(systemName: "square.and.pencil").font(.system(size: 20)).frame(width: 20, height: 20)
                Text(L("메모", "Rough notes"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
            }
            MacGrowingTextEditor(text: $notes, focusRequest: focusRequest)
            Text(L("이야기하며 메모하세요. 녹음을 멈추면 Arca가 정리해요.",
                   "Type while you talk. Arca cleans this up after you stop."))
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.mute)
        }
        .contentShape(Rectangle())
        .simultaneousGesture(TapGesture().onEnded { focusRequest += 1 })
    }
}
#endif
