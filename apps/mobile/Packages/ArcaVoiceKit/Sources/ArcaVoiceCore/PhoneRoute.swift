import Foundation

/// Where an `arca://<route>` link lands on the iPhone. The four tabs mirror the Mac sidebar
/// (Chat, Memory, Actions, Connect); World opens from the chat drawer and Settings from its
/// profile row, so their links open those screens.
public enum PhoneRoute: Equatable, Sendable {
    public enum Tab: String, Sendable { case chat, memory, actions, connect }

    case tab(Tab)
    case world
    case settings

    public static func resolve(_ route: String) -> PhoneRoute {
        switch route {
        // The Mac names its Actions place "insights".
        case "tasks", "actions", "insights": .tab(.actions)
        case "library", "home", "memory": .tab(.memory)
        case "connect": .tab(.connect)
        case "world": .world
        case "profile", "settings": .settings
        default: .tab(.chat)
        }
    }
}
