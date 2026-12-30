import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { MemoryData, MemoryIndex, PersonIdentity, PersonReview } from "../data/memory";
import { useLanguage } from "../strings/language";

export function PersonIdentityPanel({ id, index, ownerName, load, review, onChanged }: {
  id: string;
  index: MemoryIndex;
  ownerName: string | null;
  load: NonNullable<MemoryData["personIdentity"]>;
  review: NonNullable<MemoryData["reviewPerson"]>;
  onChanged: (id: string) => void;
}) {
  const { t } = useLanguage();
  const [identity, setIdentity] = useState<PersonIdentity | null>(null);
  const [picking, setPicking] = useState(false);
  const [other, setOther] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [revision, setRevision] = useState(0);
  const [joinedId, setJoinedId] = useState<string | null>(null);
  const picker = useRef<HTMLSelectElement>(null);
  const pickButton = useRef<HTMLButtonElement>(null);

  const active = useRef(false);
  const submitting = useRef(false);
  useLayoutEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);

  useEffect(() => {
    let current = true;
    load(id).then((result) => {
      if (current) {
        setIdentity(result);
        setError("");
      }
    }, () => {
      if (current) {
        setIdentity(null);
        setError(t("loadError"));
      }
    });
    return () => { current = false; };
  }, [id, index, load, revision, t]);
  useEffect(() => {
    if (picking) picker.current?.focus();
  }, [picking]);

  async function submit(input: PersonReview) {
    if (submitting.current) return;
    submitting.current = true;
    setPending(true);
    setError("");
    try {
      const result = await review(id, input);
      if (!active.current) return;
      setIdentity(null);
      setJoinedId(input.action === "join" ? (result.id === id ? input.other : id) : null);
      setOther("");
      setPicking(false);
      setRevision((value) => value + 1);
      onChanged(result.id);
    } catch (failure) {
      if (!active.current) return;
      const code = (failure as { code?: string } | null)?.code;
      setError(t(code === "personPromiseConflict" ? "memoryJoinPromiseConflict" :
        code === "personUndoConflict" ? "memoryUndoConflict" :
        code === "personUndoNewerFirst" ? "memoryUndoNewerFirst" : "loadError"));
    } finally {
      submitting.current = false;
      if (active.current) setPending(false);
    }
  }

  const suggestion = identity?.suggestion;
  const people = index.entries.filter((entry) => entry.kind === "person" && entry.id !== id && entry.id !== joinedId);
  return <div className="person-identity">
    {Boolean(identity?.aliases.length) && <p className="memory-meta">{t("memoryOtherNames").replace("{names}", identity?.aliases.join(", ") ?? "")}</p>}
    {suggestion && !picking && <p>{t("memorySamePersonQuestion").replace("{name}", suggestion.name)}</p>}
    {error && <p role="alert">{error}</p>}
    {error && !identity && <button type="button" className="button"
      onClick={() => setRevision((value) => value + 1)}>{t("tryAgain")}</button>}
    <div className="person-identity-actions">
      {suggestion && !picking && <>
        <button type="button" className="button" disabled={pending} onClick={() => void submit({ action: "join", other: suggestion.id })}>{t("memorySamePerson")}</button>
        <button type="button" className="button" disabled={pending} onClick={() => void submit({ action: "dismiss", other: suggestion.id })}>{t("memoryDifferentPeople")}</button>
      </>}
      {picking ? <>
        <select ref={picker} aria-label={t("memoryChoosePerson")} value={other} disabled={pending} onChange={(event) => setOther(event.target.value)}>
          <option value="">{t("memoryChoosePerson")}</option>
          {index.ownerId && index.ownerId !== id && !people.some((entry) => entry.id === index.ownerId)
            && <option value={index.ownerId}>{ownerName || t("memoryMe")}</option>}
          {people.map((entry) => <option key={entry.id} value={entry.id}>{entry.id === index.ownerId ? ownerName || entry.name : entry.name}</option>)}
        </select>
        <button type="button" className="button" disabled={pending || !other} onClick={() => void submit({ action: "join", other })}>{t("memorySamePerson")}</button>
        <button type="button" className="button" disabled={pending} onClick={() => { setOther(""); setPicking(false); requestAnimationFrame(() => pickButton.current?.focus()); }}>{t("cancel")}</button>
      </> : (people.length > 0 || (index.ownerId && index.ownerId !== id)) && <button ref={pickButton} type="button" className="button" disabled={pending} onClick={() => setPicking(true)}>{t("memoryJoinPerson")}</button>}
      {identity?.undo != null && <button type="button" className="button" disabled={pending} onClick={() => {
        if (identity?.undo != null) void submit({ action: "undo", seq: identity.undo });
      }}>{t("memoryUndoJoin")}</button>}
    </div>
  </div>;
}
