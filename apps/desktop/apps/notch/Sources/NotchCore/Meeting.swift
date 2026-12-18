import Foundation

// "회의 중인 것 같아요. Arca가 들을까요?" and the meeting-window snapshots, without a screen: which
// app is in a call, when to ask, which window to capture and when a new snapshot is worth keeping.
// Ported from the native app's MeetingDetector (apps/arca, Features/Meeting/MeetingDetector.swift).

/// A meeting-capable app. Browsers and Electron apps capture the microphone from helper processes
/// (Chrome → com.google.Chrome.helper, Safari → com.apple.WebKit.GPU), so the microphone is matched
/// by bundle-id prefix and the window by the app that owns it.
public struct MeetingApp: Equatable, Sendable {
    public var label: String
    public var mic: [String]
    public var window: [String]
    /// A browser or a chat app: only a window whose title reads like a call is captured, never
    /// the rest of the browsing or the chat list.
    public var titled: Bool
}

public let meetingApps: [MeetingApp] = [
    MeetingApp(label: "Zoom", mic: ["us.zoom", "app.zoom"], window: ["us.zoom", "app.zoom"], titled: false),
    MeetingApp(label: "Teams", mic: ["com.microsoft.teams"], window: ["com.microsoft.teams"], titled: false),
    MeetingApp(label: "FaceTime", mic: ["com.apple.FaceTime"], window: ["com.apple.FaceTime"], titled: false),
    MeetingApp(label: "Slack", mic: ["com.tinyspeck.slackmacgap"], window: ["com.tinyspeck.slackmacgap"], titled: true),
    MeetingApp(label: "Discord", mic: ["com.hnc.Discord"], window: ["com.hnc.Discord"], titled: false),
    MeetingApp(label: "Chrome", mic: ["com.google.Chrome"], window: ["com.google.Chrome"], titled: true),
    MeetingApp(label: "Safari", mic: ["com.apple.WebKit", "com.apple.Safari"], window: ["com.apple.Safari"], titled: true),
    MeetingApp(label: "Arc", mic: ["company.thebrowser"], window: ["company.thebrowser"], titled: true),
    MeetingApp(label: "Brave", mic: ["com.brave.Browser"], window: ["com.brave.Browser"], titled: true),
    MeetingApp(label: "Firefox", mic: ["org.mozilla"], window: ["org.mozilla"], titled: true),
    MeetingApp(label: "Edge", mic: ["com.microsoft.edgemac"], window: ["com.microsoft.edgemac"], titled: true),
]

public func meetingApp(micBundle bundle: String) -> MeetingApp? {
    meetingApps.first { app in app.mic.contains { bundle.hasPrefix($0) } }
}

/// Decides when to ask. One question per call: a call is an app holding the microphone, and it
/// counts as the same call until the app has let go of it for `gap` (mute, a reconnect).
public struct MeetingWatch: Sendable {
    public static let gap: TimeInterval = 120
    private var seen: [String: Date] = [:]
    /// Calls already asked about, recorded or in progress before Arca started.
    private var settled: Set<String> = []
    private var primed = false

    public init() {}

    /// The labels of the meeting apps holding the microphone now, in table order.
    public static func calls(micBundles: [String]) -> [String] {
        let live = Set(micBundles.compactMap { meetingApp(micBundle: $0)?.label })
        return meetingApps.map(\.label).filter(live.contains)
    }

    /// The call to ask about, at most once per call. `enabled` is the setting; `recording` means
    /// Arca already listens (that call is then handled too).
    public mutating func scan(calls: [String], now: Date, enabled: Bool, recording: Bool) -> String? {
        for label in calls {
            if let last = seen[label], now.timeIntervalSince(last) <= Self.gap {} else { settled.remove(label) }
            seen[label] = now
        }
        // A call that was already going when Arca started is not a call that just began.
        if !primed || !enabled || recording {
            primed = true
            settled.formUnion(calls)
            return nil
        }
        guard let label = calls.first(where: { !settled.contains($0) }) else { return nil }
        settled.insert(label)
        return label
    }
}

/// An on-screen window as ScreenCaptureKit lists it.
public struct WindowInfo: Equatable, Sendable {
    public var id: UInt32
    public var bundle: String
    public var title: String
    public var width: Double
    public var height: Double
    /// 0 for an ordinary app window.
    public var layer: Int
    public init(id: UInt32, bundle: String, title: String, width: Double, height: Double, layer: Int) {
        self.id = id; self.bundle = bundle; self.title = title; self.width = width; self.height = height; self.layer = layer
    }
}

private let callTitle = try! NSRegularExpression(
    pattern: #"meet|zoom|teams|huddle|허들|whereby|webex|facetime|회의|통화|meeting|\bcall\b"#, options: [.caseInsensitive])

/// The meeting's window: the largest ordinary window of the app, and for a browser or Slack only a
/// window titled like a call. nil means nothing is captured.
public func meetingWindow(_ app: MeetingApp, in windows: [WindowInfo]) -> WindowInfo? {
    windows.filter { w in
        w.layer == 0 && w.width >= 200 && w.height >= 150 && app.window.contains { w.bundle.hasPrefix($0) }
            && (!app.titled || callTitle.firstMatch(in: w.title, range: NSRange(w.title.startIndex..., in: w.title)) != nil)
    }.max { $0.width * $0.height < $1.width * $1.height }
}

/// When a meeting-window snapshot is worth keeping: one at the start, then when the picture changed
/// (a new slide, a new shared screen), never closer than `minGap`, and at most `maxPerWindow` in any
/// `window` so a moving video grid settles near one a minute. A click on 📸 always takes one.
public struct SnapshotPlan: Sendable {
    public static let minGap: TimeInterval = 30
    public static let window: TimeInterval = 600
    public static let maxPerWindow = 10
    /// The share of thumbnail cells that must change, and by how much each.
    public static let changedShare = 0.08
    public static let cellDelta = 24
    /// How often the window is looked at (a small thumbnail) while a recording runs.
    public static let checkEvery: TimeInterval = 10

    public private(set) var taken: [Date] = []
    private var last: [UInt8]?

    public init() {}

    public static func changed(_ a: [UInt8], _ b: [UInt8]) -> Bool {
        guard a.count == b.count, !a.isEmpty else { return true }
        let moved = zip(a, b).filter { abs(Int($0) - Int($1)) > cellDelta }.count
        return Double(moved) / Double(a.count) >= changedShare
    }

    public func wants(thumb: [UInt8], now: Date, manual: Bool = false) -> Bool {
        if manual { return true }
        guard let previous = taken.last, let last else { return true }
        guard now.timeIntervalSince(previous) >= Self.minGap else { return false }
        guard taken.filter({ now.timeIntervalSince($0) < Self.window }).count < Self.maxPerWindow else { return false }
        return Self.changed(last, thumb)
    }

    /// The snapshot was kept: later changes are measured from it.
    public mutating func took(thumb: [UInt8], at now: Date) {
        taken.append(now)
        taken.removeAll { now.timeIntervalSince($0) >= Self.window }
        last = thumb
    }
}

/// Whether meeting snapshots run: only while a recording the person started is live (not paused),
/// with Screen Recording allowed and a meeting window to capture. Otherwise audio goes on alone.
public func snapshotsLive(capture: Capture?, permission: Bool, window: Bool) -> Bool {
    capture?.phase == "recording" && permission && window
}

/// `POST /v3/meetings/capture/snapshot`: the JPEG and its on-device OCR text.
public func snapshotBody(jpeg: Data, text: String) -> Data? {
    guard !jpeg.isEmpty else { return nil }
    return try? JSONSerialization.data(withJSONObject: ["jpeg": jpeg.base64EncodedString(), "text": text], options: [.sortedKeys])
}
