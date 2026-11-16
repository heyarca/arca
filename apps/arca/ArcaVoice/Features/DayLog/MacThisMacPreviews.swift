#if os(macOS) && DEBUG
import AppKit
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacThisMacPreviews {
    private static let dayFixture: (container: ModelContainer, digests: [RecordingSession], now: Date) = {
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
        return (container, digests, now)
    }()

    static func render(to directory: URL) {
        MacBrowserPreviews.render(to: directory)
        let (container, digests, now) = dayFixture
        MacConditionPreviews.render(to: directory, container: container)
        let summaries = [
            DayLogAppSummary(bundleId: "fixture.canvas", appName: "Canvas", seconds: 8040, lastActiveAt: now),
            DayLogAppSummary(bundleId: "fixture.workshop", appName: "Workshop", seconds: 5520, lastActiveAt: now.addingTimeInterval(-1200)),
            DayLogAppSummary(bundleId: "fixture.navigator", appName: "Navigator", seconds: 3480, lastActiveAt: now.addingTimeInterval(-2400)),
            DayLogAppSummary(bundleId: "fixture.messages", appName: "Messages", seconds: 2460, lastActiveAt: now.addingTimeInterval(-3600)),
            DayLogAppSummary(bundleId: "fixture.calls", appName: "Calls", seconds: 1080, lastActiveAt: now.addingTimeInterval(-4800))
        ]
        func fixtureScreen(dark: Bool) -> NSImage {
            NSImage(size: NSSize(width: 224, height: 140), flipped: false) { _ in
                (dark ? NSColor(srgbRed: 0x1B / 255, green: 0x1D / 255, blue: 0x21 / 255, alpha: 1) : .white).setFill()
                NSRect(x: 0, y: 0, width: 224, height: 140).fill()
                (dark ? NSColor(white: 1, alpha: 0.1) : NSColor(calibratedWhite: 0.9, alpha: 1)).setFill()
                for row in 0..<3 {
                    NSBezierPath(roundedRect: NSRect(x: 20, y: 105 - row * 20,
                        width: 120 + (row % 2) * 40, height: 10), xRadius: 5, yRadius: 5).fill()
                }
                return true
            }
        }
        let darkScreen = fixtureScreen(dark: true)
        let snapshots = (0..<6).map { index -> URL in
            let url = directory.appendingPathComponent("fixture-screen-\(index).png")
            let image = fixtureScreen(dark: false)
            if let data = image.tiffRepresentation,
               let bitmap = NSBitmapImageRep(data: data),
               let png = bitmap.representation(using: .png, properties: [:]) { try? png.write(to: url) }
            return url
        }
        for scheme in [ColorScheme.light, .dark] {
            for state in ["", "-empty", "-error", "-long-ko", "-many", "-markdown", "-plain", "-code"] {
                let memory = MacMemoryFixtures.make(state: state)
                let shell = CompanionHomeView.preview(initialSection: .memory).modelContainer(memory.container)
                    .overlay(alignment: .trailing) {
                        MacMemoryPane.preview(search: .constant(""), engine: memory.engine)
                            .modelContainer(memory.container).frame(width: 1206, height: 898).padding(.trailing, 1)
                    }
                MacWindowPreviews.capture(shell, size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("mac-memory\(state)-\(scheme == .light ? "light" : "dark").png"))
            }
            for state in ["", "-empty", "-loading", "-error", "-long-ko", "-many"] {
                var apps = summaries
                if state == "-long-ko" { apps[0].appName = "가상의 아주 긴 프로젝트 이름과 고객 인터뷰 분석 도구" }
                if state == "-many" { apps += (0..<15).map { DayLogAppSummary(bundleId: "fixture.app-\($0)", appName: "Fictional app \($0)", seconds: Double(300 - $0), lastActiveAt: now) } }
                let content = MacDayContent(date: now, summaries: state == "-empty" ? [] : apps,
                                           snapshots: state == "-empty" ? [] : snapshots,
                                           snapshotImages: Dictionary(uniqueKeysWithValues: snapshots.compactMap { url in
                                               scheme == .dark ? (url, darkScreen) : NSImage(contentsOf: url).map { (url, $0) }
                                           }), digests: state == "-empty" ? [] : digests,
                                           enabled: state != "-empty", snapshotsEnabled: true, interval: 5, digestHour: 21,
                                           permissionNeeded: state == "-empty", generating: state == "-loading",
                                           loading: state == "-loading",
                                           message: state == "-error" ? "Fictional error: the wrap-up could not be saved. Try again." : nil,
                                           previous: {}, next: {}, turnOn: {}, wrapUp: {}, openSession: { _ in })
                let shell = CompanionHomeView.preview(initialSection: .day).modelContainer(container)
                    .overlay(alignment: .trailing) {
                        content.frame(width: 1206, height: 898).padding(.trailing, 1)
                    }
                MacWindowPreviews.capture(shell, size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("mac-day\(state)-\(scheme == .light ? "light" : "dark").png"))
                if state.isEmpty {
                    for (paneWidth, windowWidth) in [(831.0, 1440.0), (830.0, 1439.0)] {
                        if paneWidth == 830 && scheme == .dark { continue }
                        let docked = CompanionHomeView.preview(initialSection: .day, showingRightRail: true)
                            .modelContainer(container)
                            .overlay(alignment: .leading) {
                                content.frame(width: paneWidth, height: 898).padding(.leading, 233)
                            }
                        MacWindowPreviews.capture(docked,
                            size: NSSize(width: windowWidth, height: 900), scheme: scheme,
                            to: directory.appendingPathComponent("mac-day-width-\(Int(paneWidth))-\(scheme == .light ? "light" : "dark").png"))
                    }
                }
            }
        }
    }
}
#endif
