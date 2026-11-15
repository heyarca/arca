import SwiftUI
import ArcaVoiceKit

/// The one markdown renderer for everything ARCA writes — chat replies,
/// meeting notes, day reports.
///
/// `Text(LocalizedStringKey:)` only understands inline markdown, so headings,
/// bullets and code fences came out as literal `#`, `-` and backticks. This
/// splits the text into blocks first (headings, bullets, numbered items, code
/// fences, paragraphs), styles each block, and hands only the inline runs to
/// `AttributedString(markdown:)`.
struct MarkdownText: View {
    let markdown: String
    var font: Font
    var tint: Color
    private let usesDefaultMacTypography: Bool

    /// Default body typography follows each platform's app hierarchy.
    init(_ markdown: String) {
        #if os(macOS)
        self.markdown = markdown
        self.font = ArcaFont.font(15)
        self.tint = ArcaTheme.link
        self.usesDefaultMacTypography = true
        #else
        self.init(markdown, font: ArcaFont.font(16), tint: ArcaTheme.link)
        #endif
    }

    init(_ markdown: String, font: Font, tint: Color) {
        self.markdown = markdown
        self.font = font
        self.tint = tint
        self.usesDefaultMacTypography = false
    }

    var body: some View {
        if usesDefaultMacTypography {
            blocks.arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
        } else {
            blocks
        }
    }

    @ViewBuilder private var blocks: some View {
        let blocks = MarkdownBlockParser.parse(markdown)
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                render(block, isFirst: index == 0)
            }
        }
        .font(font)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func render(_ block: MarkdownBlockParser.Block, isFirst: Bool) -> some View {
        switch block {
        case .heading(let level, let text):
            inline(text)
                #if os(macOS)
                .arcaTypography(size: level <= 1 ? 20 : level == 2 ? 17 : 16,
                                lineHeight: level <= 1 ? 26 : level == 2 ? 22 : 20,
                                weight: level <= 1 ? .bold : .semibold)
                #else
                .arcaTypography(size: level <= 1 ? 20 : level == 2 ? 18 : 16,
                                lineHeight: level <= 1 ? 26 : level == 2 ? 24 : 20,
                                weight: level <= 1 ? .bold : .semibold)
                #endif
                .padding(.top, isFirst ? 0 : 6)
        case .paragraph(let text):
            inline(text)
        case .literal(let text):
            Text(text)
        case .bullets(let items):
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    let task = MarkdownInlineParser.taskListItem(item)
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        if let task {
                            Image(systemName: task.checked ? "checkmark.square" : "square")
                                .accessibilityLabel(task.checked ? L("완료한 항목", "Completed item") : L("미완료 항목", "Incomplete item"))
                        } else {
                            #if os(macOS)
                            Circle().fill(ArcaTheme.dim).frame(width: 5, height: 5).offset(y: -2)
                            #else
                            Circle().fill(.secondary).frame(width: 5, height: 5).offset(y: -2)
                            #endif
                        }
                        inline(task?.text ?? item)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        case .numbered(let start, let items):
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("\(start + index).")
                            .font(font.weight(.semibold))
                            #if os(macOS)
                            .foregroundStyle(ArcaTheme.dim)
                            #else
                            .foregroundStyle(.secondary)
                            #endif
                        .frame(minWidth: 18, alignment: .trailing)
                        inline(item)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        case .quote(let text):
            HStack(alignment: .top, spacing: 10) {
                #if os(macOS)
                RoundedRectangle(cornerRadius: 2).fill(ArcaTheme.dim).frame(width: 3)
                inline(text).foregroundStyle(ArcaTheme.dim)
                #else
                RoundedRectangle(cornerRadius: 2).fill(.secondary).frame(width: 3)
                inline(text).foregroundStyle(.secondary)
                #endif
            }
        case .code(let language, let code):
            CodeBlock(language: language, code: code)
        case .divider:
            Rectangle().fill(ArcaTheme.line2).frame(height: 1).padding(.vertical, 4)
        }
    }

    private func inline(_ text: String) -> Text {
        Text(MarkdownInlineText.styled(MarkdownInlineParser.parse(text), tint: tint))
    }
}

/// Inline-only Markdown for compact summaries. Block layout belongs to MarkdownText.
struct MarkdownInlineText: View {
    let markdown: String
    var tint: Color
    var allowsLinks: Bool

    init(_ markdown: String, tint: Color = ArcaTheme.link, allowsLinks: Bool = true) {
        self.markdown = markdown
        self.tint = tint
        self.allowsLinks = allowsLinks
    }

    var body: some View { Text(Self.attributed(markdown, tint: tint, allowsLinks: allowsLinks)) }

    static func attributed(_ markdown: String, tint: Color, allowsLinks: Bool = true) -> AttributedString {
        styled(MarkdownInlineParser.compact(markdown, allowsLinks: allowsLinks), tint: tint)
    }

    static func styled(_ value: AttributedString, tint: Color) -> AttributedString {
        var attributed = value
        for run in Array(attributed.runs) where run.link != nil {
            attributed[run.range].foregroundColor = tint
            attributed[run.range].underlineStyle = .single
        }
        return attributed
    }
}

/// A fenced code block: monospaced, dimmed card, language tag, copy button.
private struct CodeBlock: View {
    let language: String?
    let code: String
    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text((language ?? "code").lowercased())
                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .foregroundStyle(.secondary)
                    #endif
                Spacer()
                Button {
                    if ArcaClipboard.copy(code) {
                        withAnimation { copied = true }
                        Task { @MainActor in
                            try? await Task.sleep(for: .seconds(1.4))
                            withAnimation { copied = false }
                        }
                    }
                } label: {
                    Label(copied ? L("복사했어요", "Copied") : L("복사", "Copy"),
                          systemImage: copied ? "checkmark" : "doc.on.doc")
                        #if os(macOS)
                        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                        #else
                        .font(.system(size: 12, weight: .semibold))
                        #endif
                        .labelStyle(.titleAndIcon)
                }
                .buttonStyle(.plain)
                #if os(macOS)
                .foregroundStyle(copied ? ArcaTheme.live : ArcaTheme.dim)
                #else
                .foregroundStyle(copied ? .green : .secondary)
                #endif
            }
            .padding(.horizontal, 10).padding(.vertical, 6)
            .background(ArcaTheme.surface)
            ScrollView(.horizontal, showsIndicators: false) {
                Text(code)
                    .font(.system(.callout, design: .monospaced))
                    .textSelection(.enabled)
                    .padding(10)
            }
        }
        .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(ArcaTheme.line))
    }
}
