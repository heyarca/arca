#if os(macOS)
import SwiftUI
import ArcaVoiceKit
import SwiftData

struct MacMemoryPane: View {
    @Binding var search: String
    @Environment(\.modelContext) private var context
    @Environment(\.colorScheme) private var scheme
    @State var engine = BrainEngine()
    @State private var searchExpanded = false
    @FocusState private var searchFocused: Bool
    @State private var pulseOn = false
    @State private var memoryToForget: String?

    var body: some View {
        VStack(spacing: 0) {
            header
            VStack(spacing: 10) {
                if searchExpanded {
                    TextField(L("기억 검색", "Search memories"), text: $search)
                        .textFieldStyle(.plain)
                        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                        .padding(.horizontal, 16).frame(height: 43)
                        .background(ArcaTheme.surface, in: Capsule())
                        .frame(maxWidth: 394)
                        .focused($searchFocused)
                        .onExitCommand { searchExpanded = false }
                }
                ViewThatFits(in: .horizontal) {
                    filters
                    ScrollView(.horizontal, showsIndicators: false) { filters }
                }
                ZStack {
                    if engine.nodes.isEmpty {
                        emptyState
                    } else {
                        MacMemoryGraph(engine: engine, search: search)
                    }
                }
                .contextMenu { graphMenu }
                .frame(maxWidth: 1160, maxHeight: 640)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .overlay(alignment: .topTrailing) {
                    if let id = engine.selectedNode, let node = engine.node(id) {
                        selectedMemory(node)
                            .frame(width: 394)
                            .padding(.top, 8)
                    }
                }
            }
            .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 16)
        }
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
        .overlay(alignment: .topTrailing) {
            if let error = engine.lastError {
                Text(error)
                    .arcaTypography(size: 13, lineHeight: 16)
                    .padding(12)
                    .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 14))
                    .frame(maxWidth: 394).padding(.top, 64).padding(.trailing, 16)
                    .accessibilityLabel(L("연결 오류: ", "Connection error: ") + error)
            }
        }
        .task { engine.load(context: context) }
        .onChange(of: engine.isWeaving) { _, weaving in
            if weaving {
                withAnimation(.easeInOut(duration: 0.7).repeatForever(autoreverses: true)) { pulseOn = true }
            } else {
                withAnimation(.easeOut(duration: 0.3)) { pulseOn = false }
            }
        }
        .task(id: engine.lastError) {
            guard let error = engine.lastError else { return }
            do { try await Task.sleep(for: .seconds(4)) } catch { return }
            if engine.lastError == error { engine.lastError = nil }
        }
        .confirmationDialog(L("이 기억을 지울까요?", "Forget this memory?"), isPresented: Binding(
            get: { memoryToForget != nil },
            set: { if !$0 { memoryToForget = nil } }
        )) {
            Button(L("잊기", "Forget"), role: .destructive) {
                if let id = memoryToForget { engine.delete(nodeId: id, context: context) }
                memoryToForget = nil
            }
        }
    }

    private var header: some View {
        ZStack {
            Text(L("기억", "Memory"))
                .arcaTypography(size: 17, lineHeight: 22, weight: .medium, tracking: -0.17)
                .padding(.horizontal, 16).frame(height: 42)
                .arcaGlass(radius: 21, desktop: true)
                .contextMenu { graphMenu }
            HStack(spacing: 8) {
                Spacer()
                Button {
                    searchExpanded.toggle()
                    searchFocused = searchExpanded
                } label: {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 20, weight: .medium))
                        .frame(width: 43, height: 43)
                        .arcaGlass(radius: 21.5, desktop: true)
                }
                .accessibilityLabel(L("기억 검색", "Search memories"))
                .help(L("기억 검색", "Search memories"))
                Button {
                    Task { await engine.weaveInsights(context: context) }
                } label: {
                    Text(engine.isWeaving ? L("정리하는 중이에요", "Connecting") : L("기억 정리하기", "Connect the dots"))
                        .arcaTypography(size: 17, lineHeight: 22, weight: .medium, tracking: -0.17)
                        .padding(.horizontal, 16).frame(height: 42)
                        .arcaGlass(radius: 21, desktop: true)
                        .opacity(pulseOn ? 0.5 : 1)
                }
                .disabled(engine.isWeaving)
            }
        }
        .buttonStyle(.plain)
        .frame(height: 43)
        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8)
    }

    private var filters: some View {
        let counts = Dictionary(grouping: engine.nodes, by: \.kind).mapValues(\.count)
        return HStack(spacing: 8) {
            filter(L("전체", "All") + " \(engine.nodes.count)", selected: engine.hiddenKinds.isEmpty) {
                engine.hiddenKinds.removeAll()
            }
            ForEach(BrainEngine.NodeKind.allCases, id: \.self) { kind in
                let hidden = engine.hiddenKinds.contains(kind)
                filter("\(kind.label) \(counts[kind] ?? 0)", selected: !engine.hiddenKinds.isEmpty && !hidden) {
                    if hidden { engine.hiddenKinds.remove(kind) } else { engine.hiddenKinds.insert(kind) }
                }
                .opacity(hidden ? 0.45 : 1)
                .accessibilityValue(hidden ? L("숨김", "Hidden") : L("표시됨", "Shown"))
                .help(hidden ? L("이 종류 표시", "Show this kind") : L("이 종류 숨기기", "Hide this kind"))
            }
        }
        .fixedSize(horizontal: true, vertical: false)
    }

    private func filter(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                .padding(.horizontal, 16).frame(height: 40)
                .background(selected ? ArcaTheme.surface3 : ArcaTheme.surface, in: Capsule())
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder private var graphMenu: some View {
        Text(L("연결 \(engine.edges.count)개", "\(engine.edges.count) links"))
        Button(L("다시 배치하기", "Rearrange"), systemImage: "arrow.clockwise") {
            engine.load(context: context)
            engine.reheat(1)
        }
    }

    private func selectedMemory(_ node: BrainEngine.Node) -> some View {
        let links = engine.edgesTouching(node.id)
        let linkedNodes = links.compactMap { engine.node($0.a == node.id ? $0.b : $0.a) }
        let insightLines = links.filter(\.isInsight).compactMap(\.insightText)
        let fullText = engine.text(for: node.id)
        let text = fullText.isEmpty ? node.label : fullText
        return ArcaInfoCard {
            ViewThatFits(in: .vertical) {
                memoryFields(node, text: text, linkedNodes: linkedNodes, insightLines: insightLines)
                    .fixedSize(horizontal: false, vertical: true)
                ScrollView {
                    memoryFields(node, text: text, linkedNodes: linkedNodes, insightLines: insightLines)
                }
                .frame(height: 440)
            }
            .frame(maxHeight: 440, alignment: .top)
            .fixedSize(horizontal: false, vertical: true)
        }
        .shadow(color: .black.opacity(scheme == .dark ? 0.2 : 0.05), radius: 6, y: 2)
        .shadow(color: .black.opacity(scheme == .dark ? 0.4 : 0.1), radius: 32, y: 12)
        .contextMenu {
            CopyButton(text: { text }, title: L("복사", "Copy"), compact: false)
            if !linkedNodes.isEmpty {
                Menu(L("연결된 생각", "Linked thoughts")) {
                    ForEach(linkedNodes) { other in
                        Button(other.label) { engine.selectedNode = other.id }
                    }
                }
            }
            Button(L("닫기", "Close"), systemImage: "xmark") { engine.selectedNode = nil }
            if node.kind != .session {
                Divider()
                Button(L("잊기", "Forget"), systemImage: "trash", role: .destructive) {
                    memoryToForget = node.id
                }
            }
        }
        .onExitCommand { engine.selectedNode = nil }
    }

    private func memoryFields(_ node: BrainEngine.Node, text: String,
                              linkedNodes: [BrainEngine.Node], insightLines: [String]) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 5) {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "point.3.connected.trianglepath.dotted")
                        .font(.system(size: 20, weight: .medium)).frame(width: 20, height: 20)
                    Text(text)
                        .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
                Text(L("기억한 날짜: ", "Remembered ") + node.createdAt.formatted(date: .abbreviated, time: .shortened))
                    .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
            }
            ArcaInfoFields {
                ArcaInfoField(label: L("종류", "Kind"), value: node.kind.label)
                if !node.source.isEmpty {
                    ArcaInfoField(label: L("출처", "From"), value: sourceLabel(node.source))
                }
                if !linkedNodes.isEmpty {
                    ArcaInfoField(label: L("연결된 생각", "Linked to"), value: linkedNodes.map(\.label).joined(separator: ", "))
                }
                if !insightLines.isEmpty {
                    ArcaInfoField(label: L("이어진 인사이트", "Linked insights"), value: insightLines.joined(separator: "\n"))
                }
            }
        }
    }

    private func sourceLabel(_ source: String) -> String {
        switch source {
        case "chat": return L("대화", "Chat")
        case "meeting": return L("회의", "Meeting")
        case "brain": return L("브레인", "Brain")
        case "manual": return L("직접 입력", "Manual")
        case "membase": return "Membase"
        case "obsidian": return "Obsidian"
        case "session": return L("회의록", "Meeting note")
        default: return source
        }
    }

    private var emptyState: some View {
        VStack(spacing: 14) {
            HStack(spacing: 10) {
                ForEach(BrainEngine.NodeKind.allCases, id: \.self) { kind in
                    Circle().fill(MacMemoryGraph.color(for: kind)).frame(width: 24, height: 24)
                }
            }
            Text(L("아직 기억이 없어요", "No memories yet"))
                .arcaTypography(size: 20, lineHeight: 26, weight: .semibold)
            Text(L("녹음하거나 대화하면 여기에 기억이 생겨요.", "Record or chat, and your memories show up here."))
                .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
            Button(L("새로고침하기", "Refresh"), systemImage: "arrow.clockwise") {
                engine.load(context: context)
            }
            .buttonStyle(.plain).foregroundStyle(ArcaTheme.link)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
#endif
