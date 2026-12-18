import SwiftUI
import AppKit
import AppIntents

// Mac render + check of every Live Activity presentation, compiled together
// with the real ArcaVoiceWidgets/LiveActivityViews.swift by
// scripts/verify-live-activity.sh. Only the widget-process plumbing is stubbed
// (copy picker, intent, asset lookup). Not a phone screenshot: ActivityKit's own
// image-size limit is guarded by check-widget-assets.sh, not by this file.

enum WidgetCopy {
    static func pick(_ ko: String, _ en: String) -> String { ko }
}

struct ArcaStopRecordingIntent: AppIntent {
    static let title: LocalizedStringResource = "Stop"
    func perform() async throws -> some IntentResult { .result() }
}

struct ArcaStartRecordingIntent: AppIntent {
    static let title: LocalizedStringResource = "Record"
    func perform() async throws -> some IntentResult { .result() }
}

struct ArcaTalkIntent: AppIntent {
    static let title: LocalizedStringResource = "Talk"
    func perform() async throws -> some IntentResult { .result() }
}

let root = CommandLine.arguments[1]
let outDir = CommandLine.arguments[2]

struct WidgetPetImage: View {
    var body: some View {
        let path = "\(root)/ArcaVoiceWidgets/Assets.xcassets/WidgetPet.imageset/WidgetPet@3x.png"
        if let img = NSImage(contentsOfFile: path) {
            Image(nsImage: img).renderingMode(.original).resizable()
        } else {
            Color.gray  // a missing asset shows up as the gray square it would be
        }
    }
}

let started = Date().addingTimeInterval(-(3 * 3600 + 36 * 60 + 36))  // 3:36:36, the screenshot
let longest = Date().addingTimeInterval(-(13 * 3600 + 36 * 60 + 36))  // 13:36:36, a full-day session

struct Card<V: View>: View {
    let width: CGFloat
    let content: V
    var body: some View {
        content
            .frame(width: width)
            .background(Color.black.opacity(0.85), in: RoundedRectangle(cornerRadius: 22))
            .environment(\.colorScheme, .dark)
    }
}

@MainActor func render<V: View>(_ v: V, _ name: String) -> NSBitmapImageRep? {
    let r = ImageRenderer(content: v)
    r.scale = 3
    guard let cg = r.cgImage else { print("FAIL \(name): did not render"); return nil }
    let rep = NSBitmapImageRep(cgImage: cg)
    try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(outDir)/\(name).png"))
    return rep
}

/// Height in points of the inked area — one line of a 20pt timer is < 30pt.
@MainActor func inkHeight(_ rep: NSBitmapImageRep) -> CGFloat {
    var top = -1, bottom = -1
    for y in 0..<rep.pixelsHigh {
        for x in 0..<rep.pixelsWide where (rep.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0.2 {
            if top < 0 { top = y }; bottom = y; break
        }
    }
    return top < 0 ? 0 : CGFloat(bottom - top + 1) / 3
}

/// Share of clearly orange pixels inside the glyph slot (the jelly companion).
@MainActor func orangeShare(_ rep: NSBitmapImageRep, x0: Int, y0: Int, w: Int, h: Int) -> Double {
    var orange = 0, total = 0
    for y in y0..<min(y0 + h, rep.pixelsHigh) {
        for x in x0..<min(x0 + w, rep.pixelsWide) {
            guard let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
            total += 1
            if c.redComponent > 0.75 && c.greenComponent > 0.25 && c.greenComponent < 0.75 && c.blueComponent < 0.45 { orange += 1 }
        }
    }
    return total == 0 ? 0 : Double(orange) / Double(total)
}

@MainActor func run() -> Int32 {
    var failures = 0
    func check(_ ok: Bool, _ msg: String) { print(ok ? "ok   \(msg)" : "FAIL \(msg)"); if !ok { failures += 1 } }

    let looks: [(String, ActivityLook)] = [
        ("recording", ActivityLook(isRecording: true, isPaused: false, startedAt: started)),
        ("recording-long", ActivityLook(isRecording: true, isPaused: false, startedAt: longest)),
        ("recording-paused", ActivityLook(isRecording: true, isPaused: true, startedAt: started)),
        ("recording-stale", ActivityLook(isRecording: true, isPaused: false, startedAt: started, isStale: true)),
        ("companion-sleep", ActivityLook(isRecording: false, isPaused: false, startedAt: .now, pose: "sleep")),
        ("companion-code", ActivityLook(isRecording: false, isPaused: false, startedAt: .now, pose: "code")),
        ("companion-note", ActivityLook(isRecording: false, isPaused: false, startedAt: .now, detail: "스크린샷 읽는 중이에요")),
    ]
    // Narrowest current Lock Screen banner (iPhone SE/mini class) and a Pro Max.
    for width in [CGFloat(343), 398] {
        for (name, look) in looks {
            guard let rep = render(Card(width: width, content: LockScreenActivityView(look: look)), "lock-\(name)-\(Int(width))") else { failures += 1; continue }
            // glyph slot: 16pt padding, 40pt square, vertically centered
            let h = rep.pixelsHigh / 3
            let share = orangeShare(rep, x0: 16 * 3, y0: (h / 2 - 20) * 3, w: 40 * 3, h: 40 * 3)
            check(share > 0.12, "lock \(name) @\(Int(width)): character visible (orange \(String(format: "%.2f", share)))")
            check(h <= 76, "lock \(name) @\(Int(width)): banner stays one row tall (\(h)pt)")
            check(!look.subtitle.isEmpty, "lock \(name): subtitle \"\(look.subtitle)\"")
            // Row budget: padding 32, glyph 40, gaps 12+6, timer + stop (or mic) on the right.
            let right = look.isRecording ? (look.showsTimer ? ElapsedTimer.width(for: 20) + 12 : 0) + 32 : 36
            let room = width - 32 - 40 - 12 - 6 - 12 - right - (look.showsTimer && !look.isPaused ? 11 : 0)
            if let sub = render(Text(look.subtitle).font(.caption).fixedSize(), "subtitle-\(name)-\(Int(width))") {
                let need = CGFloat(sub.pixelsWide) / 3
                // The view may shrink the caption to 85% before it truncates.
                check(need * 0.85 <= room, "lock \(name) @\(Int(width)): subtitle fits without \u{2026} (\(Int(need))pt of \(Int(room))pt)")
            } else { failures += 1 }
        }
    }
    // A stale recording face (app killed / stop never reached it) must not count.
    let stale = ActivityLook(isRecording: true, isPaused: false, startedAt: started, isStale: true)
    check(!stale.showsTimer, "stale recording: timer hidden")
    check(ActivityLook(isRecording: true, isPaused: false, startedAt: started).showsTimer, "live recording: timer shown")
    // Timer on one line in every slot it appears in.
    for (slot, size, width) in [("lock/expanded", CGFloat(20), CGFloat?.none), ("compact", 12, 50)] {
        for (label, date) in [("3:36:36", started), ("13:36:36", longest)] {
            let v = ElapsedTimer(since: date, size: size, width: width).foregroundStyle(.white)
            guard let rep = render(v, "timer-\(slot.replacingOccurrences(of: "/", with: "-"))-\(label.replacingOccurrences(of: ":", with: ""))") else { failures += 1; continue }
            let ink = inkHeight(rep)
            check(ink > 0 && ink < size * 1.5, "timer \(slot) \(label): one line (ink \(String(format: "%.1f", ink))pt for \(Int(size))pt type)")
        }
    }
    // Island pieces render and the compact/minimal glyphs show the character.
    for (name, look) in looks {
        // The whole expanded island as iOS lays it out: leading + trailing on
        // top, the button row underneath (371pt wide on a 6.1" phone).
        let expanded = VStack(spacing: 8) {
            HStack { IslandExpandedLeading(look: look); Spacer(minLength: 8); IslandExpandedTrailing(look: look) }
            IslandExpandedBottom(look: look)
        }.padding(.horizontal, 18).padding(.vertical, 16)
        if let rep = render(Card(width: 371, content: expanded), "island-expanded-\(name)") {
            // glyph slot: 18pt padding + 4pt inset, 40pt square at the top.
            let share = orangeShare(rep, x0: 22 * 3, y0: 16 * 3, w: 40 * 3, h: 40 * 3)
            check(share > 0.12, "expanded \(name): character visible (orange \(String(format: "%.2f", share)))")
            // Only one character: nothing orange-figure-sized right of the status.
            let right = orangeShare(rep, x0: 200 * 3, y0: 16 * 3, w: 150 * 3, h: 40 * 3)
            // Paused / stale captions are orange on purpose; only check plain faces.
            if look.subtitleColor != .orange { check(right < 0.02, "expanded \(name): no second figure in the top row (orange \(String(format: "%.2f", right)))") }
        } else { failures += 1 }
        _ = render(Card(width: 200, content: HStack { IslandCompactDot(look: look); Spacer(); IslandCompactTrailing(look: look) }.padding(.horizontal, 10).padding(.vertical, 6)), "island-compact-\(name)")
        if let rep = render(CompanionGlyph(pose: look.restingPose).frame(width: 18, height: 18), "island-minimal-\(name)") {
            let share = orangeShare(rep, x0: 0, y0: 0, w: rep.pixelsWide, h: rep.pixelsHigh)
            check(share > 0.12, "minimal \(name): character visible (orange \(String(format: "%.2f", share)))")
        } else { failures += 1 }
    }
    print(failures == 0 ? "live activity render ok" : "\(failures) live activity check(s) failed")
    return failures == 0 ? 0 : 1
}

@main struct LiveActivityRender {
    @MainActor static func main() { exit(run()) }
}
