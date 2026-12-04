// How Arca sorted a note, as one quiet row: "✦ 아이디어 · Arca 프로젝트 · 할 일 2개" with Undo.
// It describes; it never changes the text.
import type { NoteKind, NoteSorting } from "../../data/myNotes";
import type { StringKey } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";

const KIND: Record<NoteKind, StringKey> = {
  person: "noteKindPerson", project: "noteKindProject", idea: "noteKindIdea", todo: "noteKindTodo",
  followup: "noteKindFollowup", journal: "noteKindJournal", reference: "noteKindReference",
};

export function SortChips({ sorting, onUndo, onOpenEntity }: {
  sorting: NoteSorting; onUndo(): void; onOpenEntity?(id: string): void;
}) {
  const { t } = useLanguage();
  if (!sorting) return null;
  if (sorting.state === "queued" || sorting.state === "sorting") {
    return <p className="note-sort note-sort-pending" role="status"><span className="note-sort-spark" aria-hidden="true" />{t("noteSorting")}</p>;
  }
  if (sorting.state !== "done") return null;
  const todos = sorting.todos?.length ?? 0;
  const links = [...(sorting.people ?? []), ...(sorting.projects ?? [])];
  return <div className="note-sort" role="group" aria-label={t("noteSortLabel")}>
    <span className="note-sort-spark" aria-hidden="true" />
    {sorting.kind && <span className="note-sort-chip" data-kind={sorting.kind}>{t(KIND[sorting.kind])}</span>}
    {links.map((link) => <button key={link.id} type="button" className="note-sort-chip note-sort-link" onClick={() => onOpenEntity?.(link.id)}>{link.name}</button>)}
    {todos > 0 && <span className="note-sort-chip">{todos === 1 ? t("noteTodoOne") : t("noteTodos").replace("{count}", String(todos))}</span>}
    {(sorting.tags ?? []).map((tag) => <span key={tag} className="note-sort-tag">{tag}</span>)}
    <button type="button" className="note-sort-undo" onClick={onUndo}>{t("noteSortUndo")}</button>
  </div>;
}
