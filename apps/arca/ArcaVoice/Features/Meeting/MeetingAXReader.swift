#if os(macOS)
import AppKit
import ApplicationServices
import ArcaVoiceKit

/// Walks Zoom's or the browser's accessibility tree into `MeetingAXRoster`
/// nodes. Free and instant next to a vision read, so it can look every few
/// seconds — often enough to catch the active speaker on most turns.
/// Needs the Accessibility grant ARCA already asks for; without it this
/// quietly returns nil and the screenshot reader carries on alone.
///
/// Nothing calls it yet. Every node is several blocking calls into another
/// process with no messaging timeout, so on the main actor a meeting app that
/// stops responding would hold the recording controls. It has to run off the
/// main actor with a timeout, and be checked on a real Zoom call and a real
/// Meet call, before `MeetingRosterWatcher` starts it.
@MainActor
enum MeetingAXReader {
    static func readNow() -> MeetingRoster? {
        guard AXIsProcessTrusted() else { return nil }
        for app in NSWorkspace.shared.runningApplications {
            guard let id = app.bundleIdentifier, let kind = kind(for: id) else { continue }
            let element = AXUIElementCreateApplication(app.processIdentifier)
            for window in children(of: element, attribute: kAXWindowsAttribute) {
                if kind == .meet, !(string(window, kAXTitleAttribute)?.lowercased().contains("meet") ?? false) {
                    continue
                }
                var budget = 4_000
                let tree = node(window, depth: 0, budget: &budget)
                let reading = MeetingAXRoster.read(tree, app: kind)
                guard !reading.participants.isEmpty || reading.activeSpeaker != nil else { continue }
                return MeetingRoster(participants: reading.participants, activeSpeaker: reading.activeSpeaker)
            }
        }
        return nil
    }

    private static func kind(for bundleID: String) -> MeetingAXRoster.App? {
        if bundleID.hasPrefix("us.zoom") || bundleID.hasPrefix("app.zoom") { return .zoom }
        let browsers = ["com.google.Chrome", "com.apple.Safari", "company.thebrowser", "com.microsoft.edgemac",
                        "com.brave.Browser"]
        return browsers.contains(where: bundleID.hasPrefix) ? .meet : nil
    }

    /// Bounded walk: a browser tab can hold tens of thousands of nodes.
    private static func node(_ element: AXUIElement, depth: Int, budget: inout Int) -> MeetingAXRoster.Node {
        budget -= 1
        var result = MeetingAXRoster.Node(
            role: string(element, kAXRoleAttribute) ?? "",
            title: string(element, kAXTitleAttribute),
            value: string(element, kAXValueAttribute),
            label: string(element, kAXDescriptionAttribute))
        guard depth < 30, budget > 0 else { return result }
        for child in children(of: element, attribute: kAXChildrenAttribute) {
            guard budget > 0 else { break }
            result.children.append(node(child, depth: depth + 1, budget: &budget))
        }
        return result
    }

    private static func string(_ element: AXUIElement, _ attribute: String) -> String? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else { return nil }
        return value as? String
    }

    private static func children(of element: AXUIElement, attribute: String) -> [AXUIElement] {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else { return [] }
        return value as? [AXUIElement] ?? []
    }
}
#endif
