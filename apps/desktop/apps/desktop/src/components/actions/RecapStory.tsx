import { useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import type { RecapDoc } from "../../data/actionsApi";
import { fallbackKey, fillCount } from "../../data/recaps";
import { useCountUp, useReducedMotion } from "../../data/motion";
import { reactionName, type ReactionId } from "../../data/reaction";
import { useLanguage } from "../../strings/language";
import { ArcaPet } from "../ArcaPet";
import { ArcaReaction } from "../ArcaReaction";
import { Icon } from "../Icon";
import { rangeText } from "./InsightsPane";
import { copyRecapImage, recapImage } from "./shareImage";
import "../../styles/recap.css";

export type CardId = "intro" | "numbers" | "people" | "project" | "kept" | "quote" | "line" | "end";
/** The cards a recap has: only those with something real to say, 5 to 7 of them, the last being the share card. */
export function recapCards(doc: RecapDoc): CardId[] {
  const cards: CardId[] = ["intro", "numbers"];
  if (doc.people.length > 0) cards.push("people");
  if (doc.project) cards.push("project");
  cards.push("kept");
  if (doc.quote) cards.push("quote");
  cards.push("line", "end");
  return cards;
}
const CARD_MS = 6500;

function reactionFor(doc: RecapDoc): ReactionId {
  if (doc.stats.kept >= 3) return "fire";
  if (doc.stats.kept > 0) return "heart";
  if (doc.stats.meetings >= 3) return "bolt";
  return "wave";
}

export function RecapStory({ doc, onClose }: { doc: RecapDoc; onClose: () => void }) {
  const { lang, t } = useLanguage();
  const reduced = useReducedMotion();
  const cards = recapCards(doc);
  const [at, setAt] = useState(0);
  const [paused, setPaused] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const last = at === cards.length - 1;
  const card = cards[at]!;
  const go = useCallback((step: number) => setAt((n) => Math.min(cards.length - 1, Math.max(0, n + step))), [cards.length]);

  useEffect(() => { root.current?.focus(); }, []);
  // Autoplay only with motion allowed; it stops on the last card and while paused or hovered.
  useEffect(() => {
    if (reduced || paused || last) return;
    const timer = setTimeout(() => go(1), CARD_MS);
    return () => clearTimeout(timer);
  }, [at, reduced, paused, last, go]);
  useEffect(() => { if (!toast) return; const timer = setTimeout(() => setToast(null), 2200); return () => clearTimeout(timer); }, [toast]);

  const key = (event: ReactKeyboardEvent) => {
    if (event.key === "ArrowRight" || event.key === "ArrowDown" || event.key === "PageDown") { event.preventDefault(); go(1); }
    else if (event.key === "ArrowLeft" || event.key === "ArrowUp" || event.key === "PageUp") { event.preventDefault(); go(-1); }
    else if (event.key === " ") { event.preventDefault(); setPaused((p) => !p); }
    else if (event.key === "Escape") { event.preventDefault(); onClose(); }
  };

  const title = t(doc.kind === "day" ? "recapTitleDay" : doc.kind === "week" ? "recapTitleWeek" : "recapTitleMonth").replace("{range}", rangeText(doc, lang));
  const line = doc.line ?? fillCount(t(fallbackKey(doc)), doc);
  const reaction = reactionFor(doc);
  const s = doc.stats;
  const share = async () => {
    const person = doc.people[0] ? `${t("recapTopPeople")} · ${doc.people[0].name}` : null;
    const project = doc.project ? `${t("recapTopProject")} · ${doc.project.name}` : null;
    const blob = await recapImage(doc, { title, line, footer: t("recapShareFooter"), person, project, numbers: [
      { value: String(s.meetings), label: t("recapMeetings") }, { value: String(s.chats), label: t("recapChats") }, { value: String(s.kept), label: t("recapKept") }] });
    setToast(blob && await copyRecapImage(blob) ? t("recapShared") : t("recapShareFailed"));
  };

  return (
    <div ref={root} className="recap-story" role="dialog" aria-modal="true" aria-label={`${t("recapStory")}: ${title}`} tabIndex={-1} data-card={card}
      data-kind={doc.kind} onKeyDown={key} onMouseEnter={() => setPaused(true)} onMouseLeave={() => setPaused(false)}>
      <div className="recap-bars" aria-hidden="true">{cards.map((id, i) => <span key={id} className="recap-bar" data-state={i < at ? "done" : i === at ? "now" : "next"}
        data-playing={i === at && !reduced && !paused && !last || undefined}><span /></span>)}</div>
      <button type="button" className="recap-close" aria-label={t("recapClose")} onClick={onClose}><Icon name="close" /></button>
      <button type="button" className="recap-tap recap-tap--back" aria-label={t("recapPrevious")} tabIndex={-1} disabled={at === 0} onClick={() => go(-1)} />
      <button type="button" className="recap-tap recap-tap--next" aria-label={t("recapNext")} tabIndex={-1} disabled={last} onClick={() => go(1)} />
      <div className="recap-stage" key={card} aria-live="polite">
        {card === "intro" && <div className="recap-card">
          <div className="recap-pet"><ArcaPet size="hero" /></div>
          <p className="recap-eyebrow">{t(doc.kind === "day" ? "recapKindDay" : doc.kind === "week" ? "recapKindWeek" : "recapKindMonth")}</p>
          <h2 className="recap-title">{title}</h2>
          <p className="recap-hint">{t("recapIntroHint")}</p>
        </div>}
        {card === "numbers" && <div className="recap-card">
          <p className="recap-eyebrow">{t("recapNumbersLead")}</p>
          <div className="recap-big-row">
            <Big value={s.meetings} label={t("recapMeetings")} />
            <Big value={s.chats} label={t("recapChats")} />
            <Big value={s.people} label={t("recapPeople")} />
          </div>
          <p className="recap-sub">{[s.meetingMinutes > 0 ? t("recapMinutes").replace("{count}", String(s.meetingMinutes)) : null,
            s.activeDays > 1 ? t("recapActiveDays").replace("{count}", String(s.activeDays)) : null].filter(Boolean).join(" · ")}</p>
        </div>}
        {card === "people" && <div className="recap-card">
          <p className="recap-eyebrow">{t("recapTopPeople")}</p>
          <ol className="recap-people">{doc.people.slice(0, 3).map((p, i) => <li key={p.name} style={{ "--i": i } as React.CSSProperties}>
            <span className="recap-rank">{i + 1}</span><span className="recap-person">{p.name}</span><span className="recap-times">{t("recapTimes").replace("{count}", String(p.count))}</span></li>)}</ol>
        </div>}
        {card === "project" && doc.project && <div className="recap-card">
          <p className="recap-eyebrow">{t("recapTopProject")}</p>
          <h2 className="recap-title recap-title--project">{doc.project.name}</h2>
          <p className="recap-sub">{t("recapProjectCount").replace("{count}", String(doc.project.count))}</p>
        </div>}
        {card === "kept" && <div className="recap-card">
          <p className="recap-eyebrow">{t("recapKept")}</p>
          <div className="recap-big-row recap-big-row--one"><Big value={s.kept} label="" huge /></div>
          <p className="recap-sub">{s.open > 0 ? t("recapKeptOpen").replace("{count}", String(s.open)) : t("recapKeptClear")}</p>
          <div className="recap-pet recap-pet--small"><ArcaPet size="empty" /><span className="recap-react"><ArcaReaction id={reaction} fresh label={t(reactionName(reaction))} /></span></div>
        </div>}
        {card === "quote" && doc.quote && <div className="recap-card">
          <p className="recap-eyebrow">{t("recapQuoteLead")}</p>
          <blockquote className="recap-quote">{doc.quote.text}</blockquote>
          {doc.quote.from && <p className="recap-sub">{doc.quote.from}</p>}
        </div>}
        {card === "line" && <div className="recap-card">
          <div className="recap-pet recap-pet--small"><ArcaPet size="card" /><span className="recap-react"><ArcaReaction id={reaction} fresh label={t(reactionName(reaction))} /></span></div>
          <p className="recap-eyebrow">{t("recapLineLead")}</p>
          <p className="recap-line">{line}</p>
        </div>}
        {card === "end" && <div className="recap-card">
          <div className="recap-pet recap-pet--small"><ArcaPet size="card" /></div>
          <p className="recap-eyebrow">{title}</p>
          <button type="button" className="recap-share" onClick={() => void share()}>{t("recapShare")}</button>
          <button type="button" className="recap-again" onClick={onClose}>{t("recapClose")}</button>
        </div>}
      </div>
      {toast && <p className="recap-toast" role="status">{toast}</p>}
    </div>
  );
}

function Big({ value, label, huge }: { value: number; label: string; huge?: boolean }) {
  const shown = useCountUp(value, true, 1100);
  return <div className="recap-big" data-huge={huge || undefined}><strong>{shown}</strong>{label && <span>{label}</span>}</div>;
}
