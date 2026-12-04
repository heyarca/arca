import Foundation

/// Where an `arca://<route>` link lands on the iPhone's four tabs. Insights
/// and World used to be tabs and now live inside Profile, so their links
/// open that screen, not just the Profile root.
public enum PhoneRoute: Equatable, Sendable {
    public enum Tab: String, Sendable { case chat, memory, actions, profile }
    public enum ProfileScreen: String, Sendable, Hashable { case insights, world }

    case tab(Tab)
    case profile(ProfileScreen)

    public static func resolve(_ route: String) -> PhoneRoute {
        switch route {
        case "tasks", "actions": .tab(.actions)
        case "library", "home", "memory": .tab(.memory)
        case "insights": .profile(.insights)
        case "world": .profile(.world)
        // The old Connect tab was the Profile page itself (card + people).
        case "profile", "connect": .tab(.profile)
        default: .tab(.chat)
        }
    }
}
