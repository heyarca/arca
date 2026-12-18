// Notes the person writes in Memory (내 메모). The daemon keeps them in the local Brain
// (crates/arca-harnessd desktop_chat/notes.rs): saved as typed, indexed for Memory search when
// the person pauses or leaves, then sorted by Arca in the background. Sorting never edits the
// text; it only links pages, files to-dos into Actions, and can be undone.

export type NoteKind = "person" | "project" | "idea" | "todo" | "followup" | "journal" | "reference";

export type NoteSorting = {
  state: "queued" | "sorting" | "failed" | "done" | "undone";
  kind?: NoteKind;
  title?: string;
  tags?: string[];
  people?: { id: string; name: string }[];
  projects?: { id: string; name: string }[];
  todos?: { id: string; action: string }[];
} | null;

export type MyNoteRow = {
  id: string;
  title: string;
  /** The words after the first line, one line, for the list. */
  preview: string;
  createdAt: number;
  updatedAt: number;
  sorting: NoteSorting;
};
export type MyNote = MyNoteRow & { markdown: string };

export interface MyNotesData {
  list(): Promise<MyNoteRow[]>;
  search(query: string): Promise<MyNoteRow[]>;
  read(id: string): Promise<MyNote>;
  /** Saves the whole text; blank text deletes the note. */
  save(id: string, markdown: string): Promise<MyNoteRow | { deleted: true }>;
  /** The person paused or left: index for search and queue for sorting. */
  settle(id: string): Promise<{ sorting: NoteSorting }>;
  remove(id: string): Promise<void>;
  undoSorting(id: string): Promise<{ sorting: NoteSorting }>;
}

/** A fresh id the daemon accepts (letters, digits, dashes). */
export function newNoteId(): string {
  return crypto.randomUUID();
}

/** Same rule as the daemon's `note_title`: the first line that says something. */
export function noteTitle(markdown: string): string {
  for (const raw of markdown.split("\n")) {
    const line = raw.trim().replace(/^[#>\-*+]+/, "").trimStart().replace(/^\[[ x]\]/, "").trim();
    if (!line || line.startsWith("```") || line.startsWith("<") || line.startsWith("![")) continue;
    return line.replace(/\*\*/g, "").replace(/`/g, "").slice(0, 80).trim();
  }
  return "";
}
