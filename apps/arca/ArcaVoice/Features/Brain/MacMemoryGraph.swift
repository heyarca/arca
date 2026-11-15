#if os(macOS)
import SwiftUI
import ArcaVoiceKit

struct MacMemoryGraph: View {
    var engine: BrainEngine
    var search: String
    @State private var offset: CGSize = .zero
    @GestureState private var dragTranslation: CGSize = .zero
    @State private var zoom: CGFloat = 1
    @GestureState private var pinchDelta: CGFloat = 1
    @State private var lastTickDate: Date?

    var body: some View {
        GeometryReader { geometry in
            TimelineView(.animation(minimumInterval: 1 / 30, paused: engine.isSettled)) { timeline in
                Canvas { context, size in
                    draw(&context, size: size)
                }
                .contentShape(Rectangle())
                .gesture(SpatialTapGesture().onEnded { tap in
                    select(at: tap.location, size: geometry.size)
                })
                .simultaneousGesture(DragGesture(minimumDistance: 6)
                    .updating($dragTranslation) { value, state, _ in state = value.translation }
                    .onEnded { value in
                        offset.width += value.translation.width
                        offset.height += value.translation.height
                    })
                .simultaneousGesture(MagnificationGesture()
                    .updating($pinchDelta) { value, state, _ in state = value }
                    .onEnded { zoom = min(max(zoom * $0, 0.5), 2.5) })
                .onChange(of: timeline.date) { _, date in step(now: date, size: geometry.size) }
                .onAppear { engine.tick(size: geometry.size) }
                .accessibilityLabel(L("기억 연결 지도", "Memory connections"))
                .accessibilityChildren {
                    ForEach(engine.nodes.filter { !engine.hiddenKinds.contains($0.kind) }) { node in
                        Button(node.label) { engine.selectedNode = node.id }
                    }
                }
            }
        }
        .clipped()
    }

    static func color(for kind: BrainEngine.NodeKind) -> Color {
        switch kind {
        case .project: return ArcaTheme.ember
        case .user: return Color(hex: 0x4C6FC0)
        case .session: return ArcaTheme.ink
        case .insight: return ArcaTheme.o1
        case .preference, .fact: return ArcaTheme.mute
        }
    }

    private func radius(for node: BrainEngine.Node, size: CGSize) -> CGFloat {
        let containmentRadius = min(size.width, size.height) * 0.42
        let spacing = sqrt(.pi * containmentRadius * containmentRadius / CGFloat(max(engine.nodes.count, 1)))
        return (12 + 18 * CGFloat(node.degree)) * min(1, spacing / 60)
    }

    private func labeledNodeIDs(_ nodes: [BrainEngine.Node], hasSearch: Bool) -> Set<String> {
        guard nodes.count > 20 else { return Set(nodes.map(\.id)) }
        let ranked = nodes.sorted { lhs, rhs in
            lhs.degree == rhs.degree ? lhs.id < rhs.id : lhs.degree > rhs.degree
        }
        var ids = Set(ranked.prefix(4).map(\.id))
        if let selected = engine.selectedNode {
            ids.insert(selected)
            for edge in engine.edgesTouching(selected) { ids.insert(edge.a); ids.insert(edge.b) }
        }
        if hasSearch {
            for node in nodes where engine.nodeMatches(node.id, query: search) { ids.insert(node.id) }
        }
        return ids
    }

    private func screenPoint(_ point: CGPoint, size: CGSize) -> CGPoint {
        let scale = zoom * pinchDelta
        return CGPoint(
            x: (point.x - size.width / 2) * scale + size.width / 2 + offset.width + dragTranslation.width,
            y: (point.y - size.height / 2) * scale + size.height / 2 + offset.height + dragTranslation.height)
    }

    private func select(at point: CGPoint, size: CGSize) {
        var closest: (id: String, distance: CGFloat)?
        for node in engine.nodes where !engine.hiddenKinds.contains(node.kind) {
            let center = screenPoint(node.position, size: size)
            let distance = hypot(center.x - point.x, center.y - point.y)
            if distance <= radius(for: node, size: size) * zoom * pinchDelta + 14,
               closest == nil || distance < closest!.distance {
                closest = (node.id, distance)
            }
        }
        engine.selectedNode = closest?.id
    }

    private func step(now: Date, size: CGSize) {
        defer { lastTickDate = now }
        guard let last = lastTickDate else { return }
        let elapsed = now.timeIntervalSince(last)
        guard elapsed > 0 else { return }
        for _ in 0..<min(3, max(1, Int((elapsed * 60).rounded()))) { engine.tick(size: size) }
    }

    private func draw(_ context: inout GraphicsContext, size: CGSize) {
        let nodes = engine.nodes.filter { !engine.hiddenKinds.contains($0.kind) }
        let positions = Dictionary(uniqueKeysWithValues: nodes.map { ($0.id, screenPoint($0.position, size: size)) })
        let selected = engine.selectedNode
        let hasSearch = !search.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let labeled = labeledNodeIDs(nodes, hasSearch: hasSearch)
        for edge in engine.edges {
            guard let a = positions[edge.a], let b = positions[edge.b] else { continue }
            let dimmed = hasSearch
                && !(engine.nodeMatches(edge.a, query: search) || engine.nodeMatches(edge.b, query: search))
            var path = Path()
            path.move(to: a)
            path.addLine(to: b)
            let color = edge.isInsight ? ArcaTheme.o1 : ArcaTheme.ink.opacity(0.16)
            context.stroke(path, with: .color(color.opacity(dimmed ? 0.28 : 1)), lineWidth: 1.5)
        }
        for node in nodes {
            guard let center = positions[node.id] else { continue }
            let matches = !hasSearch || engine.nodeMatches(node.id, query: search)
            let dimmed = hasSearch && !matches
            let r = radius(for: node, size: size) * zoom * pinchDelta
            context.drawLayer { layer in
                layer.opacity = dimmed ? 0.28 : 1
                let circle = Path(ellipseIn: CGRect(x: center.x - r, y: center.y - r, width: r * 2, height: r * 2))
                layer.fill(circle, with: .color(Self.color(for: node.kind)))
                let isSelected = node.id == selected
                let strokeWidth: CGFloat = isSelected ? 2 : 3
                let outline = Path(ellipseIn: CGRect(x: center.x - r - strokeWidth / 2,
                    y: center.y - r - strokeWidth / 2, width: r * 2 + strokeWidth, height: r * 2 + strokeWidth))
                layer.stroke(outline, with: .color(isSelected ? ArcaTheme.ink.opacity(0.9) : ArcaTheme.bg), lineWidth: strokeWidth)
                if labeled.contains(node.id) {
                    let large = node.degree >= 1.0 / 3.0 || isSelected
                    let label = node.label.count > 28 ? String(node.label.prefix(28)) + "…" : node.label
                    layer.draw(Text(label)
                        .font(ArcaFont.font(large ? 13 : 12, weight: large ? .semibold : .medium))
                        .foregroundStyle(node.degree > 0 || isSelected ? ArcaTheme.ink : ArcaTheme.dim),
                        at: CGPoint(x: center.x + r + 7, y: center.y), anchor: .leading)
                }
            }
        }
    }
}
#endif
