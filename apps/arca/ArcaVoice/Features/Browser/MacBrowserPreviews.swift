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
            for state in ["", "-empty", "-unavailable", "-your-turn", "-long-ko-error", "-result"] {
                let idle = ["-empty", "-unavailable", "-long-ko-error", "-result"].contains(state)
                let empty = state == "-empty" || state == "-unavailable"
                let kind: BrowserAgent.Pending.Kind? = state == "" ? .approval : state == "-your-turn" ? .userTurn : nil
                let steps: [BrowserAgent.Step] = empty ? [] : [
                    .init(kind: .action, label: "Opened a fictional booking page",
                          detail: "Fixture only — no website loaded", thumbnail: thumbnail),
                    .init(kind: .action, label: "Selected Friday, 10:00–11:00",
                          detail: "Fictional Room Juniper, 6 seats", thumbnail: thumbnail),
                    .init(kind: state == "-long-ko-error" ? .error : state == "-result" ? .result : .approval,
                          label: state == "-long-ko-error" ? "가상의 긴 프로젝트 회의실 예약 작업을 완료하지 못했어요. 이 화면은 오류 상태를 확인하는 테스트 화면이에요." : state == "-result" ? "Fictional task complete" : "Confirm the fictional booking",
                          detail: state == "-long-ko-error" ? "Fictional error: the page did not respond. No booking was made. Open the row to read the full detail and see its synthetic screenshot." : state == "-result" ? "No real booking was made." : "Waiting for your answer", thumbnail: thumbnail)
                ]
                let view = MacBrowserContent(
                    addressText: .constant("https://rooms.example.invalid/fictional"),
                    taskText: .constant(state == "-long-ko-error" ? "가상의 다음 분기 고객 인터뷰 준비 회의와 디자인 검토를 위한 아주 긴 새 작업 요청" : ""),
                    currentURL: "https://rooms.example.invalid/fictional",
                    currentTask: "Book a fictional room for Friday’s follow-up with Rowan, 10:00 to 11:00.",
                    status: empty ? "" : state == "-long-ko-error" ? "Fictional error — no booking made" : state == "-result" ? "Done" : "Waiting for your answer",
                    isRunning: !idle,
                    isAvailable: state != "-unavailable",
                    canGoBack: true,
                    canGoForward: false,
                    pendingKind: kind,
                    pendingText: kind == .approval ? "Book fictional Room Juniper, Fri 10:00–11:00" : kind == .userTurn ? "Complete the fictional sign-in, then choose Done." : nil,
                    steps: steps,
                    lastResult: state == "-long-ko-error" ? "Fictional error: no room was booked. Try again after checking the page." : state == "-result" ? "Fictional result: the requested time was available. No real action was performed." : "",
                    goBack: {}, goForward: {}, reload: {}, navigate: {}, start: {}, stop: {}, resolvePending: { _ in }
                ) {
                    MacBrowserFixturePage()
                        .frame(width: 1024, height: 768)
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
                MacWindowPreviews.capture(view, size: NSSize(width: 1415, height: 864), scheme: scheme,
                    to: directory.appendingPathComponent("mac-browser\(state)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
    }
}

private struct MacBrowserFixturePage: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Browser render fixture").arcaText(.title2)
            Text("Native blank page · 1024 × 768 · no website loaded")
                .arcaText(.sub).foregroundStyle(ArcaTheme.dim)
            Spacer()
            Text("All page pixels remain visible; no clipping or scaling.")
                .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
        }
        .padding(48)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.surface2)
    }
}
#endif
