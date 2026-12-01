#if DEBUG && os(macOS)
import SwiftUI
import ArcaVoiceKit
import AppKit

/// Renders Today to PNG for design review.
///
/// `ARCA -arcaRenderPickleDocs <dir> -arcaTodayOnly [-arcaTodaySeed <file.json>]`
///
/// The seed file is a local, never-committed list of cards
/// (`[{"title", "button", "object", "day"?, "facts"?: [["to", "…"]]}]`). Without
/// it the sanitized fixture is used. Writes phone (390×844 @3x) and Mac
/// (1280×800 @2x, inside a drawn app window) PNGs for the first card, a failed
/// card, all-done and offline, plus `today-words.json` with word counts.
@MainActor
enum TodayPreviews {
    struct Seed: Decodable {
        var title: String
        var button: String
        var object: String
        var day: Int?
        var stamp: String?
        var facts: [[String]]?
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
                      stamp: s.stamp ?? TodayText.stampWord(s.title),
                      facts: (s.facts ?? []).compactMap { f in
                          guard f.count == 2, let kind = TodayFact.Kind(rawValue: f[0]) else { return nil }
                          return TodayFact(kind: kind, value: f[1])
                      })
        }
    }

    static func render(to dir: URL) {
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let items = items()
        var first = TodayFlow(items: items)
        let card = TodayFace.make(flow: first, load: .ready)
        _ = first.tap()
        first.finish(.failed(L("Gmail이 끊겨서 못 보냈어요", "Gmail is disconnected, not sent")))
        let failed = TodayFace.make(flow: first, load: .ready)
        var all = TodayFlow(items: items)
        for _ in items { _ = all.tap(); all.finish(.verified) }
        let done = TodayFace.make(flow: all, load: .ready)
        let offline = TodayFace.make(flow: TodayFlow(items: []), load: .offline)
        var scenes: [(String, TodayFace)] = [("card", card), ("failed", failed), ("done", done), ("offline", offline)]
        // Every task object once, so each composite gets looked at.
        var walk = TodayFlow(items: items)
        for n in 1..<items.count {
            _ = walk.tap(); walk.finish(.verified)
            scenes.append(("card\(n + 1)", TodayFace.make(flow: walk, load: .ready)))
        }
        var words: [String: Int] = [:]
        for (name, face) in scenes {
            words["\(name)-phone"] = face.visibleWords
            words["\(name)-mac"] = face.visibleWordsMac
            write(TodayScreen(face: face, compact: true, still: true, onLater: {}),
                  size: CGSize(width: 390, height: 844), scale: 3,
                  to: dir.appendingPathComponent("today-\(name)-phone.png"))
            write(MacFrame { TodayScreen(face: face, compact: false, still: true, onLater: {}, onClose: {}) },
                  size: CGSize(width: 1280, height: 800), scale: 2,
                  to: dir.appendingPathComponent("today-\(name)-mac.png"))
        }
        let meta: [String: Any] = ["words": words, "fontsLoaded": TodayStyle.fontsLoaded,
                                   "titles": items.map(\.title), "buttons": items.map(\.buttonTitle)]
        if let data = try? JSONSerialization.data(withJSONObject: meta, options: [.prettyPrinted, .sortedKeys]) {
            try? data.write(to: dir.appendingPathComponent("today-words.json"))
        }
    }

    /// The Mac context around the panel: the app's sidebar column and the
    /// pane's title strip, so the render shows Today inside the window.
    struct MacFrame<Content: View>: View {
        @ViewBuilder var content: () -> Content
        private let places: [(String, String)] = [
            ("bubble.left.and.text.bubble.right", L("채팅", "Chat")), ("waveform", L("라이브러리", "Library")),
            ("checklist", L("할 일", "Tasks")), ("person.fill", L("프로필", "Profile"))]

        var body: some View {
            HStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 6) {
                    Color.clear.frame(height: 40)
                    ForEach(places, id: \.1) { symbol, name in
                        let on = name == L("할 일", "Tasks")
                        HStack(spacing: 10) {
                            Image(systemName: symbol).font(.system(size: 14, weight: .semibold)).frame(width: 22)
                            Text(name).font(.system(size: 14, weight: .medium))
                        }
                        .foregroundStyle(on ? Color.white : Color.white.opacity(0.55))
                        .padding(.horizontal, 12).frame(height: 34).frame(maxWidth: .infinity, alignment: .leading)
                        .background(RoundedRectangle(cornerRadius: 9).fill(on ? Color.white.opacity(0.08) : .clear))
                    }
                    Spacer()
                }
                .padding(.horizontal, 12)
                .frame(width: 232)
                .background(Color(red: 0.09, green: 0.075, blue: 0.065))
                Rectangle().fill(Color.white.opacity(0.06)).frame(width: 1)
                VStack(spacing: 0) {
                    HStack {
                        Text(L("할 일", "Tasks")).font(.system(size: 15, weight: .semibold)).foregroundStyle(.white.opacity(0.85))
                        Spacer()
                    }
                    .padding(.horizontal, 20).frame(height: 52)
                    Rectangle().fill(Color.white.opacity(0.06)).frame(height: 1)
                    content()
                }
            }
            .background(TodayStyle.night)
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
