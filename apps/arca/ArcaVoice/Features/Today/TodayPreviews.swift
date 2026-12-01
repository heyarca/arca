#if DEBUG && os(macOS)
import SwiftUI
import ArcaVoiceKit
import AppKit

/// Renders the three Today directions to PNG for design review.
///
/// `ARCA -arcaRenderPickleDocs <dir> -arcaTodayOnly [-arcaTodaySeed <file.json>]`
///
/// The seed file is a local, never-committed list of cards
/// (`[{"title", "button", "object", "stamp"?}]`). Without it the sanitized
/// fixture is used. Each direction writes phone (390×844 @3x) and Mac
/// (1280×800 @2x) PNGs for the first card, a failed card, all-done and
/// offline, plus `today-words.json` with every screen's visible-word count.
@MainActor
enum TodayPreviews {
    struct Seed: Decodable {
        var title: String
        var button: String
        var object: String
        var day: Int?
        var stamp: String?
    }

    static var isRequested: Bool { ProcessInfo.processInfo.arguments.contains("-arcaTodayOnly") }

    static func items() -> [TodayItem] {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-arcaTodaySeed"), args.indices.contains(i + 1),
              let data = try? Data(contentsOf: URL(fileURLWithPath: args[i + 1])),
              let seeds = try? JSONDecoder().decode([Seed].self, from: data) else { return TodayFixture.items }
        return seeds.enumerated().map { n, s in
            TodayItem(id: "seed:\(n)", source: .task(UUID()), title: TodayText.headline(s.title), buttonTitle: s.button,
                      action: .approve, object: TodayObject(rawValue: s.object) ?? .documents, rank: n,
                      dueAt: s.day.flatMap { Calendar(identifier: .gregorian).date(from: DateComponents(year: 2026, month: 12, day: $0)) },
                      stamp: s.stamp ?? TodayText.stampWord(s.title))
        }
    }

    static func render(to dir: URL) {
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let items = items()
        var first = TodayFlow(items: items)
        let card = TodayFace.make(flow: first, load: .ready)
        _ = first.tap()
        first.finish(.failed(L("Gmail 연결이 필요해요", "Connect Gmail first")))
        let failed = TodayFace.make(flow: first, load: .ready)
        var all = TodayFlow(items: items)
        for _ in items { _ = all.tap(); all.finish(.verified) }
        let done = TodayFace.make(flow: all, load: .ready)
        let offline = TodayFace.make(flow: TodayFlow(items: []), load: .offline)
        let scenes: [(String, TodayFace)] = [("card", card), ("failed", failed), ("done", done), ("offline", offline)]
        var words: [String: Int] = [:]
        for direction in TodayDirection.allCases {
            for (name, face) in scenes {
                words["\(direction.rawValue)-\(name)"] = face.visibleWords
                write(TodayScreen(face: face, direction: direction, compact: true, still: true, onLater: {}),
                      size: CGSize(width: 390, height: 844), scale: 3,
                      to: dir.appendingPathComponent("\(direction.rawValue)-\(name)-phone.png"))
                write(TodayScreen(face: face, direction: direction, compact: false, still: true, onLater: {}),
                      size: CGSize(width: 1280, height: 800), scale: 2,
                      to: dir.appendingPathComponent("\(direction.rawValue)-\(name)-mac.png"))
            }
        }
        let meta: [String: Any] = ["words": words, "fontsLoaded": TodayStyle.fontsLoaded,
                                   "titles": items.map(\.title), "buttons": items.map(\.buttonTitle)]
        if let data = try? JSONSerialization.data(withJSONObject: meta, options: [.prettyPrinted, .sortedKeys]) {
            try? data.write(to: dir.appendingPathComponent("today-words.json"))
        }
    }

    private static func write(_ view: some View, size: CGSize, scale: CGFloat, to url: URL) {
        let renderer = ImageRenderer(content: view.frame(width: size.width, height: size.height))
        renderer.scale = scale
        guard let image = renderer.cgImage else { return }
        try? NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])?.write(to: url)
    }
}
#endif
