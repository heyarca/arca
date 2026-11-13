#if DEBUG && os(macOS)
import SwiftUI

extension MacMemoryPane {
    init(search: Binding<String>, previewEngine: BrainEngine) {
        self.init(search: search)
        _engine = State(initialValue: previewEngine)
    }
}

@MainActor
enum MacMemoryFixtures {
    static func selected() -> BrainEngine {
        let engine = BrainEngine()
        let remembered = Date(timeIntervalSince1970: 1_794_528_240)
        let samples: [(String, BrainEngine.NodeKind, CGPoint, Double)] = [
            ("Lighthouse release", .project, CGPoint(x: 580, y: 300), 1),
            ("Mina prefers email", .user, CGPoint(x: 380, y: 200), 0.5556),
            ("Release planning", .session, CGPoint(x: 640, y: 190), 0.5556),
            ("Mina reviews the draft by Friday", .insight, CGPoint(x: 420, y: 430), 0.3333),
            ("Release checklist", .fact, CGPoint(x: 740, y: 470), 0.3333),
            ("Northstar studio", .fact, CGPoint(x: 250, y: 330), 0.2222),
            ("Annual plan first", .preference, CGPoint(x: 900, y: 400), 0.2222),
            ("Design review", .session, CGPoint(x: 520, y: 100), 0.2222),
            ("Oslo workshop", .fact, CGPoint(x: 600, y: 520), 0.1111),
            ("Jules works remotely", .user, CGPoint(x: 180, y: 180), 0),
            ("Usage report", .fact, CGPoint(x: 1000, y: 300), 0),
            ("Room 2C", .fact, CGPoint(x: 130, y: 470), 0)
        ]
        engine.nodes = samples.enumerated().map { index, sample in
            BrainEngine.Node(id: "preview-\(index)", label: sample.0, kind: sample.1, weight: 0.5,
                position: sample.2, createdAt: remembered, source: sample.1 == .session ? "session" : "chat",
                seeded: true, degree: sample.3)
        }
        let pairs = [(0, 1), (0, 2), (0, 3), (0, 4), (1, 3), (1, 5), (2, 6),
                     (2, 7), (2, 1), (4, 2), (0, 8), (1, 9), (6, 10), (3, 11)]
        engine.edges = pairs.enumerated().map { index, pair in
            BrainEngine.Edge(id: "preview-edge-\(index)", a: "preview-\(pair.0)", b: "preview-\(pair.1)", strength: 0.5)
        }
        for _ in 0..<320 { engine.tick(size: CGSize(width: 1160, height: 640)) }
        for index in engine.nodes.indices {
            engine.nodes[index].position = samples[index].2
            engine.nodes[index].velocity = .zero
        }
        engine.selectedNode = "preview-3"
        return engine
    }
}
#endif
