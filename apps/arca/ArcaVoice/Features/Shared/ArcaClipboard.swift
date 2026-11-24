import SwiftUI
import ArcaVoiceKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Copy to the clipboard, on either platform.
///
/// The app had no pasteboard code at all, which meant the one thing a user most
/// obviously wants to do with a finished meeting note — paste it into Slack, an
/// email, a doc — was the one thing it couldn't do.
enum ArcaClipboard {
    /// Returns false when there was nothing to copy, so buttons can say so
    /// instead of flashing a "Copied" that copied nothing.
    @discardableResult
    static func copy(_ text: String) -> Bool {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #else
        UIPasteboard.general.string = text
        #endif
        return true
    }
}

/// A copy button that confirms itself.
///
/// Copying is invisible by nature: the clipboard gives no feedback, so without a
/// state change the user cannot tell whether the tap registered and taps again.
/// The label flips to "복사했어요" for a beat, which is the whole reason this is a
/// view rather than a one-line call.
struct CopyButton: View {
    let text: () -> String
    var title: String = L("복사하기", "Copy")
    var doneTitle: String = L("복사했어요", "Copied")
    var emptyTitle: String = L("복사할 내용이 없어요", "Nothing to copy")
    var symbolName: String = "doc.on.doc"
    var compact = false

    @State private var justCopied = false
    @State private var wasEmpty = false

    private var label: String { wasEmpty ? emptyTitle : (justCopied ? doneTitle : title) }
    private var symbol: String { wasEmpty ? "xmark.circle" : (justCopied ? "checkmark" : symbolName) }

    var body: some View {
        Button {
            let copied = ArcaClipboard.copy(text())
            #if os(iOS)
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            #endif
            withAnimation(.spring(duration: 0.25)) { justCopied = copied; wasEmpty = !copied }
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(1.6))
                withAnimation(.easeOut(duration: 0.2)) { justCopied = false; wasEmpty = false }
            }
        } label: {
            // Two branches rather than a ternary on `labelStyle`: the icon-only and
            // title-and-icon styles are different types and can't share one.
            Group {
                if compact {
                    Label(label, systemImage: symbol).labelStyle(.iconOnly)
                } else {
                    Label(label, systemImage: symbol).labelStyle(.titleAndIcon)
                }
            }
            .font(compact ? .caption : .callout.weight(.semibold))
            .foregroundStyle(wasEmpty ? Color.orange : (justCopied ? Color.green : ArcaTheme.ember))
            .contentTransition(.symbolEffect(.replace))
        }
        .buttonStyle(.arcaPress)
        .help(L("회의록을 마크다운으로 복사해요", "Copy the note as markdown"))
        .accessibilityLabel(justCopied ? doneTitle : title)
    }
}

#if os(macOS)
/// A small "Copy" control for a card header on the Mac. It copies the Markdown
/// source as written and confirms itself like `CopyButton`.
struct MacMarkdownCopyButton: View {
    let markdown: String
    /// What is copied, for VoiceOver: a page can show several of these.
    let subject: String
    @State private var copied = false

    var body: some View {
        Button {
            guard ArcaClipboard.copy(markdown) else { return }
            withAnimation { copied = true }
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(1.4))
                withAnimation { copied = false }
            }
        } label: {
            Label(copied ? L("복사했어요", "Copied") : L("복사", "Copy"),
                  systemImage: copied ? "checkmark" : "doc.on.doc")
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .labelStyle(.titleAndIcon)
                .padding(.horizontal, 6).padding(.vertical, 4)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(copied ? SettingsStatusColor.success : ArcaTheme.dim)
        // The hand cursor covers the whole clickable area, then the label is pulled back to the card's edge.
        .arcaInteractiveCursor()
        .padding(.horizontal, -6).padding(.vertical, -4)
        .help(L("마크다운 그대로 복사해요", "Copy as Markdown"))
        .accessibilityLabel(copied ? L("복사했어요", "Copied") : L("\(subject) 복사", "Copy \(subject)"))
    }
}
#endif

/// Builds the copyable markdown for a session. Shared by every copy affordance so
/// the clipboard, the vault and the daily digest can't drift apart.
enum SessionClipboardText {
    static func markdown(for session: RecordingSession) -> String {
        text(for: session, as: .markdown)
    }

    /// The note in the shape of where it's going: markdown (Notion, Obsidian),
    /// Slack mrkdwn, or plain text with no symbols (mail, messengers, PDF).
    static func text(for session: RecordingSession, as format: MeetingNoteFormat) -> String {
        guard let note = session.note,
              let summary = note.summaryMarkdown?.trimmingCharacters(in: .whitespacesAndNewlines),
              !summary.isEmpty else {
            // No summary yet — fall back to the transcript, which is still the
            // thing the user has and might want to paste.
            return transcript(for: session)
        }
        var content = MeetingNoteMarkdown.Content(
            title: session.title,
            date: session.createdAt,
            summary: summary,
            decisions: MeetingNoteMarkdown.decodeDecisions(from: note.decisionsJSON),
            actionItems: MeetingNoteMarkdown.decodeActionItems(from: note.actionItemsJSON),
            durationSeconds: session.duration)
        // Shared notes are read by the people the to-dos went to: group them by person.
        content.actionItemDetails = MeetingNoteMarkdown.decodeActionItemDetails(from: note.actionItemsJSON)
        return MeetingNoteMarkdown.render(content, as: format)
    }

    /// The notes as an A4 PDF in a temporary file, for the share sheet. Nil
    /// until the session has a summary.
    static func pdf(for session: RecordingSession) -> URL? {
        guard let note = session.note,
              let summary = note.summaryMarkdown?.trimmingCharacters(in: .whitespacesAndNewlines),
              !summary.isEmpty else { return nil }
        var content = MeetingNoteMarkdown.Content(
            title: session.title, date: session.createdAt, summary: summary,
            decisions: MeetingNoteMarkdown.decodeDecisions(from: note.decisionsJSON),
            actionItems: MeetingNoteMarkdown.decodeActionItems(from: note.actionItemsJSON),
            durationSeconds: session.duration)
        content.actionItemDetails = MeetingNoteMarkdown.decodeActionItemDetails(from: note.actionItemsJSON)
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(session.transcriptFileStem) 회의록.pdf")
        do {
            try MeetingNotePDF.data(content).write(to: url, options: .atomic)
            return url
        } catch {
            return nil
        }
    }

    static func transcript(for session: RecordingSession) -> String {
        let turns = session.segments
            .filter { !$0.text.trimmingCharacters(in: .whitespaces).isEmpty }
            .sorted { $0.start < $1.start }
        // Nothing transcribed yet → nothing to paste. A bare title on the
        // clipboard just looked like the copy had failed.
        guard !turns.isEmpty else { return "" }
        var lines = ["# \(session.title)", ""]
        for turn in turns {
            let speaker = turn.speakerKey ?? (turn.channelRaw == "microphone" ? L("나", "Me") : L("상대", "Other"))
            lines.append("**\(speaker)**: \(turn.text)")
        }
        return lines.joined(separator: "\n")
    }
}
