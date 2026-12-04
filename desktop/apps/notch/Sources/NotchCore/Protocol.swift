import Foundation

// The private pipe to the Electron shell. Stdin carries the daemon address and its bearer on the
// first line (never argv, env or disk), then nudges; stdout carries what the person clicked.
// One JSON object per line both ways.

public struct LaunchConfig: Equatable, Sendable {
    public var port: Int
    public var bearer: String
    /// Folder holding arca-character-body.png.
    public var art: String
    public var korean: Bool
    /// The saved character color as #rrggbb; nil draws the art as it is (the default color).
    public var color: String? = nil
}

public enum Inbound: Equatable, Sendable {
    case config(LaunchConfig)
    /// Something changed in the daemon (a chat event): read now instead of at the next tick.
    case refresh
    case language(korean: Bool)
    /// The person changed "My Arca" color in the app: nil is the original art.
    case character(color: String?)
    /// Renders the panel as it is now into a PNG (the proof screenshots; screen capture needs a
    /// permission an SSH session never has). `expanded` opens the panel first.
    case snapshot(path: String, expanded: Bool)
}

public func readInbound(_ line: String) -> Inbound? {
    guard let data = line.data(using: .utf8),
          let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          let type = object["type"] as? String else { return nil }
    switch type {
    case "config":
        guard let port = object["port"] as? Int, (1...65_535).contains(port),
              let bearer = object["bearer"] as? String, !bearer.isEmpty, bearer.count <= 512,
              bearer.unicodeScalars.allSatisfy({ $0.value > 0x20 && $0.value < 0x7f }),
              let art = object["art"] as? String, art.hasPrefix("/") else { return nil }
        return .config(LaunchConfig(port: port, bearer: bearer, art: art, korean: (object["language"] as? String) == "ko",
                                       color: validColor(object["color"])))
    case "refresh":
        return .refresh
    case "language":
        guard let value = object["value"] as? String, value == "ko" || value == "en" else { return nil }
        return .language(korean: value == "ko")
    case "character":
        if object["color"] is NSNull { return .character(color: nil) }
        guard let color = validColor(object["color"]) else { return nil }
        return .character(color: color)
    case "snapshot":
        guard let path = object["path"] as? String, path.hasPrefix("/"), path.hasSuffix(".png") else { return nil }
        return .snapshot(path: path, expanded: object["expanded"] as? Bool ?? false)
    default:
        return nil
    }
}

private func validColor(_ value: Any?) -> String? {
    guard let hex = value as? String, parseHex(hex) != nil else { return nil }
    return hex.lowercased()
}

public enum Outbound: Equatable, Sendable {
    case ready
    /// The character was clicked: show the main window, or hide it when it is in front.
    case toggleWindow
    case openThread(String)
    case openMeeting(String)
    /// Files dropped on the notch, for a new chat.
    case attach([String])
    case snapshotSaved(String)

    public var line: String {
        let object: [String: Any]
        switch self {
        case .ready: object = ["type": "ready"]
        case .toggleWindow: object = ["type": "toggle-window"]
        case .openThread(let id): object = ["type": "open-thread", "id": id]
        case .openMeeting(let id): object = ["type": "open-meeting", "id": id]
        case .attach(let paths): object = ["type": "attach", "paths": paths]
        case .snapshotSaved(let path): object = ["type": "snapshot", "path": path]
        }
        let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys, .withoutEscapingSlashes])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }
}

/// The physical notch on a built-in display, or a synthetic pill where there is none.
public struct NotchGeometry: Equatable, Sendable {
    public var notchWidth: Double
    public var notchHeight: Double
    public var hasNotch: Bool

    /// `safeTop` is `NSScreen.safeAreaInsets.top`; the auxiliary widths are the menu-bar areas left and
    /// right of the notch (`auxiliaryTopLeftArea` / `auxiliaryTopRightArea`).
    public init(screenWidth: Double, safeTop: Double, leftWidth: Double?, rightWidth: Double?) {
        if safeTop > 0, let leftWidth, let rightWidth, screenWidth - leftWidth - rightWidth > 0 {
            notchWidth = screenWidth - leftWidth - rightWidth
            notchHeight = safeTop
            hasNotch = true
        } else {
            notchWidth = 0
            notchHeight = 0
            hasNotch = false
        }
    }
}
