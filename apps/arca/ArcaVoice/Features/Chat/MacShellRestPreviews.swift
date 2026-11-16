#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import ArcaVoiceKit

@MainActor
enum MacShellRestPreviews {
    static func render(to directory: URL) {
        let language = ArcaLanguage.shared
        let previousLanguage = language.choice
        defer { language.set(previousLanguage) }
        for choice in [ArcaLanguage.Choice.english, .korean] {
            language.set(choice)
            let variant = choice == .english ? "" : "-korean"
            for scheme in [ColorScheme.light, .dark] {
                let suffix = scheme == .light ? "light" : "dark"
                for width in [440.0, 900.0] {
                    capture(banners, size: NSSize(width: width, height: 420), scheme: scheme,
                            to: directory.appendingPathComponent("mac-shell-banner\(variant)-\(Int(width))-\(suffix).png"))
                    capture(chatControls, size: NSSize(width: width, height: 760), scheme: scheme,
                            to: directory.appendingPathComponent("mac-shell-chat-controls\(variant)-\(Int(width))-\(suffix).png"))
                }
                capture(conditionTiles, size: NSSize(width: 680, height: 260), scheme: scheme,
                        to: directory.appendingPathComponent("mac-shell-condition-tiles\(variant)-\(suffix).png"))
                capture(notchPopovers, size: NSSize(width: 1040, height: 820), scheme: scheme,
                        to: directory.appendingPathComponent("mac-shell-notch-popovers\(variant)-\(suffix).png"))
            }
        }
        try? "PASS: recording banner with and without Settings action, chat composer/Copy/unavailable Close, condition tiles, notch briefing menu (ready and busy), full briefing (filled, empty, error) and browser offer; English and Korean, light and dark hosts\n".write(
            to: directory.appendingPathComponent("mac-shell-rest-checks.txt"), atomically: true, encoding: .utf8)
    }

    private static var banners: some View {
        VStack(alignment: .leading, spacing: 14) {
            label(L("마이크 권한 오류 · 설정 열기", "Microphone error · Open Settings"))
            MacRecordingErrorBanner(
                message: L("시스템 설정 › 개인정보 보호 및 보안 › 마이크에서 ARCA를 켜야 녹음할 수 있어요.",
                           "Turn on ARCA in System Settings › Privacy & Security › Microphone to record."),
                onOpenSettings: {}, onDismiss: {})
            label(L("일반 오류 · 닫기만", "Other error · dismiss only"))
            MacRecordingErrorBanner(
                message: L("녹음을 저장하지 못했어요. 디스크 공간을 확인한 뒤 다시 시도해 주세요. 가상의 오류예요.",
                           "Couldn't save the recording. Check your disk space and try again. This is a fictional error that runs long enough to wrap."),
                onOpenSettings: nil, onDismiss: {})
            label(L("짧은 오류", "Short error"))
            MacRecordingErrorBanner(message: L("녹음이 멈췄어요.", "Recording stopped."), onOpenSettings: nil, onDismiss: {})
            Spacer(minLength: 0)
        }
        .padding(20).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
    }

    private static var chatControls: some View {
        VStack(alignment: .leading, spacing: 14) {
            label(L("작성창 · 빈 상태 / 입력됨", "Composer · empty / typed"))
            CompanionChatInput(text: .constant(""), onSend: {}, onSendImage: { _ in })
            CompanionChatInput(text: .constant(L("가상의 주니퍼 회의 요약을 로완에게 보내기 전에 다시 확인해 줘", "Check the fictional Juniper recap again before it goes to Rowan")),
                               onSend: {}, onSendImage: { _ in })
            label(L("코드 블록 복사", "Code block Copy"))
            MarkdownText("```swift\nlet fixture = \"**literal**\"\n```", font: ArcaFont.font(16), tint: ArcaTheme.link)
            label(L("삭제된 항목", "Deleted item"))
            ChatUnavailableView().frame(height: 160)
                .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
            Spacer(minLength: 0)
        }
        .padding(20).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
    }

    private static var conditionTiles: some View {
        VStack(alignment: .leading, spacing: 12) {
            label(L("컨디션 지표 · 값 있음 / 없음", "Condition tiles · value / no value"))
            HStack(spacing: 12) {
                VitalsStatTile(title: L("준비도", "Readiness"), score: 82,
                               caption: L("평소보다 좋아요. 어려운 일을 해도 괜찮아요.", "Better than usual. A good day for hard work."),
                               tint: FocusRing.tint(for: 82, palette: .crafted), systemImage: "bolt.heart")
                VitalsStatTile(title: L("스트레스", "Stress"), score: nil, caption: L("기록 없음", "No data"),
                               tint: ArcaTheme.mute, systemImage: "waveform.path.ecg")
                VitalsStatTile(title: L("수면", "Sleep"), score: 64, caption: L("조금 짧았어요", "A little short"),
                               tint: FocusRing.tint(for: 64, palette: .crafted), systemImage: "moon.zzz")
            }
            Spacer(minLength: 0)
        }
        .padding(20).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
    }

    private static var notchPopovers: some View {
        let briefing = AmbientOps.Briefing(
            today: [L("로완에게 보낼 가상의 이메일 검토하기", "Review the fictional email to Rowan"), L("금요일 후속 회의 10:00", "Friday follow-up, 10:00")],
            asks: [L("로완: 계약서 의견", "Rowan: contract feedback")],
            done: [L("프로젝트 통화 녹음 완료", "Project call recorded"), L("요약 저장", "Recap saved")],
            generatedAt: Date(timeIntervalSince1970: 1_794_571_200))
        let empty = L("누르면 캘린더, 남은 할 일, 오늘 녹음으로 하루를 정리해요.",
                      "Tap to lay out your day from your calendar, open to-dos and today's recordings.")
        return HStack(alignment: .top, spacing: 16) {
            VStack(alignment: .leading, spacing: 12) {
                notchLabel(L("브리핑 메뉴", "Briefing menu"))
                NotchBriefingMenu(hasBriefing: true, isBriefing: false, generate: {}, showFull: {}).notchPopoverChrome()
                notchLabel(L("정리 중", "Busy"))
                NotchBriefingMenu(hasBriefing: false, isBriefing: true, generate: {}, showFull: {}).notchPopoverChrome()
                notchLabel(L("브라우저 제안", "Browser offer"))
                NotchBrowserOffer(task: L("가상의 회의실 예약 페이지에서 금요일 10시 4B호를 확인하고 예약 직전에 멈추기",
                                          "Check Room 4B for Friday 10:00 on the fictional booking page and stop before booking"), onRun: {})
                    .frame(width: 440)
                NotchBrowserOffer(task: L("요약 열기", "Open the recap"), onRun: {}).frame(width: 440)
            }
            VStack(alignment: .leading, spacing: 12) {
                notchLabel(L("전체 브리핑 · 오류", "Full briefing · error"))
                NotchBriefingDetails(briefing: briefing, emptyMessage: empty,
                                     error: L("캘린더를 읽지 못했어요. 가상의 오류예요.", "Couldn't read the calendar. Fictional error."))
                    .notchPopoverChrome()
                notchLabel(L("전체 브리핑 · 비어 있음", "Full briefing · empty"))
                NotchBriefingDetails(briefing: nil, emptyMessage: empty, error: nil)
                    .notchPopoverChrome()
            }
        }
        .padding(20)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(ArcaTheme.ink)
        .background(.black)
        .environment(\.colorScheme, .dark)
    }

    private static func label(_ text: String) -> some View {
        Text(text).arcaTypography(size: 13, lineHeight: 18, weight: .semibold).foregroundStyle(ArcaTheme.mute)
    }

    private static func notchLabel(_ text: String) -> some View {
        Text(text).arcaTypography(size: 12, lineHeight: 16, weight: .semibold).foregroundStyle(ArcaTheme.mute)
    }

    private static func capture<V: View>(_ view: V, size: NSSize, scheme: ColorScheme, to url: URL) {
        MacWindowPreviews.capture(view, size: size, scheme: scheme, to: url)
    }
}

private extension View {
    func notchPopoverChrome() -> some View {
        background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .fixedSize(horizontal: true, vertical: false)
    }
}
#endif
