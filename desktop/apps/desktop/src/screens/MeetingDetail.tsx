import { useState } from "react";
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
  const { summary, segments, omittedNoteSections } = meeting;
  const decisions = meeting.decisions ?? [];
  const actionItems = meeting.actionItems ?? [];
  const relative = relativeDay(summary.createdAt, new Date());
  const myNotes = meeting.enhancedMarkdown || meeting.roughMarkdown;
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
        <section id="arca-meeting-panel-notes" role="tabpanel" aria-labelledby="arca-meeting-tab-notes" className="paper">
          <h3>{t("meetingNotes")}</h3>
          {meeting.summaryMarkdown && <><h4>{t("summary")}</h4><MarkdownContent source={meeting.summaryMarkdown} variant="wiki" data={data} /></>}
          {myNotes && <><h4>{t(meeting.enhancedMarkdown ? "enhancedNotes" : "myNotes")}</h4><MarkdownContent source={myNotes} variant="wiki" data={data} /></>}
          {decisions.length > 0 && <>
            <h4>{t("decisions")}</h4>
            <ul>{decisions.map((decision, index) => <li key={index}><MarkdownContent source={decision} variant="wiki" data={data} /></li>)}</ul>
          </>}
          {actionItems.length > 0 && <>
            <h4>{t("actionItems")}</h4>
            <ul>{actionItems.map(({ text, assigneeName }, index) => <li key={index}>
              <MarkdownContent source={text} variant="wiki" data={data} />{assigneeName && <strong>{assigneeName}</strong>}
            </li>)}</ul>
          </>}
          {omittedNoteSections.map((section) => (
            <p key={section} role="status">{t(section === "decisions" ? "omittedDecisions" : "omittedActionItems")}</p>
          ))}
          {!meeting.summaryMarkdown && !myNotes && !decisions.length && !actionItems.length && !omittedNoteSections.length && <p>{t("noNotes")}</p>}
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
