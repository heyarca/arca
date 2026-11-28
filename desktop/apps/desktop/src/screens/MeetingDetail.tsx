import { MarkdownContent } from "../components/MarkdownContent";
import type { DesktopData, Meeting, MeetingSegment } from "../data/contract";
import type { StringKey, Translate } from "../strings/catalog";
import { dateAndTime, duration, relativeDay, transcriptTime } from "../strings/format";
import { useLanguage } from "../strings/language";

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

export function MeetingDetail({ meeting, data }: { meeting: Meeting; data: DesktopData }) {
  const { lang, t } = useLanguage();
  const { summary, segments, omittedNoteSections } = meeting;
  const decisions = meeting.decisions ?? [];
  const actionItems = meeting.actionItems ?? [];
  const relative = relativeDay(summary.createdAt, new Date());
  const myNotes = meeting.enhancedMarkdown || meeting.roughMarkdown;

  return (
    <article className="meeting-detail">
      <header className="meeting-header">
        <div className="meeting-meta"><span className="source-label">{t(meetingSource(summary.sourceRaw))}</span>{summary.meetingApp && <span>{summary.meetingApp}</span>}</div>
        <h2>{summary.title}</h2>
        <div className="meeting-meta">
          {relative && <span>{t(relative)}</span>}
          <time dateTime={summary.createdAt}>{dateAndTime(summary.createdAt, lang)}</time>
          {summary.duration !== null && <span>{duration(summary.duration, lang)}</span>}
        </div>
      </header>
      <section className="paper">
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
      <section className="transcript">
        <h3>{t("transcript")}</h3>
        {segments.length === 0 ? <p className="muted">{t("noTranscript")}</p> : (
          <ol className="transcript-list">
            {segments.map((segment, index) => {
              const name = speakerLabel(segment, t);
              return (
                <li key={index} className="transcript-segment" data-speaker={speakerIndex(name)}>
                  <div><strong>{name}</strong>{segment.start !== null && <span>{transcriptTime(segment.start, lang)}</span>}</div>
                  <p>{segment.text}</p>
                </li>
              );
            })}
          </ol>
        )}
      </section>
    </article>
  );
}
