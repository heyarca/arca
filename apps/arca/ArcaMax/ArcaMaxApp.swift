import SwiftUI
import CoreText
import ArcaMaxKit

@main struct ArcaMaxApp: App {
  init() {
    MaxFont.register()
    if ProcessInfo.processInfo.environment["ARCA_MAX_APPEARANCE"] == "dark" { NSApplication.shared.appearance = NSAppearance(named: .darkAqua) }  // dev aid for screenshots
  }
  var body: some Scene {
    WindowGroup("Arca Max") { ChatView().frame(minWidth: 520, minHeight: 560) }
      .windowStyle(.hiddenTitleBar)
      .defaultSize(width: 820, height: 900)
  }
}
