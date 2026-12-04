import ArcaVoiceKit
import Foundation

/// Where the iPhone app was left, so a cold launch reopens it (the Mac's `arca:lastSpot`).
/// No saved spot means the first launch: the Chat tab with the main chat.
/// Deep links, notifications and shares still win: they route after this restores.
struct PhoneLastSpot: Codable, Equatable {
    var tab = "chat"
    /// The phone conversation open in Chat.
    var chat: String?
    /// The note open in Memory.
    var note: String?
    /// A Mac chat open over the phone link.
    var macHost: String?
    var macThread: String?
    var macTitle: String?

    static let key = "phoneLastSpot.v1"

    /// nil on the first launch.
    static func load(defaults: UserDefaults = .standard) -> PhoneLastSpot? {
        guard let raw = AccountDefaults.string(key, defaults: defaults) else { return nil }
        return try? JSONDecoder().decode(PhoneLastSpot.self, from: Data(raw.utf8))
    }

    static func update(defaults: UserDefaults = .standard, _ change: (inout PhoneLastSpot) -> Void) {
        var spot = load(defaults: defaults) ?? PhoneLastSpot()
        change(&spot)
        guard let data = try? JSONEncoder().encode(spot) else { return }
        AccountDefaults.set(String(decoding: data, as: UTF8.self), for: key, defaults: defaults)
    }

    /// The chat to land on: the one left open if it still has history, otherwise the main chat.
    static func chatToOpen(saved: String?, main: String, exists: (String) -> Bool) -> String {
        guard let saved, saved == main || exists(saved) else { return main }
        return saved
    }

    /// The Mac's main chat, by the same titles the desktop sidebar uses (data/threadSections.ts).
    static func isMacMainTitle(_ title: String) -> Bool {
        let t = title.trimmingCharacters(in: .whitespaces).lowercased()
        return ["메인 관제", "main control", "main control tower"].contains { t == $0 || t.hasPrefix($0 + " ") || t.hasPrefix($0 + "(") }
    }
}

#if os(iOS)
/// What a cold launch restores. Runs once per process; a deep link, notification or share
/// routes after it and wins.
@MainActor
enum PhoneLaunch {
    private static var spot: PhoneLastSpot?
    private static var restored = false

    static func restoreTab() -> ArcaPhoneTab {
        guard !restored else { return .chat }
        restored = true
        #if DEBUG
        if UserDefaults.standard.string(forKey: "arcaStartTab") != nil { return .chat }
        // UI tests: start as a first launch.
        if ProcessInfo.processInfo.arguments.contains("-arcaFreshLaunch") { AccountDefaults.set(nil, for: PhoneLastSpot.key) }
        #endif
        guard !SidebarFixtureMode.isActive, let saved = PhoneLastSpot.load() else {
            // The first launch: remember it, so the next launch restores instead.
            if !SidebarFixtureMode.isActive { PhoneLastSpot.update { _ in } }
            spot = nil
            return .chat
        }
        spot = saved
        let tab = ArcaPhoneTab(rawValue: saved.tab) ?? .chat
        if tab == .memory, let note = saved.note, NoteCenter.shared.store.note(note) != nil {
            NoteCenter.shared.pendingOpen = note
        }
        return tab
    }

    /// The Mac chat to open on Chat: the one left open (if its Mac is online), or on the very
    /// first launch the Mac's main chat. nil keeps the phone's own chat.
    static func macChatToReopen() async -> RelayDestination? {
        guard let spot else { return await PhoneRelay.shared.macMainChat() }
        self.spot = nil
        guard spot.tab == ArcaPhoneTab.chat.rawValue, let host = spot.macHost, let thread = spot.macThread,
              let online = try? await PhoneRelay.shared.hosts(timeout: 3), online.contains(host) else { return nil }
        return RelayDestination(host: host, thread: thread, account: nil, title: spot.macTitle)
    }
}
#endif
