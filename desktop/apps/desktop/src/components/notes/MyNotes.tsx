// The Notes (내 메모) segment of Memory: the list on the left, newest first, and on the right
// either the quick-capture page or one note in the editor.
import { useEffect, useRef, useState } from "react";
import type { DesktopData } from "../../data/contract";
import type { MyNote, MyNoteRow, MyNotesData, NoteSorting } from "../../data/myNotes";
import { locale } from "../../strings/catalog";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { NoteEditor } from "./NoteEditor";
import { CAPTURE_TYPE, QuickCapture } from "./QuickCapture";
import type { CaptureApi } from "./QuickCapture";
import type { Person } from "./slash";
import "../../styles/notes.css";

const KIND: Record<string, StringKey> = {
  person: "noteKindPerson", project: "noteKindProject", idea: "noteKindIdea", todo: "noteKindTodo",
  followup: "noteKindFollowup", journal: "noteKindJournal", reference: "noteKindReference",
};

function when(ms: number, lang: "ko" | "en") {
  const d = new Date(ms);
  const today = new Date();
  const sameDay = d.toDateString() === today.toDateString();
  return new Intl.DateTimeFormat(locale[lang], sameDay ? { hour: "numeric", minute: "2-digit" } : { month: "short", day: "numeric" }).format(d);
}

export function MyNotesList({ rows, selectedId, freshId, onOpen, captureRef }: {
  rows: MyNoteRow[] | null; selectedId: string | null; freshId: string | null; onOpen(id: string): void;
  captureRef: { current: CaptureApi | null };
}) {
  const { t, lang } = useLanguage();
  const [over, setOver] = useState<string | null>(null);
  if (!rows) return null;
  if (rows.length === 0) return <p className="note-list-empty">{t("noteEmptyList")}</p>;
  return <section className="memory-group">
    <ul>{rows.map((row) => <li key={row.id}>
      <button type="button" className="memory-row note-row" data-note-row={row.id} aria-current={selectedId === row.id || undefined}
        data-fresh={freshId === row.id || undefined} data-drop={over === row.id || undefined} onClick={() => onOpen(row.id)}
        onDragOver={(event) => { if (event.dataTransfer.types.includes(CAPTURE_TYPE)) { event.preventDefault(); setOver(row.id); } }}
        onDragLeave={() => setOver((cur) => (cur === row.id ? null : cur))}
        onDrop={(event) => { if (!event.dataTransfer.types.includes(CAPTURE_TYPE)) return; event.preventDefault(); setOver(null); void captureRef.current?.refile(row.id); }}>
        <span className="memory-row-text">
          <span className="memory-row-title">{row.title || t("noteUntitled")}</span>
          <span className="memory-row-detail">{[when(row.updatedAt, lang), row.preview].filter(Boolean).join(" · ")}</span>
        </span>
        {row.sorting?.state === "done" && row.sorting.kind && <span className="note-row-kind" data-kind={row.sorting.kind}>{t(KIND[row.sorting.kind]!)}</span>}
      </button>
    </li>)}</ul>
  </section>;
}

export function NoteCapturePage(props: {
  api: MyNotesData; rows: MyNoteRow[]; onFiled(row: MyNoteRow): void; onDeleted(id: string): void; captureRef: { current: CaptureApi | null };
}) {
  return <div className="memory-page note-capture-page">
    <QuickCapture api={props.api} rows={props.rows} onFiled={props.onFiled} onDeleted={props.onDeleted} captureRef={props.captureRef} />
  </div>;
}

/** One note: read once when it opens (a new id opens blank), then the editor owns the text. */
export function MyNotePage({ data, api, id, known, people, onRow, onDeleted, onSorting, onOpenEntity }: {
  data: DesktopData; api: MyNotesData; id: string; known: boolean; people: Person[];
  onRow(row: MyNoteRow): void; onDeleted(id: string): void; onSorting(id: string, sorting: NoteSorting): void; onOpenEntity(id: string): void;
}) {
  const { t } = useLanguage();
  const [note, setNote] = useState<MyNote | null | "loading" | "error">(known ? "loading" : null);
  const knownAtOpen = useRef(known);
  useEffect(() => {
    if (!knownAtOpen.current) return;
    let live = true;
    api.read(id).then((n) => { if (live) setNote(n); }, () => { if (live) setNote("error"); });
    return () => { live = false; };
  }, [api, id]);
  if (note === "loading") return null;
  if (note === "error") return <p className="memory-pick" role="alert">{t("noteLoadError")}</p>;
  return <NoteEditor key={id} api={api} id={id} note={note} people={people}
    onRow={onRow} onDeleted={() => onDeleted(id)} onSorting={(s) => onSorting(id, s)}
    onOpenPerson={onOpenEntity} onOpenEntity={onOpenEntity}
    ask={{ data, noteId: id, title: note?.title ?? "" }} />;
}
