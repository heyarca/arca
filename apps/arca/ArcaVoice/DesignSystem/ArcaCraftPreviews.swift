#if DEBUG && os(macOS)
import SwiftUI
import AppKit

@MainActor
enum ArcaCraftPreviews {
    static func render(to directory: URL) {
        for scheme in [ColorScheme.light, .dark] {
            let renderer = ImageRenderer(content: Sheet()
                .environment(\.colorScheme, scheme).frame(width: 440, height: 956))
            renderer.scale = 2
            guard let image = renderer.cgImage else { continue }
            let representation = NSBitmapImageRep(cgImage: image)
            try? representation.representation(using: .png, properties: [:])?
                .write(to: directory.appendingPathComponent("foundation-\(scheme == .light ? "light" : "dark").png"))
        }
    }

    private struct Sheet: View {
        @State private var tab: ArcaPhoneTab = .chat
        @State private var segment = 0
        var body: some View {
            VStack(spacing: 12) {
                ArcaFloatingHeader {
                    ArcaHeaderRoundButton(label: "Conversations", action: {})
                } center: {
                    ArcaHeaderIdentity(name: "ARCA") { ArcaPetAvatar(size: 58) }
                } trailing: {
                    ArcaHeaderCapsuleButton(title: "New", action: {})
                }
                .padding(.top, 68)
                Text("Today · 오늘").font(ArcaFont.font(12)).foregroundStyle(ArcaTheme.faint)
                ArcaTextBubble(isUser: true) { Text("Summarize this recording.") }
                    .frame(maxWidth: .infinity, alignment: .trailing)
                ArcaTextBubble(joinsNext: true) { Text("Your notes are ready.\n회의 기록을 정리했어요.") }
                    .frame(maxWidth: .infinity, alignment: .leading)
                ArcaInfoCard {
                    Text("Recording summary").arcaText(.headline)
                    ArcaInfoFields {
                        ArcaInfoField(label: "Source", value: "Design review · 디자인 리뷰")
                    }
                }
                ArcaActionCard(caption: "Review before sending", symbol: "envelope") {
                    Button("Review draft · 초안 검토") {}
                        .buttonStyle(.plain)
                }
                ArcaSegmented(selection: $segment, options: [(0, "Recordings"), (1, "Notes")])
                ArcaListCard {
                    ArcaListRow(height: 44, showsSeparator: false) {
                        HStack { Text("Settings · 설정"); Spacer(); Image(systemName: "chevron.right") }
                    }
                }
                Spacer(minLength: 0)
                ArcaComposerShell {
                    Image(systemName: "plus").frame(width: 24)
                    Text("Talk to ARCA").font(ArcaFont.font(16)).foregroundStyle(ArcaTheme.placeholder)
                    Spacer(minLength: 0)
                    Image(systemName: "mic").frame(width: 22)
                    ArcaPrimaryRoundButton(symbol: "waveform", label: "Talk", action: {})
                }
                ArcaFloatingTabBar(selection: $tab).padding(.top, -2)
            }
            .padding(.horizontal, 16).padding(.bottom, 21)
            .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
        }
    }
}
#endif
