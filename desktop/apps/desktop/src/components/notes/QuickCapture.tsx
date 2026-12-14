// "Type a note and press Return": the line shows at once as a grey ✦ line, files itself into the
// right note (rules on this Mac, data/capture.ts), and a pill flies to that note's row in the list,
// which jumps to the top. ⌘Z puts the line back in the field; dragging the filed line onto another
// note's row moves it there. Arca then sorts the note it landed in, in the background.
import { useRef, useState } from "react";
import { appendItem, fileLine, itemOf, newNoteFor } from "../../data/capture";
import type { MyNoteRow, MyNotesData } from "../../data/myNotes";
import { newNoteId } from "../../data/myNotes";
import { useLanguage } from "../../strings/language";
import { Icon } from "../Icon";
import { SearchField } from "../SearchField";

export const CAPTURE_TYPE = "application/x-arca-capture";

type Filed = { line: string; targetId: string; title: string; todo: boolean; before: string | null };

export type CaptureApi = {
  /** Move the last filed line to another note (a drop on its row). */
  refile(targetId: string): Promise<void>;
};

export function QuickCapture({ api, rows, onFiled, onDeleted, captureRef }: {
  api: MyNotesData; rows: MyNoteRow[];
  onFiled(row: MyNoteRow): void; onDeleted(id: string): void;
  captureRef?: { current: CaptureApi | null };
}) {
  const { t, lang } = useLanguage();
  const [text, setText] = useState("");
  const [filed, setFiled] = useState<Filed[]>([]);
  const [placing, setPlacing] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const busy = useRef(false);

  /** Write `line` into `targetId` (or a new note), returning what to undo. */
  const put = async (line: string, target: { id: string | null; title: string; todo: boolean }): Promise<Filed> => {
    const id = target.id ?? newNoteId();
    const before = target.id ? (await api.read(target.id)).markdown : null;
    const markdown = before === null ? newNoteFor(line, { targetId: null, title: target.title, todo: target.todo }) : appendItem(before, itemOf(line, target.todo));
    const row = await api.save(id, markdown);
    if ("id" in row) onFiled(row);
    void api.settle(id).catch(() => undefined);
    return { line, targetId: id, title: "id" in row ? row.title : target.title, todo: target.todo, before };
  };
  const takeBack = async (f: Filed) => {
    if (f.before === null) { await api.remove(f.targetId); onDeleted(f.targetId); return; }
    const row = await api.save(f.targetId, f.before);
    if ("id" in row) onFiled(row);
  };

  const submit = async () => {
    const line = text.trim();
    if (!line || busy.current) return;
    busy.current = true;
    setText("");
    setPlacing(line);
    try {
      const filing = fileLine(line, rows, lang);
      const done = await put(line, { id: filing.targetId, title: filing.title, todo: filing.todo });
      setFiled((prev) => [done, ...prev].slice(0, 5));
      fly(input.current, done.targetId);
    } catch {
      setText(line);
    } finally {
      setPlacing(null);
      busy.current = false;
    }
  };
  const undo = async () => {
    const last = filed[0];
    if (!last || busy.current) return;
    busy.current = true;
    try {
      await takeBack(last);
      setFiled((prev) => prev.slice(1));
      setText(last.line);
    } finally { busy.current = false; }
  };
  if (captureRef) captureRef.current = {
    refile: async (targetId) => {
      const last = filed[0];
      if (!last || last.targetId === targetId || busy.current) return;
      busy.current = true;
      try {
        await takeBack(last);
        const row = rows.find((r) => r.id === targetId);
        const done = await put(last.line, { id: targetId, title: row?.title ?? "", todo: last.todo });
        setFiled((prev) => [done, ...prev.slice(1)]);
        fly(document.querySelector(".note-captured"), targetId);
      } finally { busy.current = false; }
    },
  };

  return <section className="note-capture" aria-label={t("noteCapture")}>
    <h2 className="note-capture-title">{t("memoryMine")}</h2>
    <SearchField ref={input} type="text" leading={<Icon name="edit" />} value={text} autoFocus
      placeholder={t("noteCapture")} aria-label={t("noteCapture")}
      onChange={(event) => setText(event.target.value)}
      onKeyDown={(event) => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing && event.keyCode !== 229) { event.preventDefault(); void submit(); }
        if (event.key.toLowerCase() === "z" && event.metaKey && !event.shiftKey && text === "") { event.preventDefault(); void undo(); }
      }} />
    <ul className="note-captured-list">
      {placing && <li className="note-captured" data-placing=""><span className="note-sort-spark" aria-hidden="true" />{placing}</li>}
      {filed.map((f, i) => <li key={`${f.targetId}:${f.line}:${i}`} className="note-captured" draggable={i === 0}
        title={i === 0 ? t("noteCaptureMove") : undefined}
        onDragStart={(event) => { event.dataTransfer.setData(CAPTURE_TYPE, f.targetId); event.dataTransfer.effectAllowed = "move"; }}>
        <span className="note-sort-spark" aria-hidden="true" />
        <span className="note-captured-text">{f.line}</span>
        <span className="note-captured-where">{t("noteCapturedInto").replace("{title}", f.title || t("noteUntitled"))}</span>
      </li>)}
    </ul>
  </section>;
}

/** The pill: a copy of the line that travels to the note's row. Skipped under reduced motion. */
function fly(from: Element | null, targetId: string) {
  if (typeof window.matchMedia !== "function" || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  requestAnimationFrame(() => {
    const row = document.querySelector(`[data-note-row="${CSS.escape(targetId)}"]`);
    const source = document.querySelector(".note-captured") ?? from;
    if (!row || !source) return;
    const a = source.getBoundingClientRect();
    const b = row.getBoundingClientRect();
    const pill = document.createElement("div");
    pill.className = "note-pill";
    pill.textContent = source.querySelector(".note-captured-text")?.textContent ?? source.textContent ?? "";
    pill.style.left = `${a.left}px`;
    pill.style.top = `${a.top}px`;
    document.body.append(pill);
    const dx = b.left + 12 - a.left;
    const dy = b.top + b.height / 2 - 14 - a.top;
    const run = pill.animate?.([
      { transform: "translate(0,0) scale(1)", opacity: 1 },
      { transform: `translate(${dx * 0.55}px, ${dy * 0.35 - 40}px) scale(.82)`, opacity: 1, offset: 0.55 },
      { transform: `translate(${dx}px, ${dy}px) scale(.5)`, opacity: 0 },
    ], { duration: 620, easing: "cubic-bezier(.2,.8,.2,1)" });
    if (run) run.onfinish = () => pill.remove(); else pill.remove();
  });
}
