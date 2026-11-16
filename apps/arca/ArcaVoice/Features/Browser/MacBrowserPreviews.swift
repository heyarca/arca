#if os(macOS) && DEBUG
import AppKit
import SwiftUI
import ArcaVoiceKit

@MainActor
enum MacBrowserPreviews {
    static func render(to directory: URL) {
        let thumbnail = NSImage(size: NSSize(width: 320, height: 240), flipped: false) { rect in
            NSColor.windowBackgroundColor.setFill()
            rect.fill()
            NSString(string: "Fictional page capture — no website loaded").draw(
                in: NSRect(x: 20, y: 80, width: 280, height: 80),
                withAttributes: [.font: NSFont.systemFont(ofSize: 18), .foregroundColor: NSColor.labelColor])
            return true
        }
        for scheme in [ColorScheme.light, .dark] {
            for state in ["", "-empty", "-unavailable", "-your-turn", "-refusal", "-long-ko-error", "-result", "-many-result"] {
                MacWindowPreviews.capture(MacBrowserScene(state: state, thumbnail: thumbnail),
                    size: MacBrowserGeometry.windowSize, scheme: scheme,
                    to: directory.appendingPathComponent("mac-browser\(state)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
        renderMarkdownReports(to: directory)
    }

    private static func renderMarkdownReports(to directory: URL) {
        let result = "## **Fictional result**\nA [source](https://example.invalid) and **“확인”**입니다.\n- [x] Reviewed\n> Nothing was sent."
        let detail = "## **Step result**\n7. Read the [source](https://example.invalid).\n8. Keep `$5` literal.\n```swift\nlet raw = \"**literal**\"\n```"
        let steps: [BrowserAgent.Step] = [
            .init(kind: .thought, label: "## **Review** the [source](https://example.invalid)"),
            .init(kind: .action, label: "Type: **literal_input**", detail: "Raw page: [not a link](file:///private)"),
            .init(kind: .result, label: "Done", detail: detail)
        ]
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            MacWindowPreviews.capture(MacBrowserContent(
                addressText: .constant("https://example.invalid"), taskText: .constant("raw_input **source**"),
                currentURL: "https://example.invalid", currentTask: "raw_input **source**", status: "Done",
                isRunning: false, isAvailable: true, canGoBack: false, canGoForward: false,
                pendingKind: .approval, pendingText: "**Review** [draft](https://example.invalid) before continuing?",
                steps: steps, lastResult: result,
                goBack: {}, goForward: {}, reload: {}, navigate: {}, start: {}, stop: {}, resolvePending: { _ in }
            ) {
                MacBrowserFixturePage()
            }, size: MacBrowserGeometry.windowSize, scheme: scheme,
                to: directory.appendingPathComponent("mac-browser-markdown-reports-\(suffix).png"))
            MacWindowPreviews.capture(MacBrowserStepDetail(step: steps[2]),
                size: NSSize(width: 400, height: 220), scheme: scheme,
                to: directory.appendingPathComponent("mac-browser-markdown-detail-\(suffix).png"))
        }
    }
}


private struct MacBrowserScene: View {
    let state: String
    let thumbnail: NSImage

    var body: some View {
        let idle = ["-empty", "-unavailable", "-long-ko-error"].contains(state) || state.contains("result")
        let empty = state == "-empty" || state == "-unavailable"
        let kind: BrowserAgent.Pending.Kind? = (state == "" || state == "-refusal") ? .approval : state == "-your-turn" ? .userTurn : nil
        var steps: [BrowserAgent.Step] = empty ? [] : [
            .init(kind: .action, label: "Opened a fictional booking page",
                  detail: "Fixture only — no website loaded", thumbnail: thumbnail),
            .init(kind: .action, label: "Selected Friday, 10:00–11:00",
                  detail: "Fictional Room Juniper, 6 seats", thumbnail: thumbnail),
            .init(kind: state == "-long-ko-error" ? .error : state.contains("result") ? .result : .approval,
                  label: state == "-long-ko-error" ? "가상의 긴 프로젝트 회의실 예약 작업을 완료하지 못했어요. 이 화면은 오류 상태를 확인하는 테스트 화면이에요." : state.contains("result") ? "Fictional task complete" : "Confirm the fictional booking",
                  detail: state == "-long-ko-error" ? "Fictional error: the page did not respond. No booking was made. Open the row to read the full detail and see its synthetic screenshot." : state.contains("result") ? "No real booking was made." : "Waiting for your answer", thumbnail: thumbnail)
        ]
        if state == "-many-result" {
            steps.insert(contentsOf: (1...24).map { index in
                BrowserAgent.Step(kind: .action, label: "Fictional logged step \(index)",
                                  detail: "Synthetic history row; no browser task ran.", thumbnail: thumbnail)
            }, at: 2)
        }
        let view = MacBrowserContent(
            addressText: .constant("https://rooms.example.invalid/fictional"),
            taskText: .constant(state == "-long-ko-error" ? "가상의 다음 분기 고객 인터뷰 준비 회의와 디자인 검토를 위한 아주 긴 새 작업 요청" : ""),
            currentURL: "https://rooms.example.invalid/fictional",
            currentTask: "Book a fictional room for Friday’s follow-up with Rowan, 10:00 to 11:00.",
            status: empty ? "" : state == "-long-ko-error" ? "Fictional error — no booking made" : state.contains("result") ? "Done" : "Waiting for your answer",
            isRunning: !idle,
            isAvailable: state != "-unavailable",
            canGoBack: true,
            canGoForward: false,
            pendingKind: kind,
            pendingText: kind == .approval ? "Book fictional Room Juniper, Fri 10:00–11:00" : kind == .userTurn ? "Complete the fictional sign-in, then choose Done." : nil,
            steps: steps,
            lastResult: state == "-long-ko-error" ? "Fictional error: no room was booked. Try again after checking the page." : state.contains("result") ? "Fictional result: the requested time was available. No real action was performed." : "",
            goBack: {}, goForward: {}, reload: {}, navigate: {}, start: {}, stop: {}, resolvePending: { _ in }
        ) {
            MacBrowserFixturePage()
                .frame(width: BrowserAgent.viewport.width, height: BrowserAgent.viewport.height)
        }
        .overlay(alignment: .topLeading) {
            HStack(spacing: 8) {
                Circle().fill(Color(hex: 0xFF5F57))
                Circle().fill(Color(hex: 0xFEBC2E))
                Circle().fill(Color(hex: 0x28C840))
            }
            .frame(width: 52, height: 12)
            .padding(.leading, 20).padding(.top, 20)
            .accessibilityHidden(true)
        }
        return view
    }
}

private struct MacBrowserFixturePage: NSViewRepresentable {
    func makeNSView(context: Context) -> MacBrowserBlankPage { MacBrowserBlankPage() }
    func updateNSView(_ nsView: MacBrowserBlankPage, context: Context) { nsView.needsDisplay = true }
}

private final class MacBrowserBlankPage: NSView {
    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        NSColor(ArcaTheme.surface2).setFill()
        bounds.fill()
        let labels: [(String, CGFloat, CGFloat)] = [
            ("Browser render fixture", 48, 20),
            ("Native blank page · no website loaded", 82, 15),
            ("All page pixels remain visible; no clipping or scaling.", bounds.height - 68, 13)
        ]
        for (text, y, size) in labels {
            NSString(string: text).draw(at: NSPoint(x: 48, y: y), withAttributes: [
                .font: NSFont.systemFont(ofSize: size), .foregroundColor: NSColor(ArcaTheme.ink)
            ])
        }
    }
}
#endif
