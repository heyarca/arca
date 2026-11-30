import { useState } from "react";
import type { ReactNode } from "react";
import { Icon } from "../components/Icon";
import { MarkdownContent } from "../components/MarkdownContent";
import type { DesktopData, Meeting, MeetingSegment } from "../data/contract";
import type { StringKey, Translate } from "../strings/catalog";
import { locale } from "../strings/catalog";
import { duration, relativeDay, transcriptTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import "../styles/swift-library.css";

export function meetingSource(source: string): StringKey {
  switch (source) {
    case "macMeeting": return "macMeeting";
    case "voiceMemo": return "voiceMemo";
    case "dayLog": return "dayLog";
    case "screenshot": return "screenshot";
    case "shared": return "shared";
    case "imported": return "imported";
    default: return "recordings";
  }
}

function speakerLabel(segment: MeetingSegment, t: Translate) {
  return segment.speakerName || segment.speakerKey || t(segment.channelRaw === "microphone" ? "me" : "other");
}

function speakerIndex(name: string) {
  return [...name].reduce((sum, character) => sum + (character.codePointAt(0) ?? 0), 0) % 8;
}

function glyph(children: ReactNode) {
  return (
    <svg aria-hidden="true" className="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">{children}</svg>
  );
}

// SessionDetailView.splitLead: the first paragraph is the summary lead and
// the remainder becomes the Discussion card.
function splitLead(markdown: string): { lead: string | null; rest: string } {
  const trimmed = markdown.trim();
  if (trimmed.length === 0) return { lead: null, rest: "" };
  const breakAt = trimmed.search(/\n[ \t]*\n/);
  if (breakAt === -1) {
    return /^[#>`|]/.test(trimmed) || /^[-+*]\s/.test(trimmed) || /^\d+\.\s/.test(trimmed)
      ? { lead: null, rest: trimmed } : { lead: trimmed, rest: "" };
  }
  const first = trimmed.slice(0, breakAt);
  const blocked = /^[#>`|]/.test(first) || /^[-+*]\s/.test(first) || /^\d+\.\s/.test(first)
    || /^ {4}/.test(first) || first.includes("```");
  if (blocked) return { lead: null, rest: trimmed };
  return { lead: first, rest: trimmed.slice(breakAt + 1).trim() };
}

function ChecklistGlyph() {
  return glyph(<>
    <path d="M8.5 6h12M8.5 12h12M8.5 18h12" />
    <rect x="3" y="4.5" width="3.4" height="3" rx="1" /><rect x="3" y="10.5" width="3.4" height="3" rx="1" />
    <rect x="3" y="16.5" width="3.4" height="3" rx="1" />
  </>);
}
function CheckSquareGlyph() {
  return glyph(<><rect x="4" y="4" width="16" height="16" rx="3.5" /><path d="m8.5 12 2.6 2.6 4.9-5.4" /></>);
}
function AlignLeftGlyph() {
  return glyph(<path d="M4 6h16M4 10h10M4 14h16M4 18h10" />);
}
function SparklesGlyph() {
  return glyph(<>
    <path d="m10 3.5 1.6 3.9 3.9 1.6-3.9 1.6L10 14.5 8.4 10.6 4.5 9l3.9-1.6z" />
    <path d="m17.5 14.5.8 2 2 .8-2 .8-.8 2-.8-2-2-.8 2-.8z" />
  </>);
}
function SquarePencilGlyph() {
  return glyph(<><rect x="4" y="4" width="16" height="16" rx="3.5" /><path d="m9.2 14.8 5.8-5.8 1.4 1.4-5.8 5.8H9.2z" /></>);
}

function DocOnDocGlyph() {
  return glyph(<>
    <rect x="8" y="3" width="12" height="14" rx="2.5" />
    <path d="M16 21H6.5A2.5 2.5 0 0 1 4 18.5V7" />
  </>);
}

// MacMarkdownCopyButton: 12/16 semibold Copy → Copied for 1.4 s.
function CopyButton({ subject, markdown, copied, onCopy }: {
  subject: string; markdown: string; copied: string | null; onCopy: (subject: string, markdown: string) => void;
}) {
  const { t } = useLanguage();
  const isCopied = copied === markdown;
  return (
    <button type="button" className={isCopied ? "swiftLib-copy copied" : "swiftLib-copy"}
      aria-label={t("libraryUiCopySubject").replace("{subject}", subject)} onClick={() => onCopy(subject, markdown)}>
      {isCopied ? <Icon name="check" /> : <DocOnDocGlyph />}{isCopied ? t("copied") : t("copyCode")}
    </button>
  );
}

function WaveformGlyph() {
  return (
    <svg aria-hidden="true" className="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">
      <path d="M3 10v4M7 7v10M11 4v16M15 7v10M19 10v4" />
      <path d="m3 21 18-18" />
    </svg>
  );
}

// SessionDetailView.macBody: wrapping title, a date/source/participants line,
// then the reading tabs over the paper notes and the transcript card.
export function MeetingDetail({ meeting, data }: { meeting: Meeting; data: DesktopData }) {
  const { lang, t } = useLanguage();
  const [tab, setTab] = useState<"notes" | "transcript">("notes");
  const [copied, setCopied] = useState<string | null>(null);
  const [copyFailed, setCopyFailed] = useState(false);
  const { summary, segments, omittedNoteSections } = meeting;
  const decisions = meeting.decisions ?? [];
  const actionItems = meeting.actionItems ?? [];
  const relative = relativeDay(summary.createdAt, new Date());
  const myNotes = meeting.enhancedMarkdown || meeting.roughMarkdown;
  const { lead: summaryLead, rest: discussion } = splitLead(meeting.summaryMarkdown ?? "");
  const speakerNames = [...new Set(segments.map((segment) => speakerLabel(segment, t)))];
  const date = relative === null
    ? new Intl.DateTimeFormat(locale[lang], { year: "numeric", month: "short", day: "numeric" })
      .format(new Date(summary.createdAt))
    : t(relative);
  const time = new Intl.DateTimeFormat(locale[lang], { hour: "numeric", minute: "2-digit" })
    .format(new Date(summary.createdAt));
  const dateLine = [
    [`${date} ${time}`, summary.duration !== null && summary.duration > 0 ? duration(summary.duration, lang) : null]
      .filter((part): part is string => part !== null).join(" · "),
    summary.meetingApp || t(meetingSource(summary.sourceRaw)),
    speakerNames.join(", "),
  ].filter((part) => part.length > 0).join(" · ");
  // SessionClipboardText: the transcript is what gets copied before a
  // summary exists, and card copies take the card's stored markdown.
  const transcriptText = (() => {
    const turns = [...segments]
      .filter((segment) => segment.text.trim().length > 0)
      .sort((a, b) => (a.start ?? 0) - (b.start ?? 0));
    if (turns.length === 0) return "";
    const lines = [`# ${summary.title}`, ""];
    for (const turn of turns) {
      lines.push(`**${speakerLabel(turn, t)}**: ${turn.text}`);
    }
    return lines.join("\n");
  })();

  async function copy(subject: string, markdown: string) {
    setCopyFailed(false);
    try {
      await data.copyMarkdownCode(markdown);
      setCopied(subject);
      window.setTimeout(() => setCopied((current) => current === subject ? null : current), 1400);
    } catch {
      setCopied(null);
      setCopyFailed(true);
    }
  }

  return (
    <div className="swiftLib-noteInner">
      <div className="swiftLib-noteHeading">
        <h2 className="swiftLib-noteTitle">{summary.title}</h2>
        <p className="swiftLib-noteDate">{dateLine}</p>
      </div>
      <div className="swiftLib-tabs swiftLib-glass" role="tablist">
        <button type="button" role="tab" id="arca-meeting-tab-notes" aria-selected={tab === "notes"}
          aria-controls="arca-meeting-panel-notes" className="swiftLib-segment"
          onClick={() => setTab("notes")}>{t("libraryUiNotes")}</button>
        <button type="button" role="tab" id="arca-meeting-tab-transcript" aria-selected={tab === "transcript"}
          aria-controls="arca-meeting-panel-transcript" className="swiftLib-segment"
          onClick={() => setTab("transcript")}>{t("transcript")}</button>
      </div>
      {tab === "notes" ? (
        <section id="arca-meeting-panel-notes" role="tabpanel" aria-labelledby="arca-meeting-tab-notes" className="swiftLib-notesPanel">
          <div className="swiftLib-noteColumns">
            <div className="swiftLib-noteColumn">
              {summaryLead && (
                <section className="swiftLib-card">
                  <h3 className="swiftLib-cardHeading"><Icon name="note" />{t("summary")}</h3>
                  <div className="swiftLib-cardMarkdown"><MarkdownContent source={summaryLead} variant="chat" data={data} /></div>
                </section>
              )}
              {decisions.length > 0 && (
                <section className="swiftLib-card">
                  <div className="swiftLib-cardTitleStack">
                    <h3 className="swiftLib-cardHeading"><ChecklistGlyph />{t("decisions")}</h3>
                    <p className="swiftLib-cardCount">
                      {t(decisions.length === 1 ? "libraryUiDecisionCountOne" : "libraryUiDecisionCount")
                        .replace("{count}", String(decisions.length))}
                    </p>
                  </div>
                  <div className="swiftLib-infoFields">
                    {decisions.map((decision, index) => (
                      <div key={index} className="swiftLib-infoField">
                        <span className="swiftLib-infoLabel">{t("libraryUiDecisionLabel").replace("{count}", String(index + 1))}</span>
                        <div className="swiftLib-infoValue"><MarkdownContent source={decision} variant="chat" data={data} /></div>
                      </div>
                    ))}
                  </div>
                  <button type="button" className="swiftLib-readTranscript" onClick={() => setTab("transcript")}>
                    {t("libraryUiReadTranscript")}
                  </button>
                </section>
              )}
            </div>
            <div className="swiftLib-noteColumn">
              {actionItems.length > 0 && (
                <section className="swiftLib-card">
                  <div className="swiftLib-cardHeadingRow">
                    <h3 className="swiftLib-cardHeading"><CheckSquareGlyph />{t("libraryUiActionItems")}</h3>
                    <span className="swiftLib-cardCount">{actionItems.length}</span>
                  </div>
                  <ul className="swiftLib-actionItems">
                    {actionItems.map((item, index) => {
                      const assignee = item.assigneeName ?? t("libraryUiOwnerToConfirm");
                      return (
                        <li key={index} className="swiftLib-actionItem">
                          <div className="swiftLib-actionItemHead">
                            <span className="swiftLib-avatar" data-speaker={speakerIndex(assignee)} aria-hidden="true">
                              {[...assignee][0]?.toUpperCase()}
                            </span>
                            <div className="swiftLib-actionItemText"><MarkdownContent source={item.text} variant="chat" data={data} /></div>
                            {item.todoTaskUID && <span className="swiftLib-actionItemState">{t("libraryUiInActions")}</span>}
                          </div>
                          <p className="swiftLib-actionItemMeta">{[assignee, item.dueText ?? null]
                            .filter((part): part is string => part !== null).join(" · ")}</p>
                        </li>
                      );
                    })}
                  </ul>
                </section>
              )}
            </div>
          </div>
          {discussion && (
            <section className="swiftLib-card">
              <div className="swiftLib-noteCardHead">
                <h3 className="swiftLib-cardHeading"><AlignLeftGlyph />{t("libraryUiDiscussion")}</h3>
                <CopyButton subject={t("libraryUiDiscussion")} markdown={discussion} copied={copied} onCopy={copy} />
              </div>
              <div className="swiftLib-cardDocument"><MarkdownContent source={discussion} variant="chat" data={data} /></div>
            </section>
          )}
          {myNotes && (
            <section className="swiftLib-card">
              <div className="swiftLib-noteCardHead">
                <h3 className="swiftLib-cardHeading">
                  {meeting.enhancedMarkdown ? <SparklesGlyph /> : <SquarePencilGlyph />}
                  {t(meeting.enhancedMarkdown ? "enhancedNotes" : "myNotes")}
                </h3>
                <CopyButton subject={t(meeting.enhancedMarkdown ? "enhancedNotes" : "myNotes")}
                  markdown={myNotes} copied={copied} onCopy={copy} />
              </div>
              <div className="swiftLib-cardDocument"><MarkdownContent source={myNotes} variant="chat" data={data} /></div>
            </section>
          )}
          {omittedNoteSections.map((section) => (
            <p key={section} role="status" className="swiftLib-omitted">
              {t(section === "decisions" ? "omittedDecisions" : "omittedActionItems")}
            </p>
          ))}
          {!meeting.summaryMarkdown && !myNotes && !decisions.length && !actionItems.length && !omittedNoteSections.length && (
            <section className="swiftLib-card"><p className="swiftLib-cardText">{t("noNotes")}</p></section>
          )}
          {copyFailed && <p role="alert" className="swiftLib-omitted">{t("copyError")}</p>}
        </section>
      ) : (
        <section id="arca-meeting-panel-transcript" role="tabpanel" aria-labelledby="arca-meeting-tab-transcript" className="swiftLib-transcript">
          {segments.length === 0 ? (
            <div className="swiftLib-transcriptMissing">
              <WaveformGlyph />
              <p className="swiftLib-transcriptMissingTitle">{t("noTranscript")}</p>
            </div>
          ) : (
            <>
              <div className="swiftLib-transcriptHead">
                <h3 className="swiftLib-transcriptTitle"><Icon name="note" />{t("transcript")}</h3>
                <CopyButton subject={t("transcript")} markdown={transcriptText} copied={copied} onCopy={copy} />
                <span className="swiftLib-transcriptCount">
                  {t(speakerNames.length === 1 ? "libraryUiSpeakerCountOne" : "libraryUiSpeakerCount")
                    .replace("{count}", String(speakerNames.length))}
                </span>
              </div>
              <ol className="swiftLib-transcriptList">
              {segments.map((segment, index) => {
                const name = speakerLabel(segment, t);
                return (
                  <li key={index} className="swiftLib-segment">
                    <div className="swiftLib-segmentHead">
                      <span className="swiftLib-avatar" data-speaker={speakerIndex(name)} aria-hidden="true">
                        {[...name][0]?.toUpperCase()}
                      </span>
                      <span className="swiftLib-segmentName">{name}</span>
                      {segment.start !== null && <span className="swiftLib-segmentTime">{transcriptTime(segment.start, lang)}</span>}
                      {!segment.isFinal && <span className="swiftLib-livePill">{t("libraryUiLive")}</span>}
                    </div>
                    <p>{segment.text}</p>
                  </li>
                );
              })}
              </ol>
            </>
          )}
        </section>
      )}
    </div>
  );
}
