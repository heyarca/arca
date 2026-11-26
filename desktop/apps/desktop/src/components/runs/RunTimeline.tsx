import type { RunEvent } from "../../data/harness";
import type { DesktopData } from "../../data/contract";
import { dateAndTime } from "../../strings/format";
import type { Translate } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { errorKey, interpolate, runStateKey } from "./labels";
import { MarkdownContent } from "../MarkdownContent";

type Desktop = Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;

// The timeline shows messages, state changes, test results and errors; workflow
// steps drive the graph, and diff and approval events have their own sections.
type TimelineEvent = RunEvent & {
  kind: Extract<RunEvent["kind"], { type: "userMessage" | "agentMessage" | "stateChanged" | "testResult" | "error" }>;
};

function visible(event: RunEvent): event is TimelineEvent {
  const kind = event.kind.type;
  return kind === "userMessage" || kind === "agentMessage" || kind === "stateChanged" || kind === "testResult" || kind === "error";
}

export function RunTimeline({ events, desktop }: { events: RunEvent[]; desktop: Desktop }) {
  const { lang, t } = useLanguage();
  return (
    <ol className="thread-messages run-timeline" aria-label={t("activity")}>
      {events.filter(visible).map((event) => (
        <li key={event.sequence} className="timeline-item" data-kind={event.kind.type}
          data-role={event.kind.type === "userMessage" ? "user" : event.kind.type === "agentMessage" ? "agent" : undefined}>
          <TimelineBody event={event} desktop={desktop} lang={lang} t={t} />
        </li>
      ))}
    </ol>
  );
}

function TimelineBody({ event, desktop, lang, t }: { event: TimelineEvent; desktop: Desktop; lang: "ko" | "en"; t: Translate }) {
  const heading = (author: string) => (
    <div className="message-heading">
      <strong>{author}</strong>
      <time dateTime={event.at}>{dateAndTime(event.at, lang)}</time>
    </div>
  );
  switch (event.kind.type) {
    case "userMessage":
      return <>{heading(t("me"))}<MarkdownContent source={event.kind.text} variant="chat" data={desktop} /></>;
    case "agentMessage":
      return <>{heading(t("product"))}<MarkdownContent source={event.kind.text} variant="chat" data={desktop} /></>;
    case "stateChanged": {
      const change = `${t(runStateKey[event.kind.from])} → ${t(runStateKey[event.kind.to])}`;
      return <p className="timeline-note">{change}</p>;
    }
    case "testResult":
      return (
        <div className="timeline-note">
          <p>{interpolate(t("testResult"), { passed: String(event.kind.passed), failed: String(event.kind.failed) })}</p>
          <p className="muted">{event.kind.summary}</p>
        </div>
      );
    case "error":
      return <p className="timeline-note" role="alert">{t(errorKey(event.kind.code))}</p>;
  }
}
