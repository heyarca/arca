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

            let adapterRenderer = ImageRenderer(content: MarkdownAdapterSheet()
                .environment(\.colorScheme, scheme).frame(width: 800, height: 900))
            adapterRenderer.scale = 2
            if let image = adapterRenderer.cgImage {
                let representation = NSBitmapImageRep(cgImage: image)
                try? representation.representation(using: .png, properties: [:])?
                    .write(to: directory.appendingPathComponent("foundation-markdown-adapters-\(scheme == .light ? "light" : "dark").png"))
            }

            let mixedRenderer = ImageRenderer(content: MixedMarkdownSheet()
                .environment(\.colorScheme, scheme).frame(width: 600, height: 900))
            mixedRenderer.scale = 2
            if let image = mixedRenderer.cgImage {
                let representation = NSBitmapImageRep(cgImage: image)
                try? representation.representation(using: .png, properties: [:])?
                    .write(to: directory.appendingPathComponent("foundation-markdown-mixed-surfaces-\(scheme == .light ? "light" : "dark").png"))
            }
        }
    }

    private struct MixedMarkdownSheet: View {
        private let source = """
        > A fictional quoted note.

        A **bold \\(a_b\\) span** and [formula $x$](https://example.test/math).

        - First item
        - **Second item**

        [Source](https://example.test/notes)

        ```swift
        let label = "**literal.**은"
        print(label)
        ```
        """

        var body: some View {
            VStack(alignment: .leading, spacing: 16) {
                Text("Mixed surface Markdown").arcaTypography(size: 20, lineHeight: 26, weight: .semibold)
                Text("Fixed peach user bubble").arcaTypography(size: 13, lineHeight: 18)
                ArcaTextBubble(isUser: true) {
                    MarkdownText(source, font: ArcaFont.font(15), tint: ArcaTheme.userInk,
                                 secondaryColor: ArcaTheme.userInk)
                }
                Text("Adaptive assistant bubble").arcaTypography(size: 13, lineHeight: 18)
                ArcaTextBubble {
                    MarkdownText(source, font: ArcaFont.font(15), tint: ArcaTheme.link)
                }
                Spacer(minLength: 0)
            }
            .padding(24)
            .foregroundStyle(ArcaTheme.ink)
            .background(ArcaTheme.bg)
        }
    }

    private struct MarkdownAdapterSheet: View {
        private let identity = "mina_*studio*__team"
        private let summary = "**Ready.**은 `draft_v2`에 있어요."

        var body: some View {
            VStack(alignment: .leading, spacing: 24) {
                Text("Literal defaults and explicit Markdown").arcaTypography(size: 20, lineHeight: 26, weight: .semibold)
                HStack(alignment: .top, spacing: 24) {
                    ArcaInfoCard {
                        ArcaInfoField(label: "Literal identity", value: identity)
                    }
                    ArcaInfoCard {
                        ArcaInfoField(label: "Generated value", value: summary, valueIsMarkdown: true)
                    }
                }
                Text("Standard caption branch").arcaTypography(size: 13, lineHeight: 18)
                captionPair
                Text("Accessibility caption branch").arcaTypography(size: 13, lineHeight: 18)
                captionPair.environment(\.dynamicTypeSize, .accessibility1)
                Spacer(minLength: 0)
            }
            .padding(24)
            .foregroundStyle(ArcaTheme.ink)
            .background(ArcaTheme.bg)
        }

        private var captionPair: some View {
            HStack(alignment: .top, spacing: 24) {
                ArcaActionCard(caption: identity, symbol: "person", trailingLabel: "Identity") {
                    Text("Literal source")
                }
                ArcaActionCard(caption: summary, symbol: "text.alignleft", trailingLabel: "Summary", captionIsMarkdown: true) {
                    Text("Markdown source")
                }
            }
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
