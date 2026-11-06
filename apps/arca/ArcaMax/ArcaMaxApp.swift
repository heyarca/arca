import SwiftUI
import ArcaMaxKit
@main struct ArcaMaxApp: App {
  var body: some Scene { WindowGroup("Arca Max") { ChatView() }.defaultSize(width: 760, height: 900) }
}
