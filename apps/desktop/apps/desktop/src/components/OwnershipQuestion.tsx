import { useId, useState } from "react";
import type { OwnershipAnswer, OwnershipReceipt } from "../data/localMeetings";
import type { MemoryData, MemoryEntryRow } from "../data/memory";
import { useLanguage } from "../strings/language";

export function OwnershipQuestion({ receipts, answer, refresh, memory, settling, showLine }: {
  receipts: OwnershipReceipt[];
  answer: (input: OwnershipAnswer) => Promise<boolean>;
  refresh: () => void;
  memory?: MemoryData["memoryIndex"];
  settling: boolean;
  /** Opens the transcript at the line an item was heard in. */
  showLine: (segment: number) => void;
}) {
  const { t } = useLanguage();
  const title = useId();
  const [editing, edit] = useState<string>();
  const [people, setPeople] = useState<MemoryEntryRow[]>([]);
  const [name, setName] = useState("");
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const busy = saving || settling;
  async function save(input: OwnershipAnswer) {
    if (busy) return;
    setSaving(true);
    setFailed(false);
    try {
      if (await answer(input)) edit(undefined);
      else setFailed(true);
    } catch { setFailed(true); }
    finally { refresh(); setSaving(false); }
  }
  function choose(id: string) {
    setName("");
    edit(id);
    void memory?.().then(index => setPeople(index.entries.filter(p => p.kind === "person" && p.id !== index.ownerId)), () => setPeople([]));
  }
  return <section className="swiftLib-card ownership-question" aria-labelledby={title} aria-busy={busy}>
    <header>
      <h3 id={title}>{t("ownershipQuestion")}</h3>
      {receipts.length > 1 && <button type="button" disabled={busy}
        onClick={() => void save({ receiptIds: receipts.map(r => r.id), answer: "mine" })}>{t("ownershipAllMine")}</button>}
    </header>
    {receipts.map(({ id, action, segment, quote }) => {
      const receiptIds = [id];
      return <div role="group" aria-label={action} className="ownership-row" key={id}>
        <p>{action}</p>
        {segment !== undefined && quote && <button type="button" className="ownership-said" onClick={() => showLine(segment)}><q>{quote}</q></button>}
        {editing === id ? <form onSubmit={event => {
          event.preventDefault();
          const personName = name.trim();
          if (!personName) return;
          const matches = people.filter(p => p.name === personName);
          void save(matches.length === 1 ? { receiptIds, answer: "person", personId: matches[0]!.id }
            : { receiptIds, answer: "named", personName });
        }}>
          <input autoFocus list={title + "-people"} aria-label={t("ownershipName")} placeholder={t("ownershipName")} maxLength={160}
            value={name} onChange={event => setName(event.target.value)} onKeyDown={e => { if (e.key === "Escape") edit(undefined); }} />
          <datalist id={title + "-people"}>{people.map(p => <option key={p.id} value={p.name} />)}</datalist>
          <button type="submit" disabled={busy || !name.trim()}>{t("ownershipSave")}</button>
          <button type="button" disabled={busy} onClick={() => edit(undefined)}>{t("cancel")}</button>
        </form> : <div>
          <button type="button" disabled={busy} onClick={() => void save({ receiptIds, answer: "mine" })}>{t("ownershipMine")}</button>
          <button type="button" disabled={busy} onClick={() => choose(id)}>{t("ownershipSomeoneElse")}</button>
          <button type="button" disabled={busy} onClick={() => void save({ receiptIds, answer: "notTodo" })}>{t("ownershipNotTodo")}</button>
        </div>}
      </div>;
    })}
    {failed && <p role="alert">{t("ownershipFailed")}</p>}
  </section>;
}
