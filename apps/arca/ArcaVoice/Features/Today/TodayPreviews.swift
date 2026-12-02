#if DEBUG && os(macOS)
import SwiftUI
import ArcaVoiceKit
import AppKit

/// Renders Today to PNG for design review and reference comparison.
///
/// `ARCA -arcaRenderPickleDocs <dir> -arcaTodayOnly`
///
/// Uses the sanitized fixture (`TodayFixture.items`). Writes phone screens at
/// 393×852 @3x (the reference's iPhone 16 Pro size) for the five compared
/// moments, plus failed/offline, the Mac pane at 1280×800 @2x, one dark
/// variant, and `today-words.json`.
@MainActor
enum TodayPreviews {
    static var isRequested: Bool { ProcessInfo.processInfo.arguments.contains("-arcaTodayOnly") }

    static func render(to dir: URL) {
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let items = TodayFixture.items
        let phone = CGSize(width: 393, height: 852)

        var flow = TodayFlow(items: items)
        let initial = TodayFace.make(flow: flow, load: .ready)
        flow.preselect()
        let sheet = TodayFace.make(flow: flow, load: .ready)
        flow.choose(items[0].options[0].id)
        let selected = TodayFace.make(flow: flow, load: .ready)
        // Summary: the claim card (third), its facts sheet.
        var toClaim = TodayFlow(items: items)
        for _ in 0..<2 { _ = toClaim.tap(); toClaim.finish(.verified) }
        let claim = TodayFace.make(flow: toClaim, load: .ready)   // facts only: the summary detail
        var clashFlow = TodayFlow(items: items)
        _ = clashFlow.tap(); clashFlow.finish(.verified)
        let clash = TodayFace.make(flow: clashFlow, load: .ready)
        var failing = toClaim
        _ = failing.tap(); failing.finish(.failed(L("Gmail이 끊겨서 못 보냈어요", "Gmail is disconnected, not sent")))
        let failed = TodayFace.make(flow: failing, load: .ready)
        var all = TodayFlow(items: Array(items.prefix(3)))
        for _ in 0..<3 { _ = all.tap(); all.finish(.verified) }
        let done = TodayFace.make(flow: all, load: .ready)
        let offline = TodayFace.make(flow: TodayFlow(items: []), load: .offline)

        let shots: [(String, TodayFace, Bool)] = [
            ("1-initial", initial, false), ("2-sheet", sheet, true), ("3-selected", selected, true),
            ("4-summary", claim, true), ("5-done", done, false), ("6-clash", clash, false),
            ("7-failed", failed, false), ("8-offline", offline, false)]
        var words: [String: Int] = [:]
        for (name, face, sheet) in shots {
            words[name] = face.visibleWords
            write(TodayScreen(face: face, compact: true, still: true, sheetOpen: sheet, onLater: {}),
                  size: phone, scale: 3, to: dir.appendingPathComponent("today-\(name)-phone.png"))
        }
        for (name, face) in [("1-initial", selected), ("4-summary", claim), ("5-done", done)] {
            write(MacFrame { TodayScreen(face: face, compact: false, still: true, onLater: {}, onClose: {}) },
                  size: CGSize(width: 1280, height: 800), scale: 2, to: dir.appendingPathComponent("today-\(name)-mac.png"))
        }
        write(TodayScreen(face: initial, compact: true, theme: .dark, still: true, onLater: {}),
              size: phone, scale: 3, to: dir.appendingPathComponent("today-dark-variant-phone.png"))
        let meta: [String: Any] = ["words": words, "fontsLoaded": TodayStyle.fontsLoaded,
                                   "leads": items.map(\.lead), "buttons": items.map(\.buttonTitle)]
        if let data = try? JSONSerialization.data(withJSONObject: meta, options: [.prettyPrinted, .sortedKeys]) {
            try? data.write(to: dir.appendingPathComponent("today-words.json"))
        }
    }

    /// The Mac context around the pane: the app's sidebar column and the pane
    /// title strip, so the render shows Today inside the window.
    struct MacFrame<Content: View>: View {
        @ViewBuilder var content: () -> Content
        private let places: [(String, String)] = [
            ("bubble.left.and.text.bubble.right", L("채팅", "Chat")), ("waveform", L("라이브러리", "Library")),
            ("checklist", L("할 일", "Tasks")), ("person.fill", L("프로필", "Profile"))]

        var body: some View {
            HStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 8) {
                        ForEach([Color(red: 1, green: 0.37, blue: 0.34), Color(red: 1, green: 0.74, blue: 0.18),
                                 Color(red: 0.16, green: 0.79, blue: 0.25)], id: \.self) { c in Circle().fill(c).frame(width: 12, height: 12) }
                    }
                    .padding(.leading, 8).frame(height: 40)
                    ForEach(places, id: \.1) { symbol, name in
                        let on = name == L("할 일", "Tasks")
                        HStack(spacing: 10) {
                            Image(systemName: symbol).font(.system(size: 14, weight: .semibold)).frame(width: 22)
                            Text(name).font(.system(size: 14, weight: .medium))
                        }
                        .foregroundStyle(on ? Color.black : Color.black.opacity(0.55))
                        .padding(.horizontal, 12).frame(height: 34).frame(maxWidth: .infinity, alignment: .leading)
                        .background(RoundedRectangle(cornerRadius: 9).fill(on ? Color.black.opacity(0.06) : .clear))
                    }
                    Spacer()
                }
                .padding(.horizontal, 12)
                .frame(width: 232)
                .background(Color(red: 0.96, green: 0.965, blue: 0.97))
                Rectangle().fill(Color.black.opacity(0.07)).frame(width: 1)
                content()
            }
            .background(TodayStyle.Theme.light.page)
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
