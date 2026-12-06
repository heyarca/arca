import type { ReactNode } from "react";
import { Icon } from "../Icon";
import type { Attachment, CardPayload, Reaction } from "../../data/connect";
import { useCopy } from "../../strings/connectCopy";
import { useLanguage } from "../../strings/language";

// The four things Arcas hand each other besides words, drawn as one tidy card: a gray frame with
// an icon header and a white inner panel. Cards only display what was
// put in them; they hold no buttons that act on the sender's behalf.

const GLYPH: Record<CardPayload["kind"], ReactNode> = {
  note: <Icon name="note" />,
  promise: <Icon name="check" />,
  skill: <Icon name="bolt" />,
  excerpt: <Icon name="chat" />,
};

/** "2026-12-05" as "Dec 5" / "12월 5일"; anything that is not a date comes back as written. */
export function shortDate(value: string, lang: "ko" | "en"): string {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return value;
  return new Intl.DateTimeFormat(lang === "ko" ? "ko-KR" : "en-US", { month: "short", day: "numeric", weekday: "short" })
    .format(new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3])));
}

export function ArcaCard({ card }: { card: CardPayload }) {
  const copy = useCopy();
  const { lang } = useLanguage();
  const title = { note: copy("sharedNote"), promise: copy("sharedPromise"), skill: copy("sharedSkill"), excerpt: copy("sharedExcerpt") }[card.kind];
  return (
    <div className="cm-card" data-kind={card.kind} role="group" aria-label={title}>
      <p className="cm-card-head"><span className="cm-card-glyph" aria-hidden="true">{GLYPH[card.kind]}</span>{title}</p>
      <div className="cm-card-body">
        {card.kind === "note" && <><p className="cm-card-title">{card.title}</p><p className="cm-card-text">{card.summary}</p></>}
        {card.kind === "promise" && <>
          <p className="cm-card-title">{copy(card.from === "me" ? "promiseMine" : "promiseTheirs", { what: card.what })}</p>
          <p className="cm-card-text">{card.due ? copy("promiseDueOn", { date: shortDate(card.due, lang) }) : copy("promiseNoDate")}</p></>}
        {card.kind === "skill" && <><p className="cm-card-title">{card.name}</p><p className="cm-card-text">{card.blurb}</p></>}
        {card.kind === "excerpt" && <><p className="cm-card-title">{card.title}</p>
          <ul className="cm-excerpt">{card.lines.map((line, index) => <li key={index} data-who={line.who}>{line.text}</li>)}</ul></>}
      </div>
    </div>
  );
}

export function AttachmentChip({ attachment }: { attachment: Attachment }) {
  return <div className="cm-file"><Icon name="note" /><span className="cm-file-name">{attachment.name}</span><span className="cm-file-size">{fileSize(attachment.sizeBytes)}</span></div>;
}

/** "482 KB", "1.4 MB": the same in both languages (compact number formats read "48.2만" in Korean). */
export function fileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** Small drawn glyphs for the four reactions (no emoji: they stay crisp and match the app's strokes). */
export function ReactionGlyph({ reaction }: { reaction: Reaction }) {
  switch (reaction) {
    case "heart": return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 20.5s-8.5-5-8.5-11A4.8 4.8 0 0 1 12 6.6a4.8 4.8 0 0 1 8.5 2.9c0 6-8.5 11-8.5 11Z" fill="currentColor" stroke="none" /></svg>;
    case "thumb": return <Icon name="thumbUp" />;
    case "spark": return <Icon name="sparkles" />;
    case "laugh": return <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9" /><path d="M8 10.2h.01M16 10.2h.01M7.5 14c1 2.6 8 2.6 9 0Z" /></svg>;
  }
}
