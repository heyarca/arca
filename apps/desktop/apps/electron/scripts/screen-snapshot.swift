import AppKit
import CoreGraphics
import ScreenCaptureKit
import Vision

private struct Input: Decodable {
    let excludes: [String]
    let previous: Previous?
}

private struct Previous: Decodable {
    let window: UInt32
    let title: String
    let hash: String
}

private struct Sample: Encodable {
    let kind: String
    var window: UInt32? = nil
    var app: String? = nil
    var title: String? = nil
    var hash: String? = nil
    var text: String? = nil
}

private let excludedPrefixes = [
    "com.thezone.arca", "com.github.electron", "com.apple.systempreferences",
    "com.apple.securityagent", "com.apple.keychainaccess", "com.apple.passwords",
    "com.1password", "com.agilebits", "com.bitwarden", "com.dashlane", "com.lastpass",
    "org.keepassxc", "com.keepersecurity", "com.nordpass", "com.proton.pass",
    "me.proton.pass", "in.sinew.enpass", "com.enpass",
    "com.apple.safari", "com.google.chrome", "company.thebrowser", "com.microsoft.edgemac",
    "com.brave.browser", "org.mozilla.firefox", "com.vivaldi", "com.operasoftware",
    "com.naver.whale", "app.zen-browser", "com.duckduckgo", "com.kagi.kagimac",
    "org.chromium", "io.gitlab.librewolf", "com.ghostery", "org.torproject",
    "ai.perplexity.comet", "com.openai.atlas",
]

func excluded(bundle: String, app: String, title: String, custom: [String]) -> Bool {
    let id = bundle.lowercased()
    let name = app.lowercased()
    if id.isEmpty || excludedPrefixes.contains(where: { id.hasPrefix($0) }) { return true }
    if name.range(of: #"chrome|chromium|firefox|safari|browser|브라우저|librewolf|keepass|password|bitwarden|keychain"#,
                  options: .regularExpression) != nil { return true }
    if title.lowercased().range(of: #"incognito|private browsing|private window|inprivate|시크릿|비공개 브라우징|개인정보 보호 브라우징"#,
                                options: .regularExpression) != nil { return true }
    return custom.contains { name == $0 || id == $0 || id.hasPrefix($0 + ".") }
}

private func active() -> Bool {
    guard let session = CGSessionCopyCurrentDictionary() as? [String: Any],
          session["kCGSessionOnConsoleKey"] as? Bool == true,
          session["CGSSessionScreenIsLocked"] as? Bool != true else { return false }
    guard let anyInput = CGEventType(rawValue: UInt32.max) else { return false }
    return CGDisplayIsAsleep(CGMainDisplayID()) == 0 &&
        CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: anyInput) <= 120
}

// 9x8 grayscale difference hash. OCR runs only after the thumbnail changes.
private func frameHash(_ image: CGImage) -> UInt64? {
    var pixels = [UInt8](repeating: 0, count: 72)
    let rendered = pixels.withUnsafeMutableBytes { bytes -> Bool in
        guard let context = CGContext(data: bytes.baseAddress, width: 9, height: 8,
                                      bitsPerComponent: 8, bytesPerRow: 9,
                                      space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0) else { return false }
        context.interpolationQuality = .medium
        context.draw(image, in: CGRect(x: 0, y: 0, width: 9, height: 8))
        return true
    }
    guard rendered else { return nil }
    var hash: UInt64 = 0
    for row in 0..<8 {
        for col in 0..<8 {
            hash = (hash << 1) | (pixels[row * 9 + col] > pixels[row * 9 + col + 1] ? 1 : 0)
        }
    }
    return hash
}

private func bounded(_ value: String, bytes: Int) -> String {
    var end = value.utf8.index(value.utf8.startIndex, offsetBy: bytes, limitedBy: value.utf8.endIndex) ?? value.utf8.endIndex
    if let index = String.Index(end, within: value) {
        return String(value[..<index])
    }
    // Move to the start of a complete character.
    while end > value.utf8.startIndex {
        value.utf8.formIndex(before: &end)
        if let index = String.Index(end, within: value) { return String(value[..<index]) }
    }
    return ""
}

@MainActor
private func capture(_ input: Input) async throws -> Sample {
    let skipped = Sample(kind: "skipped")
    guard CGPreflightScreenCaptureAccess(), active(),
          let front = NSWorkspace.shared.frontmostApplication,
          let bundle = front.bundleIdentifier, let app = front.localizedName,
          !excluded(bundle: bundle, app: app, title: "", custom: input.excludes) else { return skipped }

    let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
    guard active(), NSWorkspace.shared.frontmostApplication?.processIdentifier == front.processIdentifier,
          let ordered = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]],
          let first = ordered.first(where: {
              ($0[kCGWindowLayer as String] as? Int) == 0
          }),
          first[kCGWindowOwnerPID as String] as? pid_t == front.processIdentifier,
          let id = first[kCGWindowNumber as String] as? UInt32,
          let window = content.windows.first(where: { $0.windowID == id && $0.isOnScreen }),
          let title = window.title, !title.isEmpty,
          !excluded(bundle: bundle, app: app, title: title, custom: input.excludes) else { return skipped }

    let scale = min(1, 1440 / max(window.frame.width, window.frame.height))
    guard window.frame.width * scale >= 32, window.frame.height * scale >= 32 else { return skipped }
    let config = SCStreamConfiguration()
    config.width = Int(window.frame.width * scale)
    config.height = Int(window.frame.height * scale)
    config.showsCursor = false
    config.ignoreShadowsSingleWindow = true
    let image = try await SCScreenshotManager.captureImage(contentFilter: SCContentFilter(desktopIndependentWindow: window), configuration: config)
    guard active(), NSWorkspace.shared.frontmostApplication?.processIdentifier == front.processIdentifier,
          let hash = frameHash(image) else { return skipped }

    let name = bounded(app, bytes: 80)
    let label = bounded(title, bytes: 180)
    let current = String(hash, radix: 16)
    if let previous = input.previous, previous.window == id, previous.title == label,
       let bits = UInt64(previous.hash, radix: 16), (bits ^ hash).nonzeroBitCount <= 3 {
        return Sample(kind: "unchanged", app: name, title: label)
    }

    let text = try recognize(image)
    guard active(), NSWorkspace.shared.frontmostApplication?.processIdentifier == front.processIdentifier else { return skipped }
    return Sample(kind: "changed", window: id, app: name, title: label, hash: current, text: text)
}

private func recognize(_ image: CGImage) throws -> String {
    let request = VNRecognizeTextRequest()
    // Korean is supported by the accurate recognizer on macOS 15 and later.
    request.recognitionLevel = .accurate
    request.recognitionLanguages = ["ko-KR", "en-US"]
    request.usesLanguageCorrection = false
    try VNImageRequestHandler(cgImage: image).perform([request])
    let text = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n")
    return bounded(text, bytes: 700)
}

@main
struct ScreenSnapshot {
    @MainActor static func main() async {
        #if SNAPSHOT_TEST
        if CommandLine.arguments.dropFirst().first == "fixture" {
            do { try fixture() } catch { exit(1) }
            return
        }
        #endif
        if CommandLine.arguments.dropFirst().first == "request" {
            print(CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() ? "granted" : "required")
            return
        }
        do {
            let input = try JSONDecoder().decode(Input.self, from: FileHandle.standardInput.readDataToEndOfFile())
            let result = try await capture(input)
            print(String(decoding: try JSONEncoder().encode(result), as: UTF8.self))
        } catch {
            // Errors can include system window metadata; keep them off stdout and logs.
            print("{\"kind\":\"skipped\"}")
        }
    }
}

#if SNAPSHOT_TEST
private func fixture() throws {
    precondition(excluded(bundle: "com.1password.1password", app: "1Password", title: "", custom: []))
    precondition(excluded(bundle: "com.apple.systempreferences", app: "System Settings", title: "", custom: []))
    precondition(excluded(bundle: "com.thezone.arca.desktop.electron", app: "Arca", title: "", custom: []))
    precondition(excluded(bundle: "com.google.Chrome", app: "Chrome", title: "Ordinary title", custom: []))
    precondition(excluded(bundle: "test.window", app: "Window", title: "Incognito", custom: []))
    precondition(excluded(bundle: "test.editor.helper", app: "Editor", title: "", custom: ["test.editor"]))
    precondition(!excluded(bundle: "com.apple.TextEdit", app: "TextEdit", title: "Sample", custom: []))

    let canvas = NSImage(size: NSSize(width: 1440, height: 900), flipped: true) { rect in
        NSColor.white.setFill()
        rect.fill()
        let font = NSFont(name: "AppleSDGothicNeo-Regular", size: 27) ?? NSFont.systemFont(ofSize: 27)
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.black]
        for row in 0..<18 {
            ((row.isMultiple(of: 2) ? "Snapshot fixture: write the project roadmap." : "프로젝트 회의") as NSString)
                .draw(at: NSPoint(x: 48, y: 32 + row * 44), withAttributes: attributes)
        }
        return true
    }
    guard let image = canvas.cgImage(forProposedRect: nil, context: nil, hints: nil), let hash = frameHash(image) else {
        throw NSError(domain: "SnapshotFixture", code: 1)
    }
    precondition(frameHash(image) == hash)
    let text = try recognize(image)
    guard text.contains("Snapshot fixture"), text.contains("프로젝트") else {
        FileHandle.standardError.write(Data(text.utf8))
        throw NSError(domain: "SnapshotFixtureOCR", code: 1)
    }
    print(text.utf8.count)
}
#endif
