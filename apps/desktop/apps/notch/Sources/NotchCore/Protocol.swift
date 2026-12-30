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
    /// "Ask when a meeting starts" (on unless the person turned it off).
    public var askMeetings: Bool = true
    /// "Offer to send notes when they are ready": follows the notifications setting.
    public var offerSend: Bool = true
}

public enum Inbound: Equatable, Sendable {
    case config(LaunchConfig)
    /// Something changed in the daemon (a chat event): read now instead of at the next tick.
    case refresh
    case language(korean: Bool)
    /// The person changed "My Arca" color in the app: nil is the original art.
    case character(color: String?)
    /// Renders the panel as it is now into a PNG (the proof screenshots; screen capture needs a
    /// permission an SSH session never has). `expanded` opens the panel first; `talk` draws the
    /// Talk overlay instead, opening it if it is closed.
    case snapshot(path: String, expanded: Bool, talk: Bool = false)
    /// The sidebar's main chat (`isMainThread` in the window), or nil before there is one.
    case main(String?)
    /// The window's voice session, while the Talk overlay is open.
    case talk(TalkPhase)
    /// The shell is through with a click on Record. nil: it records, or the start was taken back.
    case recordAnswered(RecordFailure?)
    /// The "ask when a meeting starts" setting changed.
    case askMeetings(Bool)
    /// The send-offer setting changed.
    case offerSend(Bool)
    #if DEBUG
    /// Dev only, debug builds only (and only with ARCA_NOTCH_PROOF set): press the control with this
    /// id, through the same call its button makes. The Studio proof runs have no Accessibility
    /// permission to click. A release build has neither this case nor its parsing.
    case press(id: String)
    #endif
}

/// What the window's voice session is doing (`TalkPhase` in components/talk/session.ts, plus off).
public enum TalkPhase: String, Equatable, Sendable {
    case idle, preparing, listening, thinking, speaking, error
    public var live: Bool { self != .idle && self != .error }
}

/// A thread the app made (64 hex) or one imported from another agent; the daemon's `valid_thread_id`.
public func validThreadId(_ id: String) -> Bool {
    if id.count == 64 { return id.unicodeScalars.allSatisfy { CharacterSet(charactersIn: "0123456789abcdefABCDEF").contains($0) } }
    let parts = id.split(separator: ":", maxSplits: 2, omittingEmptySubsequences: false)
    guard parts.count == 3, parts[0] == "import", ["claudeAgent", "codex", "pi"].contains(String(parts[1])),
          (1...96).contains(parts[2].count) else { return false }
    return parts[2].unicodeScalars.allSatisfy { $0.isASCII && (CharacterSet.alphanumerics.contains($0) || $0 == "-" || $0 == "_") }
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
                                       color: validColor(object["color"]), askMeetings: object["askMeetings"] as? Bool ?? true,
                                       offerSend: object["offerSend"] as? Bool ?? true))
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
        return .snapshot(path: path, expanded: object["expanded"] as? Bool ?? false, talk: object["talk"] as? Bool ?? false)
    case "main":
        if object["id"] is NSNull || object["id"] == nil { return .main(nil) }
        guard let id = object["id"] as? String, validThreadId(id) else { return nil }
        return .main(id)
    case "talk":
        guard let value = object["phase"] as? String, let phase = TalkPhase(rawValue: value) else { return nil }
        return .talk(phase)
    case "record-answered":
        return .recordAnswered((object["refusal"] as? String).flatMap(RecordFailure.init))
    case "ask-meetings":
        guard let value = object["value"] as? Bool else { return nil }
        return .askMeetings(value)
    case "offer-send":
        guard let value = object["value"] as? Bool else { return nil }
        return .offerSend(value)
    #if DEBUG
    case "press":
        guard let id = object["id"] as? String, !id.isEmpty, id.count < 200 else { return nil }
        return .press(id: id)
    #endif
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
    /// Start or stop a meeting recording. The shell does it: only it can ask for the microphone.
    case record(start: Bool)
    /// The Talk overlay opened or closed: the window runs its voice session against the main chat.
    case startTalk
    case stopTalk
    /// A to-do row without a chat behind it: show the Actions place.
    case openActions

    public var line: String {
        let object: [String: Any]
        switch self {
        case .ready: object = ["type": "ready"]
        case .toggleWindow: object = ["type": "toggle-window"]
        case .openThread(let id): object = ["type": "open-thread", "id": id]
        case .openMeeting(let id): object = ["type": "open-meeting", "id": id]
        case .attach(let paths): object = ["type": "attach", "paths": paths]
        case .snapshotSaved(let path): object = ["type": "snapshot", "path": path]
        case .record(let start): object = ["type": "record", "action": start ? "start" : "stop"]
        case .startTalk: object = ["type": "start-talk"]
        case .stopTalk: object = ["type": "stop-talk"]
        case .openActions: object = ["type": "open-actions"]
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
    /// Offset of the physical cutout from the display midpoint, in points.
    public let centerOffset: Double
    /// When macOS reports the top inset but not the cutout edges, place the pill below it.
    public let topInset: Double

    /// A centered band needs the same reserved width on either side of the camera,
    /// including when the badge is empty or expands into a recording timer.
    public func flanks(recording: Bool, snapshotting: Bool) -> (left: Double, right: Double) {
        let badge: Double = recording ? (snapshotting ? 104 : 86) : 38
        return (hasNotch ? badge : 38, badge)
    }

    /// `safeTop` is `NSScreen.safeAreaInsets.top`; the auxiliary widths are the menu-bar areas left and
    /// right of the notch (`auxiliaryTopLeftArea` / `auxiliaryTopRightArea`).
    public init(screenWidth: Double, safeTop: Double, leftWidth: Double?, rightWidth: Double?) {
        if safeTop > 0, let leftWidth, let rightWidth, screenWidth - leftWidth - rightWidth > 0 {
            notchWidth = screenWidth - leftWidth - rightWidth
            notchHeight = safeTop
            hasNotch = true
            centerOffset = (leftWidth - rightWidth) / 2
            topInset = 0
        } else {
            centerOffset = 0
            topInset = max(0, safeTop)
            notchWidth = 0
            notchHeight = 0
            hasNotch = false
        }
    }
}
