// Notes from this Mac that Memory shows beside the Brain: an Obsidian vault the person connects
// (read-only, never uploaded) and Arca's own local memories file. The Electron main process scans
// and classifies them with plain rules; the renderer only receives rows and one document at a time.

export type NoteSection = "people" | "projects" | "biography" | "writings";
export type NoteSource = "obsidian" | "arca";

export type NoteRow = {
  /** Vault-relative path ("People/Ada.md"), or "arca:<id>" for an Arca memory. */
  id: string;
  source: NoteSource;
  section: NoteSection;
  title: string;
  /** People: "role · company"; Biography: a one-line summary. */
  detail: string | null;
  /** YYYY-MM-DD: the daily note's day, or the note's own date field. */
  date: string | null;
  mtimeMs: number;
};

export type NotesVault = { id: string; name: string; open: boolean };

export type NotesSnapshot = {
  /** The connected vault, null until the person connects one. */
  vault: NotesVault | null;
  /** Vaults Obsidian itself lists on this Mac, the open one first. */
  detected: NotesVault[];
  notes: NoteRow[];
  /** A very large vault was cut to the newest notes. */
  truncated: boolean;
};

export type NoteDoc = { path: string; markdown: string; mtimeMs: number };

export interface NotesData {
  snapshot(): Promise<NotesSnapshot>;
  openFolder?(): Promise<void>;
  /** Connects a detected vault by id; without an id the system folder picker chooses one. */
  connect(vaultId?: string): Promise<NotesSnapshot>;
  disconnect(): Promise<NotesSnapshot>;
  search(query: string): Promise<NoteRow[]>;
  read(id: string): Promise<NoteDoc>;
}

/** The text Memory renders: no front matter block, and [[wikilinks]] shown as their label. */
export function prepareNoteMarkdown(markdown: string): string {
  const body = markdown.replace(/^\uFEFF?---[ \t]*\r?\n[\s\S]*?\r?\n---[ \t]*(?:\r?\n|$)/, "");
  return body
    .replace(/!\[\[([^\]|]+)(?:\|[^\]]*)?\]\]/g, "")
    .replace(/\[\[([^\]|#]*)(?:#[^\]|]*)?\|([^\]]+)\]\]/g, "$2")
    .replace(/\[\[([^\]|]+?)(?:#[^\]|]*)?\]\]/g, "$1");
}
