#if os(macOS) && DEBUG
import AppKit
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacThisMacPreviews {
    static func render(to directory: URL) {
        MacBrowserPreviews.render(to: directory)
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self,
                             SessionNote.self, TodoTask.self, TaskStep.self, ChatLogEntry.self, MemoryFact.self,
                             ReplyProposal.self, ActionProposal.self])
        let container = try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        let now = Date.now
        let titles = ["Fictional Juniper design and build review", "Fictional Rowan project planning", "가상의 제품 회의와 다음 분기 고객 인터뷰 정리"]
        let digests = titles.enumerated().map { index, title in
            let session = RecordingSession(title: title, source: .dayLog, createdAt: now.addingTimeInterval(-Double(index + 1) * 86400))
            session.state = .ready
            container.mainContext.insert(session)
            return session
        }
        try? container.mainContext.save()
        MacConditionPreviews.render(to: directory, container: container)
        let summaries = [
            DayLogAppSummary(bundleId: "fixture.canvas", appName: "Canvas", seconds: 8040, lastActiveAt: now),
            DayLogAppSummary(bundleId: "fixture.workshop", appName: "Workshop", seconds: 5520, lastActiveAt: now.addingTimeInterval(-1200)),
            DayLogAppSummary(bundleId: "fixture.navigator", appName: "Navigator", seconds: 3480, lastActiveAt: now.addingTimeInterval(-2400)),
            DayLogAppSummary(bundleId: "fixture.messages", appName: "Messages", seconds: 2460, lastActiveAt: now.addingTimeInterval(-3600)),
            DayLogAppSummary(bundleId: "fixture.calls", appName: "Calls", seconds: 1080, lastActiveAt: now.addingTimeInterval(-4800))
        ]
        let snapshots = (0..<6).map { index -> URL in
            let url = directory.appendingPathComponent("fixture-screen-\(index).png")
            let image = NSImage(size: NSSize(width: 224, height: 140), flipped: false) { _ in
                NSColor.white.setFill()
                NSRect(x: 0, y: 0, width: 224, height: 140).fill()
                NSColor(calibratedWhite: 0.9, alpha: 1).setFill()
                for row in 0..<3 {
                    NSBezierPath(roundedRect: NSRect(x: 20, y: 105 - row * 20,
                        width: 120 + (row % 2) * 40, height: 10), xRadius: 5, yRadius: 5).fill()
                }
                return true
            }
            if let data = image.tiffRepresentation,
               let bitmap = NSBitmapImageRep(data: data),
               let png = bitmap.representation(using: .png, properties: [:]) { try? png.write(to: url) }
            return url
        }
        for scheme in [ColorScheme.light, .dark] {
            for state in ["", "-empty", "-error", "-long-ko", "-many"] {
                let engine = state == "-empty" ? BrainEngine() : MacMemoryFixtures.selected()
                if state == "-error" { engine.lastError = "Fictional error: connecting memories failed." }
                if state == "-long-ko", !engine.nodes.isEmpty {
                    engine.nodes[3].label = "가상의 아주 긴 회의 기억: 다음 분기 고객 인터뷰 결과와 제품 요구 사항을 금요일까지 검토하기로 했어요"
                }
                if state == "-many" {
                    for index in 0..<60 {
                        engine.nodes.append(BrainEngine.Node(id: "extra-\(index)", label: "Fictional memory \(index)",
                            kind: .fact, weight: 0.5, position: CGPoint(x: 40 + (index % 10) * 100, y: 60 + (index / 10) * 80),
                            createdAt: now, source: "chat", seeded: true, degree: 0))
                    }
                }
                let shell = CompanionHomeView(initialSection: .memory).modelContainer(container)
                    .overlay(alignment: .trailing) {
                        MacMemoryPane(search: .constant(""), previewEngine: engine)
                            .modelContainer(container).frame(width: 1206, height: 898).padding(.trailing, 1)
                    }
                MacWindowPreviews.capture(shell, size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("mac-memory\(state)-\(scheme == .light ? "light" : "dark").png"))
            }
            for state in ["", "-empty", "-loading", "-error", "-long-ko", "-many"] {
                var apps = summaries
                if state == "-long-ko" { apps[0].appName = "가상의 아주 긴 프로젝트 이름과 고객 인터뷰 분석 도구" }
                if state == "-many" { apps += (0..<15).map { DayLogAppSummary(bundleId: "fixture.app-\($0)", appName: "Fictional app \($0)", seconds: Double(300 - $0), lastActiveAt: now) } }
                let content = MacDayContent(date: now, summaries: state == "-empty" ? [] : apps,
                                           snapshots: state == "-empty" ? [] : snapshots, digests: state == "-empty" ? [] : digests,
                                           enabled: state != "-empty", snapshotsEnabled: true, interval: 5, digestHour: 21,
                                           permissionNeeded: state == "-empty", generating: state == "-loading",
                                           loading: state == "-loading",
                                           message: state == "-error" ? "Fictional error: the wrap-up could not be saved. Try again." : nil,
                                           previous: {}, next: {}, turnOn: {}, wrapUp: {}, openSession: { _ in })
                let shell = CompanionHomeView(initialSection: .day).modelContainer(container)
                    .overlay(alignment: .trailing) {
                        content.frame(width: 1206, height: 898).padding(.trailing, 1)
                    }
                MacWindowPreviews.capture(shell, size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("mac-day\(state)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
    }
}
#endif
