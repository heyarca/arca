#if DEBUG && os(macOS)
import SwiftUI
import AppKit
import ArcaVoiceKit

@MainActor
enum MacPeopleGrowthPreviews {
    static func render(to directory: URL) {
        let oldLanguage = ArcaLanguage.shared.choice
        defer { ArcaLanguage.shared.set(oldLanguage) }
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            for width in [440, 900] {
                for state in ["empty", "error", "busy", "pagination", "page-error", "search", "korean"] {
                    ArcaLanguage.shared.set(state == "korean" ? .korean : .english)
                    MacWindowPreviews.capture(ProfilePeopleView.presentationFixture(state),
                        size: NSSize(width: width, height: 800), scheme: scheme,
                        to: directory.appendingPathComponent("mac-people-growth-people-\(state)-\(width)-\(suffix).png"))
                }
                for language in ["en", "ko"] {
                    ArcaLanguage.shared.set(language == "ko" ? .korean : .english)
                    MacWindowPreviews.capture(VStack(spacing: 18) {
                        ProfilePersonView.historyFixture("busy")
                        ProfilePersonView.historyFixture("error")
                        ProfilePersonView.historyFixture("refresh-error")
                        Spacer(minLength: 0)
                    }.padding(18).frame(maxWidth: .infinity).background(ArcaTheme.bg),
                        size: NSSize(width: width, height: 860), scheme: scheme,
                        to: directory.appendingPathComponent("mac-people-growth-history-\(language)-\(width)-\(suffix).png"))
                    MacWindowPreviews.capture(VStack {
                        SkillsView.cardsFixture()
                        Spacer(minLength: 0)
                    }.padding(24).background(ArcaTheme.bg),
                        size: NSSize(width: width, height: 1150), scheme: scheme,
                        to: directory.appendingPathComponent("mac-people-growth-skills-\(language)-\(width)-\(suffix).png"))
                    MacWindowPreviews.capture(VStack {
                        ShopView.cardsFixture()
                        Spacer(minLength: 0)
                    }.padding(24).background(ArcaTheme.bg),
                        size: NSSize(width: width, height: 1200), scheme: scheme,
                        to: directory.appendingPathComponent("mac-people-growth-shop-\(language)-\(width)-\(suffix).png"))
                }
            }
        }
    }
}
#endif
