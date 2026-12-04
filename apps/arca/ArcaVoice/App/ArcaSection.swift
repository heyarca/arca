import SwiftUI
import ArcaVoiceKit

/// The one list of places ARCA has.
///
/// It exists because the Mac and the iPhone drifted into being two products: the
/// Mac grew 하루 and 위키, the iPhone grew 할 일 and 챗, and the same idea ended up
/// with different names, icons, and orders on each side. Titles and symbols now
/// come from here so that can't silently happen again — if a section exists at
/// all, it is called the same thing in both apps.
///
/// Navigation *chrome* still differs (a Mac sidebar, an iPhone tab bar) because
/// that's what each platform expects. What must not differ is which sections
/// exist and what they're called.
enum ArcaSection: String, CaseIterable, Identifiable, Sendable {
    case home
    case chat
    case condition
    case tasks
    case memory
    case day
    case wiki
    case library
    case skills
    case shop
    #if os(macOS)
    case profile, settings
    #endif

    var id: String { rawValue }

    var title: String {
        switch self {
        case .home: return L("홈", "Home")
        case .chat: return L("채팅", "Chat")
        case .condition: return L("컨디션", "Condition")
        case .tasks: return L("할 일", "Tasks")
        case .memory: return L("메모리", "Memory")
        case .day: return L("하루", "Day")
        case .wiki: return L("위키", "Wiki")
        case .library: return L("라이브러리", "Library")
        case .skills: return L("스킬", "Skills")
        case .shop: return L("상점", "Shop")
        #if os(macOS)
        case .profile: return L("프로필", "Profile")
        case .settings: return L("설정", "Settings")
        #endif
        }
    }

    var symbol: String {
        switch self {
        case .home: return "sparkles"
        case .chat: return "bubble.left.and.text.bubble.right"
        case .condition: return "bolt.heart"
        case .tasks: return "checklist"
        case .memory: return "point.3.connected.trianglepath.dotted"
        case .day: return "sun.horizon"
        case .wiki: return "book.closed"
        case .library: return "waveform"
        case .skills: return "star.circle"
        case .shop: return "bag"
        #if os(macOS)
        case .profile: return "person.fill"
        case .settings: return "gearshape"
        #endif
        }
    }

    /// One line explaining what lives here, used on the entry cards.
    var blurb: String {
        switch self {
        case .home: return L("Arca와 대화하거나 바로 녹음해요", "Talk to Arca or start recording")
        case .chat: return L("Arca와 나눈 대화", "Your conversations with Arca")
        case .condition: return L("몰입 준비도·수면·스트레스", "Readiness · Sleep · Stress")
        case .tasks: return L("Arca가 처리 중인 것과 남은 것", "What Arca is handling, and what's left")
        case .memory: return L("Arca가 기억하는 나에 대한 것", "What Arca remembers about you")
        case .day: return L("오늘 무엇에 시간을 썼는지", "Where your time went today")
        case .wiki: return L("Arca가 기록한 내 이야기", "Your story, written by Arca")
        case .library: return L("녹음·받아쓰기·회의록", "Recordings · transcripts · notes")
        case .skills: return L("Arca가 할 수 있는 것과 얼마나 자랐는지", "What Arca can do, and how much it has grown")
        case .shop: return L("일하고 받은 코인으로 코트를 사요", "Buy coats with coins you earn")
        #if os(macOS)
        case .profile, .settings: return L("내 정보와 Arca 설정", "Your profile and Arca settings")
        #endif
        }
    }

    /// Which device actually produces this section's raw material.
    ///
    /// This is the honest answer to "왜 맥에만 보이지?" — some of it genuinely can
    /// only be recorded on one machine. Where that's true, the other platform
    /// shows the relayed result plus a line saying where it came from, instead of
    /// hiding the section and looking like a different app.
    var recordedOn: Recorder {
        switch self {
        case .day: return .macOnly
        case .condition: return .phoneOnly
        case .home, .chat, .tasks, .memory, .wiki, .library, .skills, .shop: return .everywhere
        #if os(macOS)
        case .profile, .settings: return .everywhere
        #endif
        }
    }

    enum Recorder: Sendable {
        case everywhere
        /// The Mac sees the app-switch timeline and takes the snapshots.
        case macOnly
        /// Only the iPhone can read Apple Health.
        case phoneOnly

        /// Where this data is captured, phrased for whichever device is asking.
        var note: String? {
            #if os(macOS)
            switch self {
            case .everywhere: return nil
            case .macOnly: return nil
            case .phoneOnly: return L("아이폰이 측정해서 이 맥으로 보내요",
                                      "Your iPhone measures this and sends it to this Mac")
            }
            #else
            switch self {
            case .everywhere: return nil
            case .macOnly: return L("맥이 기록해서 이 아이폰으로 보내요",
                                    "Your Mac records this and sends it to this iPhone")
            case .phoneOnly: return nil
            }
            #endif
        }
    }

    #if os(macOS)
    static let macPrimary: [ArcaSection] = [.chat, .library, .tasks, .profile]
    static var macLocal: [ArcaSection] {
        ArcaEdition.isBeta ? [.day, .memory] : [.day, .memory, .condition]
    }

    var macPlace: ArcaSection {
        switch self {
        case .home: .chat
        case .wiki: .library
        case .skills, .shop, .settings: .profile
        default: self
        }
    }

    var macTitle: String {
        self == .tasks ? L("액션", "Actions") : title
    }
    #else
    /// The Mac keeps its broader sidebar; iPhone navigation uses ArcaPhoneTab.
    static var macSidebar: [ArcaSection] {
        ArcaEdition.isBeta
            ? [.home, .chat, .tasks, .memory, .library, .day, .wiki]
            : [.home, .chat, .tasks, .memory, .library, .day, .wiki, .condition, .skills, .shop]
    }
    #endif
}

/// The iPhone navigation bar: four places, custom glyphs. Insights and World
/// live as rows inside Profile.
enum ArcaPhoneTab: String, CaseIterable, Identifiable {
    /// The Mac sidebar's places, same names and order. World sits in the chat drawer, Settings
    /// behind the drawer's profile row.
    case chat, memory, actions, connect
    var id: String { rawValue }
    var title: String {
        switch self {
        case .chat: L("채팅", "Chat")
        case .memory: L("메모리", "Memory")
        case .actions: L("액션", "Actions")
        case .connect: L("연결", "Connect")
        }
    }
    /// The Mac nav glyphs (desktop Icon/SwiftGlyph). Chat is the Arca character.
    var asset: String? {
        switch self {
        case .chat: nil
        case .memory: "TabMemory"
        case .actions: "TabActions"
        case .connect: "TabConnect"
        }
    }
    /// UI tests predate the rename; keep their handles stable.
    var accessibilityID: String { self == .memory ? "tab-library" : "tab-\(rawValue)" }
}
