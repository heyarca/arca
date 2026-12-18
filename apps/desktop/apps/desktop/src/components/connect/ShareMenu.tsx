import { useEffect, useState } from "react";
import { Icon } from "../Icon";
import { ArcaCard } from "./Cards";
import type { CardPayload } from "../../data/connect";
import { useCopy } from "../../strings/connectCopy";
import type { CopyKey } from "../../strings/connectCopy";
import { useLanguage } from "../../strings/language";

// Share menu: pick one of the four card kinds, choose the content, then it waits in the composer as
// a preview until the person presses Send. Every source is read only when its picker opens and
// nothing leaves the Mac from here.

export type ShareSources = {
  notes?: () => Promise<{ id: string; title: string; summary: string }[]>;
  skills?: () => Promise<{ id: string; name: string; blurb: string; prompt: string | null }[]>;
  chats?: () => Promise<{ id: string; title: string }[]>;
  excerpt?: (chatId: string, title: string) => Promise<CardPayload | null>;
};
type Kind = CardPayload["kind"];
const MENU: { kind: Kind; label: CopyKey; icon: "note" | "check" | "bolt" | "chat" }[] = [
  { kind: "note", label: "shareNote", icon: "note" },
  { kind: "promise", label: "sharePromise", icon: "check" },
  { kind: "skill", label: "shareSkill", icon: "bolt" },
  { kind: "excerpt", label: "shareExcerpt", icon: "chat" },
];
const PICK_TITLE: Record<Kind, CopyKey> = { note: "pickNote", promise: "sharePromise", skill: "pickSkill", excerpt: "pickExcerpt" };

export function ShareMenu({ sources, onStage, onClose }: { sources: ShareSources; onStage: (card: CardPayload) => void; onClose: () => void }) {
  const copy = useCopy();
  const [kind, setKind] = useState<Kind | null>(null);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") { event.stopPropagation(); if (kind) setKind(null); else onClose(); } };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [kind, onClose]);
  return (
    <div className="cm-share" role="dialog" aria-label={copy("share")}>
      {kind === null ? <ul className="cm-share-menu">{MENU.map((item) => <li key={item.kind}>
        <button type="button" onClick={() => setKind(item.kind)}><Icon name={item.icon} /><span>{copy(item.label)}</span></button></li>)}</ul>
        : <div className="cm-share-pick">
          <p className="cm-share-title">{copy(PICK_TITLE[kind])}</p>
          {kind === "promise" ? <PromiseForm onStage={(card) => { onStage(card); onClose(); }} />
            : <Picker kind={kind} sources={sources} onStage={(card) => { onStage(card); onClose(); }} />}
          <button type="button" className="cm-pill" onClick={() => setKind(null)}>{copy("back")}</button>
        </div>}
    </div>
  );
}

function PromiseForm({ onStage }: { onStage: (card: CardPayload) => void }) {
  const copy = useCopy();
  const [what, setWhat] = useState("");
  const [due, setDue] = useState("");
  return (
    <form className="cm-promise-form" onSubmit={(event) => { event.preventDefault(); if (what.trim()) onStage({ kind: "promise", what: what.trim(), due: due || null, from: "me" }); }}>
      <label><span>{copy("promiseWhat")}</span><input value={what} maxLength={80} onChange={(event) => setWhat(event.target.value)} autoFocus /></label>
      <label><span>{copy("promiseDue")}</span><input type="date" value={due} onChange={(event) => setDue(event.target.value)} /></label>
      <button type="submit" className="cm-pill cm-pill--primary" disabled={!what.trim()}>{copy("addToCard")}</button>
    </form>
  );
}

function Picker({ kind, sources, onStage }: { kind: Exclude<Kind, "promise">; sources: ShareSources; onStage: (card: CardPayload) => void }) {
  const copy = useCopy();
  const { t } = useLanguage();
  type Row = { id: string; title: string; sub: string; card: () => Promise<CardPayload | null> };
  const [rows, setRows] = useState<Row[] | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let current = true;
    const load = async (): Promise<Row[]> => {
      if (kind === "note") return ((await sources.notes?.()) ?? []).map((note) => ({ id: note.id, title: note.title, sub: note.summary, card: async () => ({ kind: "note", title: note.title, summary: note.summary }) }));
      if (kind === "skill") return ((await sources.skills?.()) ?? []).map((skill) => ({ id: skill.id, title: skill.name, sub: skill.blurb, card: async () => ({ kind: "skill", name: skill.name, blurb: skill.blurb, prompt: skill.prompt }) }));
      return ((await sources.chats?.()) ?? []).map((chat) => ({ id: chat.id, title: chat.title, sub: "", card: async () => sources.excerpt?.(chat.id, chat.title) ?? null }));
    };
    void load().then((next) => { if (current) setRows(next); }, () => { if (current) { setFailed(true); setRows([]); } });
    return () => { current = false; };
  }, [kind, sources]);
  const [busy, setBusy] = useState(false);
  if (rows === null) return <p className="cm-share-empty" role="status">{t("loading")}</p>;
  if (rows.length === 0) return <p className="cm-share-empty">{failed ? copy("arcaFailed") : copy("nothingToPick")}</p>;
  return (
    <ul className="cm-share-list">{rows.map((row) => <li key={row.id}>
      <button type="button" disabled={busy} onClick={async () => { setBusy(true); try { const card = await row.card(); if (card) onStage(card); } finally { setBusy(false); } }}>
        <span className="cm-share-row-title">{row.title}</span>{row.sub && <span className="cm-share-row-sub">{row.sub}</span>}
      </button></li>)}</ul>
  );
}

/** The staged card, shown above the composer until sent. */
export function StagedCard({ card, onRemove }: { card: CardPayload; onRemove: () => void }) {
  const copy = useCopy();
  return (
    <div className="cm-staged">
      <p className="cm-staged-head"><span>{copy("staged")}</span><button type="button" className="cm-link" onClick={onRemove}>{copy("removeStaged")}</button></p>
      <ArcaCard card={card} />
    </div>
  );
}
