import Foundation
import CoreText
import CoreGraphics
import ArcaVoiceCore

/// A meeting note as an A4 PDF, for people who forward notes as attachments.
///
/// Laid out from the plain rendering (`MeetingNoteFormat.plain`), so the PDF
/// says exactly what the copied text says: the title large, section lines
/// bold, everything else body text. CoreText only — no WebKit, same output on
/// macOS and iOS, and Korean lines wrap on the system font's rules.
public enum MeetingNotePDF {
    static let page = CGRect(x: 0, y: 0, width: 595, height: 842)   // A4 in points
    static let margin: CGFloat = 56

    public static func data(_ content: MeetingNoteMarkdown.Content, calendar: Calendar = .current) -> Data {
        let plain = MeetingNoteMarkdown.render(content, as: .plain, calendar: calendar)
        let sections = sectionTitles(content)
        let text = NSMutableAttributedString()
        for (index, line) in plain.components(separatedBy: "\n").enumerated() {
            let style: (CGFloat, Bool) = index == 0 ? (20, true) : (sections.contains(line) ? (13.5, true) : (11, false))
            let font = CTFontCreateUIFontForLanguage(style.1 ? .emphasizedSystem : .system, style.0, "ko" as CFString)
                ?? CTFontCreateWithName("Helvetica" as CFString, style.0, nil)
            let paragraph = paragraphStyle(spacingBefore: style.1 && index > 0 ? 8 : 0, lineHeight: style.0 * 1.45)
            text.append(NSAttributedString(string: line + "\n", attributes: [
                kCTFontAttributeName as NSAttributedString.Key: font,
                kCTParagraphStyleAttributeName as NSAttributedString.Key: paragraph,
            ]))
        }

        let out = NSMutableData()
        var box = page
        guard let consumer = CGDataConsumer(data: out as CFMutableData),
              let context = CGContext(consumer: consumer, mediaBox: &box, nil) else { return Data() }
        let framesetter = CTFramesetterCreateWithAttributedString(text)
        let frameRect = page.insetBy(dx: margin, dy: margin)
        var start = 0
        while start < text.length {
            context.beginPDFPage(nil)
            let path = CGPath(rect: frameRect, transform: nil)
            let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: start, length: 0), path, nil)
            CTFrameDraw(frame, context)
            let visible = CTFrameGetVisibleStringRange(frame)
            context.endPDFPage()
            guard visible.length > 0 else { break }
            start += visible.length
        }
        context.closePDF()
        return out as Data
    }

    /// Lines of the plain text that are section titles — drawn bold. Read off
    /// the markdown itself: a `#` heading, or a line that is wholly `**bold**`
    /// (how the summarizer writes topic headings), as plain text renders them.
    static func sectionTitles(_ content: MeetingNoteMarkdown.Content) -> Set<String> {
        var titles: Set<String> = []
        for raw in MeetingNoteMarkdown.clipboardNote(content).components(separatedBy: "\n") {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix("#") {
                titles.insert(MeetingNoteMarkdown.convert(line, slack: false))
            } else if line.count > 4, line.hasPrefix("**"), line.hasSuffix("**"),
                      !line.dropFirst(2).dropLast(2).contains("**") {
                titles.insert(String(line.dropFirst(2).dropLast(2)))
            }
        }
        return titles
    }

    private static func paragraphStyle(spacingBefore: CGFloat, lineHeight: CGFloat) -> CTParagraphStyle {
        var before = spacingBefore
        var height = lineHeight
        return withUnsafeBytes(of: &before) { b in
            withUnsafeBytes(of: &height) { h in
                let settings = [
                    CTParagraphStyleSetting(spec: .paragraphSpacingBefore, valueSize: MemoryLayout<CGFloat>.size, value: b.baseAddress!),
                    CTParagraphStyleSetting(spec: .minimumLineHeight, valueSize: MemoryLayout<CGFloat>.size, value: h.baseAddress!),
                ]
                return CTParagraphStyleCreate(settings, settings.count)
            }
        }
    }
}
