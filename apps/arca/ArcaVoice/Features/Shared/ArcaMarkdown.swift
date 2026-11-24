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
    private let secondaryColor: Color
    private let usesDefaultMacTypography: Bool

    /// Default body typography follows each platform's app hierarchy.
    init(_ markdown: String) {
        #if os(macOS)
        self.markdown = markdown
        self.font = ArcaFont.font(15)
        self.tint = ArcaTheme.link
        self.secondaryColor = ArcaTheme.dim
        self.usesDefaultMacTypography = true
        #else
        self.init(markdown, font: ArcaFont.font(16), tint: ArcaTheme.link)
        #endif
    }

    init(_ markdown: String, font: Font, tint: Color, secondaryColor: Color? = nil) {
        self.markdown = markdown
        self.font = font
        self.tint = tint
        #if os(macOS)
        self.secondaryColor = secondaryColor ?? ArcaTheme.dim
        #else
        self.secondaryColor = secondaryColor ?? .secondary
        #endif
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
        case .bullets, .numbered, .structuredList:
            MarkdownListRows(rows: block.listRows, font: font, markerColor: secondaryColor) { row in
                VStack(alignment: .leading, spacing: 4) {
                    if let text = row.text {
                        inline(text).fixedSize(horizontal: false, vertical: true)
                    }
                    ForEach(Array(row.body.enumerated()), id: \.offset) { _, child in
                        AnyView(render(child, isFirst: true))
                    }
                }
            }
        case .quote(let text):
            inline(text)
                .foregroundStyle(secondaryColor)
                .padding(.leading, 13)
                .frame(maxWidth: .infinity, alignment: .leading)
                .overlay(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 2).fill(secondaryColor).frame(width: 3)
                }
        case .code(let language, let code):
            CodeBlock(language: language, code: code)
        case .divider:
            Rectangle().fill(ArcaTheme.line2).frame(height: 1).padding(.vertical, 4)
        case .table(let table):
            MarkdownTable(table: table, tint: tint)
        }
    }

    private func inline(_ text: String) -> Text {
        Text(MarkdownInlineText.styled(MarkdownInlineParser.parse(text), tint: tint))
    }
}

struct MarkdownTaskCheckbox: View {
    let checked: Bool

    var body: some View {
        Image(systemName: checked ? "checkmark.square" : "square")
            .accessibilityLabel(checked ? L("완료한 항목", "Completed item") : L("미완료 항목", "Incomplete item"))
    }
}

/// Shared labels and hanging indentation for lists in the document renderers.
struct MarkdownListRows<Content: View>: View {
    let rows: [MarkdownBlockParser.ListRow]
    let font: Font
    let markerColor: Color
    @ViewBuilder var content: (MarkdownBlockParser.ListRow) -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    if let number = row.number {
                        Text("\(number).")
                            .font(font.weight(.semibold))
                            .foregroundStyle(markerColor)
                            .frame(minWidth: 18, alignment: .trailing)
                    }
                    if let checked = row.checked {
                        MarkdownTaskCheckbox(checked: checked)
                    } else if row.number == nil {
                        Circle().fill(markerColor).frame(width: 5, height: 5).offset(y: -2)
                    }
                    content(row)
                }
            }
        }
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

/// Keeps a readable column width as the chat narrows or Dynamic Type grows.
/// The viewport stays inside the text bubble even when the grid is wider.
struct MarkdownTable: View {
    let table: MarkdownBlockParser.Table
    var tint: Color
    var headerSurface: Color = ArcaTheme.ink.opacity(0.055)
    var rule: Color = ArcaTheme.line
    @ScaledMetric(relativeTo: .body) private var minimumColumnWidth = 100.0
    private let ruleWidth = 1.0

    private var minimumWidth: CGFloat { minimumColumnWidth * CGFloat(table.header.count) }

    var body: some View {
        ScrollView(.horizontal) {
            VStack(spacing: 0) {
                row(table.header, isHeader: true).background { headerSurface }
                ForEach(table.rows.indices, id: \.self) { index in
                    Rectangle().fill(rule).frame(height: ruleWidth).accessibilityHidden(true)
                    row(table.rows[index], isHeader: false)
                }
            }
            .containerRelativeFrame(.horizontal, alignment: .leading) { viewport, _ in
                max(viewport, minimumWidth)
            }
            .overlay {
                ColumnRules(count: table.header.count).stroke(rule, lineWidth: ruleWidth)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .overlay {
            RoundedRectangle(cornerRadius: 8).strokeBorder(rule, lineWidth: ruleWidth)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L("표", "Table"))
        .accessibilityIdentifier("markdown-table")
    }

    private func row(_ cells: [String], isHeader: Bool) -> some View {
        TableRowLayout(columns: table.header.count, minimumWidth: minimumWidth) {
            ForEach(cells.indices, id: \.self) { index in
                let source = cells[index]
                let alignment = table.alignments[index]
                let horizontal: HorizontalAlignment = alignment == .center ? .center : alignment == .trailing ? .trailing : .leading
                let text: TextAlignment = alignment == .center ? .center : alignment == .trailing ? .trailing : .leading
                let content = source.isEmpty ? AttributedString() : MarkdownInlineParser.parse(source)
                Text(MarkdownInlineText.styled(content, tint: tint))
                    .fontWeight(isHeader ? .semibold : nil)
                    .multilineTextAlignment(text)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .frame(maxWidth: .infinity, alignment: Alignment(horizontal: horizontal, vertical: .top))
                    .accessibilityAddTraits(isHeader ? .isHeader : [])
                    .accessibilityHidden(source.isEmpty)
            }
        }
        .accessibilityElement(children: .contain)
    }

    /// Equal-width columns stay aligned without creating views for omitted cells.
    private struct TableRowLayout: Layout {
        let columns: Int
        let minimumWidth: CGFloat

        func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
            let offeredWidth = proposal.width ?? minimumWidth
            let width = offeredWidth.isFinite ? max(offeredWidth, minimumWidth) : minimumWidth
            let cell = ProposedViewSize(width: width / CGFloat(columns), height: nil)
            let height = subviews.map { $0.sizeThatFits(cell).height }.max() ?? 0
            return CGSize(width: width, height: height)
        }

        func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
            let columnWidth = bounds.width / CGFloat(columns)
            let cell = ProposedViewSize(width: columnWidth, height: nil)
            for (index, view) in subviews.enumerated() {
                view.place(at: CGPoint(x: bounds.minX + CGFloat(index) * columnWidth, y: bounds.minY),
                           anchor: .topLeading, proposal: cell)
            }
        }
    }

    private struct ColumnRules: Shape {
        let count: Int

        func path(in rect: CGRect) -> Path {
            var path = Path()
            let width = rect.width / CGFloat(count)
            for index in 1..<count {
                let x = rect.minX + CGFloat(index) * width
                path.move(to: CGPoint(x: x, y: rect.minY))
                path.addLine(to: CGPoint(x: x, y: rect.maxY))
            }
            return path
        }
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
                    .foregroundStyle(ArcaTheme.dim)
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
                        #if os(macOS)
                        .contentShape(Rectangle())
                        #endif
                }
                .buttonStyle(.plain)
                #if os(macOS)
                .foregroundStyle(copied ? SettingsStatusColor.success : ArcaTheme.dim)
                .arcaInteractiveCursor()
                #else
                .foregroundStyle(ArcaTheme.dim)
                #endif
            }
            .padding(.horizontal, 10).padding(.vertical, 6)
            .background(ArcaTheme.surface)
            ScrollView(.horizontal, showsIndicators: false) {
                Text(code)
                    .foregroundStyle(ArcaTheme.ink)
                    .font(.system(.callout, design: .monospaced))
                    .textSelection(.enabled)
                    .padding(10)
            }
        }
        .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(ArcaTheme.line))
    }
}
