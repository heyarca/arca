import ArcaVoiceCore
import CoreGraphics
import CoreText
import Foundation
import NaturalLanguage
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The A4 meeting note shared by the native iPhone and Mac apps.
public enum MeetingNotePDF {
    private static let page = CGRect(x: 0, y: 0, width: 595.28, height: 841.89)
    private static let margin: CGFloat = 56
    private static let ink = CGColor(red: 0.09, green: 0.08, blue: 0.10, alpha: 1)
    private static let muted = CGColor(red: 0.37, green: 0.34, blue: 0.39, alpha: 1)
    private static let rule = CGColor(red: 0.90, green: 0.87, blue: 0.85, alpha: 1)

    public static func data(_ content: MeetingNoteMarkdown.Content, calendar: Calendar = .current) -> Data {
        let actions = content.actionItemDetails.flatMap { $0.isEmpty ? nil : $0 }?.map {
            [$0.text, $0.assigneeName, $0.due != nil || $0.dueText != nil ? $0.dueDisplay : nil]
                .compactMap { $0 }.joined(separator: " · ")
        } ?? content.actionItems
        return document(title: content.title,
                        date: MeetingNoteMarkdown.dayTimeString(from: content.date, calendar: calendar),
                        duration: content.durationSeconds, participants: [], summary: content.summary,
                        decisions: content.decisions, actions: actions)
    }

    public static func data(_ note: SharedMeetingNote) -> Data {
        data(note, includeTranscript: true)
    }

    static func data(_ note: SharedMeetingNote, includeTranscript: Bool) -> Data {
        let actions = note.actions.map {
            [$0.text, $0.assignee, $0.due].compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { !$0.isEmpty }.joined(separator: " · ")
        }
        let workspace = note.workspaceName?.trimmingCharacters(in: .whitespacesAndNewlines)
        let brand = ["체리엑스엑스", "cheriexx", "chériexx"].contains(workspace?.lowercased() ?? "")
            ? "chériexx" : workspace
        return document(title: note.title, date: "\(note.date) \(note.time)", duration: note.durationSeconds,
                        participants: note.participants, summary: note.summary.joined(separator: "\n"),
                        decisions: note.decisions, actions: actions, workspace: brand,
                        transcript: includeTranscript ? note.transcript : [])
    }

    private static func document(title: String, date: String, duration: TimeInterval?, participants: [String],
                                 summary: String, decisions: [String], actions: [String], workspace: String? = nil,
                                 transcript: [SharedMeetingNote.Turn] = []) -> Data {
        let text = NSMutableAttributedString()
        if let workspace, !workspace.isEmpty {
            append(workspace, to: text, size: 10, bold: true, color: muted)
        }
        append(title, to: text, size: 22, bold: true, after: 4)
        var metadata = date
        if let duration, duration.isFinite, duration > 0, duration < Double(Int.max) {
            metadata += " · " + (duration >= 60
                ? MeetingNoteMarkdown.durationLabel(minutes: Int(duration / 60))
                : L("\(Int(duration))초", "\(Int(duration))s"))
        }
        append(metadata, to: text, size: 10, color: muted, after: 3)
        let names = participants.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        if !names.isEmpty {
            append(L("참석자: ", "Attendees: ") + names.joined(separator: ", "), to: text, size: 10, color: muted)
        }
        appendHeading(L("요약", "Summary"), to: text)
        appendSummary(summary, to: text)
        appendList(decisions, title: L("결정사항", "Decisions"), to: text)
        appendList(actions, title: L("할 일", "Action items"), to: text)

        let appendix = NSMutableAttributedString()
        if !transcript.isEmpty {
            append(L("전사 부록", "Transcript appendix"), to: appendix, size: 20, bold: true, after: 12)
            for turn in transcript {
                append("\(MeetingNoteMarkdown.clock(turn.start))  \(turn.speaker)", to: appendix, size: 10, bold: true)
                append(turn.text, to: appendix, after: 7, markdown: false)
            }
        }

        let out = NSMutableData()
        var box = page
        guard let consumer = CGDataConsumer(data: out as CFMutableData),
              let context = CGContext(consumer: consumer, mediaBox: &box, nil) else { return Data() }
        let frameRect = CGRect(x: margin, y: 64, width: page.width - 2 * margin, height: page.height - 132)
        let path = CGPath(rect: frameRect, transform: nil)
        var pageNumber = 0
        for part in [text, appendix] where part.length > 0 {
            let framesetter = CTFramesetterCreateWithAttributedString(part)
            var start = 0
            while start < part.length {
                let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: start, length: 0), path, nil)
                let visible = CTFrameGetVisibleStringRange(frame)
                guard visible.length > 0 else { break }
                pageNumber += 1
                context.beginPDFPage(nil)
                context.setFillColor(gray: 1, alpha: 1)
                context.fill(page)
                drawChrome(context, pageNumber: pageNumber)
                context.textMatrix = .identity
                CTFrameDraw(frame, context)
                context.endPDFPage()
                start += visible.length
            }
        }
        context.closePDF()
        return out as Data
    }

    private static func appendHeading(_ value: String, to text: NSMutableAttributedString) {
        append(value, to: text, size: 14, bold: true, before: 11, after: 5)
    }

    private static func appendList(_ items: [String], title: String, to text: NSMutableAttributedString) {
        let items = items.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        guard !items.isEmpty else { return }
        appendHeading(title, to: text)
        for item in items {
            append(item, to: text, after: 4, bullet: true)
        }
    }

    private static func appendSummary(_ source: String, to text: NSMutableAttributedString) {
        for rawLine in source.components(separatedBy: .newlines) {
            let line = rawLine.trimmingCharacters(in: .whitespaces)
            guard !line.isEmpty else { continue }
            if let heading = line.range(of: #"^#{1,6}\s+"#, options: .regularExpression) {
                appendHeading(String(line[heading.upperBound...]), to: text)
            } else if line.hasPrefix("**"), line.hasSuffix("**"), line.count > 4,
                      !line.dropFirst(2).dropLast(2).contains("**") {
                appendHeading(String(line.dropFirst(2).dropLast(2)), to: text)
            } else if let marker = line.range(of: #"^[-*+•]\s+(?:\[[ xX]\]\s+)?"#, options: .regularExpression) {
                append(String(line[marker.upperBound...]), to: text, after: 4, bullet: true)
            } else {
                for paragraph in paragraphs(line) { append(paragraph, to: text, after: 7) }
            }
        }
    }

    private static func paragraphs(_ line: String) -> [String] {
        guard line.count > 360 else { return [line] }
        let tokenizer = NLTokenizer(unit: .sentence)
        tokenizer.string = line
        var result: [String] = []
        var start = line.startIndex
        tokenizer.enumerateTokens(in: line.startIndex..<line.endIndex) { range, _ in
            if line.distance(from: start, to: range.upperBound) >= 240 {
                result.append(String(line[start..<range.upperBound]).trimmingCharacters(in: .whitespaces))
                start = range.upperBound
            }
            return true
        }
        let tail = line[start...].trimmingCharacters(in: .whitespaces)
        if !tail.isEmpty { result.append(tail) }
        return result
    }

    private static func append(_ value: String, to text: NSMutableAttributedString,
                               size: CGFloat = 11, bold: Bool = false, color: CGColor = ink,
                               before: CGFloat = 0, after: CGFloat = 0, bullet: Bool = false,
                               markdown: Bool = true) {
        let paragraph = NSMutableParagraphStyle()
        paragraph.paragraphSpacingBefore = before
        paragraph.paragraphSpacing = after
        paragraph.minimumLineHeight = size * 1.5
        if bullet {
            paragraph.firstLineHeadIndent = 3
            paragraph.headIndent = 17
            paragraph.tabStops = [NSTextTab(textAlignment: .left, location: 17)]
        }
        let attributes: [NSAttributedString.Key: Any] = [
            .paragraphStyle: paragraph,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
        ]
        func run(_ value: String, bold: Bool) {
            var style = attributes
            style[NSAttributedString.Key(kCTFontAttributeName as String)] = font(size, bold: bold)
            text.append(NSAttributedString(string: value, attributes: style))
        }
        if bullet { run("•\t", bold: false) }
        if markdown, let inline = try? AttributedString(markdown: value,
            options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)) {
            for span in inline.runs {
                run(String(inline[span.range].characters), bold: bold || span.inlinePresentationIntent?.contains(.stronglyEmphasized) == true)
            }
        } else {
            run(value, bold: bold)
        }
        run("\n", bold: bold)
    }

    private static let bundledFonts: Set<String> = {
        let resources = [("PretendardToday-Regular", "ttf"), ("PretendardToday-Medium", "ttf"),
                         ("Pretendard-Regular", "otf"), ("Pretendard-SemiBold", "otf")]
        return Set(resources.compactMap { name, ext in
            guard let url = Bundle.main.url(forResource: name, withExtension: ext),
                  let descriptors = CTFontManagerCreateFontDescriptorsFromURL(url as CFURL) as? [CTFontDescriptor],
                  let descriptor = descriptors.first,
                  let postScriptName = CTFontDescriptorCopyAttribute(descriptor, kCTFontNameAttribute) as? String else { return nil }
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
            return postScriptName
        })
    }()

    private static func font(_ size: CGFloat, bold: Bool) -> CTFont {
        let names = bold ? ["Pretendard-SemiBold", "PretendardToday-Medium"]
                         : ["Pretendard-Regular", "PretendardToday-Regular"]
        if let name = names.first(where: bundledFonts.contains) {
            return CTFontCreateWithName(name as CFString, size, nil)
        }
        return CTFontCreateUIFontForLanguage(bold ? .emphasizedSystem : .system, size, "ko" as CFString)
            ?? CTFontCreateWithName("Helvetica" as CFString, size, nil)
    }

    private static func drawChrome(_ context: CGContext, pageNumber: Int) {
        func draw(_ value: String, x: CGFloat, y: CGFloat, bold: Bool, rightAligned: Bool = false) {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: value, attributes: [
                NSAttributedString.Key(kCTFontAttributeName as String): font(9, bold: bold),
                NSAttributedString.Key(kCTForegroundColorAttributeName as String): muted,
            ]))
            context.textMatrix = .identity
            context.textPosition = CGPoint(x: x - (rightAligned ? CTLineGetTypographicBounds(line, nil, nil, nil) : 0), y: y)
            CTLineDraw(line, context)
        }
        draw("Arca", x: margin, y: page.height - 42, bold: true)
        draw(String(pageNumber), x: page.width - margin, y: 35, bold: false, rightAligned: true)
        context.setStrokeColor(rule)
        context.setLineWidth(0.5)
        for y in [page.height - 51, 48] {
            context.move(to: CGPoint(x: margin, y: y))
            context.addLine(to: CGPoint(x: page.width - margin, y: y))
        }
        context.strokePath()
    }
}
