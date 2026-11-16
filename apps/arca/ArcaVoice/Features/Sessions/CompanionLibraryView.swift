#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct CompanionLibraryView: View {
    @Environment(RecordingCoordinator.self) private var coordinator
    @Binding var selectedSession: RecordingSession?
    @Binding var showRecorder: Bool
    @Binding var mode: ArcaSection
    @State private var searchText = ""
    @State private var isSearching = false
    @State private var wikiChapter: Int?
    @FocusState private var searchFocused: Bool

    private var showingWiki: Bool { mode == .wiki }

    var body: some View {
        HStack(spacing: 0) {
            VStack(spacing: 14) {
                listHeader
                segments
                if showingWiki {
                    MacWikiChapterList(selection: $wikiChapter, searchText: searchText)
                } else {
                    SessionListView(selection: $selectedSession, searchText: searchText,
                                    isSearching: isSearching, showRecorder: $showRecorder)
                }
            }
            .padding(.top, 14).padding(.horizontal, 12).padding(.bottom, 12)
            .frame(width: 300)
            .frame(maxHeight: .infinity, alignment: .top)
            ArcaTheme.line.frame(width: 1)
            Group {
                if showingWiki {
                    UserWikiScreen(chapterNumber: wikiChapter)
                } else {
                    recordingDetail
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(ArcaTheme.bg)
        .onChange(of: selectedSession) { _, newValue in
            if newValue != nil {
                showRecorder = false
                mode = .library
            }
        }
        .onChange(of: showRecorder) { _, newValue in
            if newValue { mode = .library }
        }
    }

    private var listHeader: some View {
        HStack(spacing: 8) {
            if isSearching {
                TextField("", text: $searchText)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 15, lineHeight: 20)
                    .arcaPlaceholder(L("라이브러리 검색", "Search Library"), isEmpty: searchText.isEmpty,
                                     size: 15, lineHeight: 20, tracking: 0)
                    .focused($searchFocused)
                    .onAppear { searchFocused = true }
                    .onExitCommand { closeSearch() }
            } else {
                Text(L("라이브러리", "Library"))
                    .arcaTypography(size: 22, lineHeight: 28, weight: .bold, tracking: -0.352)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            Button {
                if isSearching { closeSearch() }
                else { isSearching = true }
            } label: {
                Image(systemName: isSearching ? "xmark" : "magnifyingglass")
                    .font(.system(size: 18, weight: .medium))
                    .frame(width: 36, height: 36)
                    .arcaGlass(radius: 18, desktop: true)
            }
            .buttonStyle(.plain)
            .arcaInteractiveCursor()
            .accessibilityLabel(isSearching ? L("검색 닫기", "Close search") : L("검색", "Search"))
            .help(isSearching ? L("검색 닫기", "Close search") : L("검색", "Search"))
        }
        .foregroundStyle(ArcaTheme.ink)
        .padding(.leading, 8).padding(.trailing, 2)
        .frame(height: 44)
    }

    private var segments: some View {
        HStack(spacing: 0) {
            segment(L("녹음", "Recordings"), wiki: false)
            segment(L("위키", "Wiki"), wiki: true)
        }
        .padding(4)
        .arcaGlass(radius: 22, desktop: true)
    }

    private func segment(_ title: String, wiki: Bool) -> some View {
        Button {
            mode = wiki ? .wiki : .library
            if wiki { showRecorder = false }
        } label: {
            Text(title)
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                .foregroundStyle(showingWiki == wiki ? ArcaTheme.ink : ArcaTheme.mute)
                .frame(maxWidth: .infinity).frame(height: 36)
                .contentShape(Capsule())
                .background(showingWiki == wiki ? ArcaTheme.surface3 : .clear, in: Capsule())
        }
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
        .accessibilityAddTraits(showingWiki == wiki ? .isSelected : [])
    }

    @ViewBuilder private var recordingDetail: some View {
        if showRecorder || (coordinator.phase != .idle && selectedSession == nil) {
            RecordView { saved in
                showRecorder = false
                selectedSession = saved
            }
        } else if let selectedSession {
            SessionDetailView(session: selectedSession)
                .id(selectedSession.persistentModelID)
                .safeAreaInset(edge: .top, spacing: 0) {
                    if coordinator.phase != .idle {
                        Button {
                            self.selectedSession = nil
                            showRecorder = true
                        } label: {
                            HStack(spacing: 8) {
                                Circle().fill(ArcaTheme.recording).frame(width: 8, height: 8)
                                Text(L("녹음 중이에요 · 녹음 화면 보기", "Recording · Back to live view"))
                                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                            }
                            .foregroundStyle(ArcaTheme.ink)
                            .padding(.horizontal, 12).padding(.vertical, 7)
                            .arcaGlass(radius: 18, desktop: true)
                        }
                        .buttonStyle(.arcaPress)
                        .padding(.vertical, 8)
                    }
                }
        } else {
            ArcaEmptyState(
                title: L("녹음을 고르거나 새로 녹음하세요", "Pick a recording or start a new one"),
                message: L("⌘N을 누르면 바로 녹음해요.", "Press ⌘N to start recording."))
        }
    }

    private func closeSearch() {
        searchText = ""
        isSearching = false
        searchFocused = false
    }
}

struct MacLibraryRowSurface: ViewModifier {
    var selected: Bool
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, 12).padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                if selected {
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .fill(ArcaTheme.surface2)
                        .overlay {
                            RoundedRectangle(cornerRadius: 18, style: .continuous)
                                .strokeBorder(ArcaTheme.ink.opacity(0.05), lineWidth: 1)
                        }
                        .shadow(color: .black.opacity(scheme == .light ? 0.04 : 0.16), radius: 2, y: 1)
                }
            }
            .contentShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
            .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
#endif
