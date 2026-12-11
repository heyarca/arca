// Local notes for the Memory tab: Arca Markdown and an optional, read-only Obsidian vault.
// Everything is read with plain fs on this Mac and classified by fixed rules; nothing is written
// to the vault, uploaded, or sent to a model. The renderer gets rows and one document at a time.

import { createHash } from "node:crypto";
import { constants, promises as fs } from "node:fs";
import { basename, dirname, isAbsolute, join, normalize, sep } from "node:path";
import type { NoteDoc, NoteRow, NoteSection, NotesSnapshot, NotesVault } from "../../desktop/src/data/notes";

const MAX_FILES = 30_000;
const MAX_NOTE_BYTES = 1_000_000;
const MAX_READ_BYTES = 2_000_000;
const HEAD_BYTES = 8_192;
const SEARCH_CHARS = 2_000;
const SECTION_CAP = 4_000;
const WORKERS = 24;
const SEARCH_LIMIT = 60;

// ---------------------------------------------------------------------------
// Front matter: the small YAML subset Obsidian properties use.
// ---------------------------------------------------------------------------

export type Frontmatter = Record<string, string | string[]>;

function unquote(value: string): string {
  const v = value.trim();
  return v.length >= 2 && (v[0] === '"' || v[0] === "'") && v.at(-1) === v[0] ? v.slice(1, -1) : v;
}

export function parseFrontmatter(text: string): { data: Frontmatter; body: string } {
  const block = /^\uFEFF?---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/.exec(text);
  if (!block) return { data: {}, body: text };
  const data: Frontmatter = {};
  let key: string | null = null;
  for (const line of (block[1] ?? "").split(/\r?\n/)) {
    const pair = /^([^\s:#-][^:]*?)\s*:\s*(.*)$/u.exec(line);
    if (pair) {
      key = (pair[1] ?? "").toLowerCase();
      const value = (pair[2] ?? "").trim();
      data[key] = value === "" ? [] : value.startsWith("[") && value.endsWith("]")
        ? value.slice(1, -1).split(",").map(unquote).filter(Boolean)
        : unquote(value);
      continue;
    }
    const item = /^\s*-\s+(.*)$/.exec(line);
    if (item && key) {
      const current = data[key];
      const next = unquote(item[1] ?? "");
      data[key] = Array.isArray(current) ? [...current, next] : [current ?? "", next].filter(Boolean);
    }
  }
  return { data, body: text.slice(block[0].length) };
}

function scalar(data: Frontmatter, ...keys: string[]): string | null {
  for (const key of keys) {
    const value = data[key];
    const text = (Array.isArray(value) ? value[0] : value)?.replace(/^\[\[|\]\]$/g, "").trim();
    if (text) return text;
  }
  return null;
}

function list(data: Frontmatter, key: string): string[] {
  const value = data[key];
  const items = Array.isArray(value) ? value : value ? value.split(",") : [];
  return items.map((item) => item.trim().replace(/^#/, "").toLowerCase()).filter(Boolean);
}

// ---------------------------------------------------------------------------
// Classification
// ---------------------------------------------------------------------------

const PEOPLE_FOLDER = /^(people|person|persons|contacts?|사람|사람들|인물|인맥)$/i;
const PROJECT_FOLDER = /^(projects?|프로젝트)$/i;
const DAILY_FOLDER = /^(daily|dailies|daily notes?|journals?|일기|데일리)$/i;
const SKIP_FOLDER = /^(attachments?|assets?|image assets|templates?|trash)$/i;
const PERSON_WORDS = new Set(["person", "people", "contact", "사람", "인물"]);
const PROJECT_WORDS = new Set(["project", "projects", "product", "프로젝트"]);
const DAILY_WORDS = new Set(["daily", "journal", "daily-note", "일기"]);
const DATE_NAME = /^(\d{4})-(\d{2})-(\d{2})(?!\d)/;

/** Folders that hold attachments, templates, trash or app data are never notes. */
export function skipFolder(name: string): boolean {
  return name.startsWith(".") || name.startsWith("_") || SKIP_FOLDER.test(name);
}

function realDate(text: string): string | null {
  const m = DATE_NAME.exec(text);
  if (!m) return null;
  const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
  const check = new Date(Date.UTC(y, mo - 1, d));
  return check.getUTCFullYear() === y && check.getUTCMonth() === mo - 1 && check.getUTCDate() === d ? m[0] : null;
}

const hasWord = (values: string[], words: Set<string>) =>
  values.some((value) => words.has(value.split("/")[0] ?? "") || words.has(value));

/** Sorts one note into a Memory section from its path and properties; null when it is not a note to show. */
export function classifyNote(relPath: string, data: Frontmatter, mtimeMs: number): NoteRow | null {
  if (/^(true|yes)$/i.test(scalar(data, "immutable") ?? "")) return null;
  const parts = relPath.split("/");
  const file = parts.at(-1) ?? relPath;
  const stem = file.replace(/\.md$/i, "");
  const folders = parts.slice(0, -1);
  const kinds = list(data, "type").concat(list(data, "kind"));
  const tags = list(data, "tags").concat(list(data, "tag"));
  const row = (section: NoteSection, title: string, detail: string | null, date: string | null): NoteRow =>
    ({ id: relPath, source: "obsidian", section, title, detail, date, mtimeMs });
  const ownDate = realDate(scalar(data, "date", "created") ?? "");

  if (folders.some((f) => PEOPLE_FOLDER.test(f)) || hasWord(kinds, PERSON_WORDS) || hasWord(tags, PERSON_WORDS)) {
    const role = scalar(data, "role", "position", "job", "job_title");
    const org = scalar(data, "org", "company", "organization", "affiliation");
    return row("people", scalar(data, "name") ?? stem, [role, org].filter(Boolean).join(" · ") || null, ownDate);
  }
  if (folders.some((f) => PROJECT_FOLDER.test(f)) || hasWord(kinds, PROJECT_WORDS) || hasWord(tags, PROJECT_WORDS)) {
    return row("projects", stem, scalar(data, "status"), ownDate);
  }
  const named = realDate(stem);
  if ((named && (stem.length === 10 || folders.some((f) => DAILY_FOLDER.test(f)))) || hasWord(kinds, DAILY_WORDS)) {
    const day = named ?? ownDate;
    if (day) return row("biography", stem, null, day);
  }
  return row("writings", stem, null, ownDate);
}

// ---------------------------------------------------------------------------
// Vault detection
// ---------------------------------------------------------------------------

type VaultEntry = NotesVault & { path: string };

/** Vaults listed in Obsidian's own config that still exist; the open one first, then the newest. */
export async function detectVaults(configPath: string): Promise<VaultEntry[]> {
  let parsed: unknown;
  try { parsed = JSON.parse(await fs.readFile(configPath, "utf8")); } catch { return []; }
  const vaults = parsed && typeof parsed === "object" && "vaults" in parsed ? (parsed as { vaults: unknown }).vaults : null;
  if (!vaults || typeof vaults !== "object") return [];
  const found: (VaultEntry & { ts: number })[] = [];
  for (const [id, value] of Object.entries(vaults)) {
    if (!value || typeof value !== "object") continue;
    const { path, open, ts } = value as { path?: unknown; open?: unknown; ts?: unknown };
    if (typeof path !== "string" || !isAbsolute(path)) continue;
    if (!(await fs.stat(path).then((s) => s.isDirectory(), () => false))) continue;
    found.push({ id, path, name: basename(path), open: open === true, ts: typeof ts === "number" ? ts : 0 });
  }
  return found.sort((a, b) => Number(b.open) - Number(a.open) || b.ts - a.ts)
    .map((entry) => ({ id: entry.id, name: entry.name, open: entry.open, path: entry.path }));
}

// ---------------------------------------------------------------------------
// Vault scan: incremental by modified time, bounded in files, bytes and rows.
// ---------------------------------------------------------------------------

type Indexed = { mtimeMs: number; size: number; row: NoteRow | null; text: string };
type Cache = Map<string, Indexed>;

async function listMarkdown(root: string): Promise<{ files: string[]; truncated: boolean }> {
  const files: string[] = [];
  const stack = [""];
  while (stack.length > 0) {
    const dir = stack.pop() ?? "";
    let entries: import("node:fs").Dirent[];
    try { entries = await fs.readdir(join(root, dir), { withFileTypes: true }); } catch { continue; }
    for (const entry of entries) {
      if (entry.isSymbolicLink()) continue;
      const rel = dir ? `${dir}/${entry.name}` : entry.name;
      if (entry.isDirectory()) { if (!skipFolder(entry.name)) stack.push(rel); }
      else if (entry.isFile() && /\.md$/i.test(entry.name) && !entry.name.startsWith(".")) {
        if (files.length >= MAX_FILES) return { files, truncated: true };
        files.push(rel);
      }
    }
  }
  return { files, truncated: false };
}

async function indexFile(root: string, rel: string, previous: Indexed | undefined, own: boolean): Promise<Indexed | null> {
  const full = join(root, rel);
  const stat = await fs.stat(full).catch(() => null);
  if (!stat || stat.size > MAX_NOTE_BYTES) return null;
  if (previous && previous.mtimeMs === stat.mtimeMs && previous.size === stat.size) return previous;
  const handle = await fs.open(full, "r").catch(() => null);
  if (!handle) return null;
  try {
    const buffer = Buffer.alloc(Math.min(HEAD_BYTES, stat.size));
    const { bytesRead } = await handle.read(buffer, 0, buffer.length, 0);
    const { data, body } = parseFrontmatter(buffer.toString("utf8", 0, bytesRead));
    const row = classifyNote(rel, data, stat.mtimeMs);
    if (row && /^(Recordings|Highlights)\//.test(rel) && own) {
      const heading = /^# (.+)$/m.exec(body)?.[1]?.trim();
      const excerpt = body.trim().split(/\r?\n/)[0]?.slice(0, 80);
      row.title = heading || excerpt || row.title;
    }
    return { mtimeMs: stat.mtimeMs, size: stat.size, row, text: row ? `${row.title}\n${row.detail ?? ""}\n${body.slice(0, SEARCH_CHARS)}`.toLowerCase() : "" };
  } finally { await handle.close(); }
}

export async function scanVault(root: string, cache: Cache, own = false): Promise<{ notes: NoteRow[]; truncated: boolean }> {
  const { files, truncated: listCut } = await listMarkdown(root);
  const next: Cache = new Map();
  let cursor = 0;
  await Promise.all(Array.from({ length: Math.min(WORKERS, files.length) }, async () => {
    for (let i = cursor++; i < files.length; i = cursor++) {
      const rel = files[i] as string;
      const indexed = await indexFile(root, rel, cache.get(rel), own);
      if (indexed) next.set(rel, indexed);
    }
  }));
  cache.clear();
  for (const [key, value] of next) cache.set(key, value);
  return { notes: [...next.values()].flatMap((entry) => (entry.row ? [entry.row] : [])), truncated: listCut };
}

/** Sorts each section for display and keeps the first SECTION_CAP of a huge one. */
export function cap(rows: NoteRow[]): { notes: NoteRow[]; truncated: boolean } {
  const by = (section: NoteSection) => rows.filter((row) => row.section === section);
  const byName = (a: NoteRow, b: NoteRow) => a.title.localeCompare(b.title);
  const byDay = (a: NoteRow, b: NoteRow) => (b.date ?? "").localeCompare(a.date ?? "") || b.mtimeMs - a.mtimeMs;
  const newest = (a: NoteRow, b: NoteRow) => b.mtimeMs - a.mtimeMs;
  const sections = [by("people").sort(byName), by("projects").sort(byName), by("biography").sort(byDay), by("writings").sort(newest)];
  return { notes: sections.flatMap((s) => s.slice(0, SECTION_CAP)), truncated: sections.some((s) => s.length > SECTION_CAP) };
}

// ---------------------------------------------------------------------------
// Arca's own local memories (~/.arca/local-memories.json)
// ---------------------------------------------------------------------------

type ArcaMemory = { id: number | string; ts: string; title: string; summary: string; raw: string; actionItems: string[] };

async function readArcaMemories(path: string): Promise<ArcaMemory[]> {
  let parsed: unknown;
  try { parsed = JSON.parse(await fs.readFile(path, "utf8")); } catch { return []; }
  if (!Array.isArray(parsed)) return [];
  const text = (value: unknown) => (typeof value === "string" ? value : "");
  return parsed.flatMap((entry): ArcaMemory[] => {
    if (!entry || typeof entry !== "object") return [];
    const e = entry as Record<string, unknown>;
    if ((typeof e.id !== "number" && typeof e.id !== "string") || Number.isNaN(Date.parse(text(e.ts)))) return [];
    return [{ id: e.id, ts: text(e.ts), title: text(e.title), summary: text(e.summary), raw: text(e.raw).slice(0, 200_000),
      actionItems: Array.isArray(e.actionItems) ? e.actionItems.filter((i): i is string => typeof i === "string") : [] }];
  });
}

function localDay(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

function arcaRow(memory: ArcaMemory): NoteRow {
  const ms = Date.parse(memory.ts);
  const oneLine = memory.summary.replace(/\s+/g, " ").trim();
  return { id: `arca:${memory.id}`, source: "arca", section: "biography", title: memory.title.trim() || oneLine.slice(0, 60) || "Arca",
    detail: oneLine ? oneLine.slice(0, 140) : null, date: localDay(ms), mtimeMs: ms };
}

function arcaMarkdown(memory: ArcaMemory): string {
  const parts = [`# ${memory.title.trim() || "Arca"}`];
  if (memory.summary.trim()) parts.push(memory.summary.trim());
  if (memory.actionItems.length > 0) parts.push(memory.actionItems.map((item) => `- [ ] ${item}`).join("\n"));
  if (memory.raw.trim()) parts.push(`## Transcript\n\n${memory.raw.trim()}`);
  return parts.join("\n\n");
}

// ---------------------------------------------------------------------------
// The service the main process exposes over IPC
// ---------------------------------------------------------------------------

export type NotesServiceOptions = {
  /** Obsidian's obsidian.json. */
  configPath: string;
  /** Where the connected vault's path is remembered. */
  statePath: string;
  /** Arca's local-memories.json. */
  memoriesPath: string;
  memoryRoot: string;
  pickFolder: () => Promise<string | null>;
};

function fileKey(id: string) {
  return createHash("sha256").update(id).digest("hex");
}

async function writeMarkdown(path: string, markdown: string) {
  try { await fs.writeFile(path, markdown, { flag: "wx", mode: 0o600 }); }
  catch (error) {
    if (!(error instanceof Error && "code" in error && error.code === "EEXIST")) throw error;
  }
}

export function createNotesService(options: NotesServiceOptions) {
  const localCache: Cache = new Map();
  const folder = () => fs.mkdir(options.memoryRoot, { recursive: true, mode: 0o700 });
  let initialized: Promise<void> | undefined;

  async function migrate() {
    await folder();
    const detected = await detectVaults(options.configPath);
    const linked = await connectedRoot(detected);
    const paths = new Set(detected.map(({ path }) => path));
    if (linked) paths.add(linked.path);
    for (const path of paths) {
      // The native app exported its memory under <vault>/ARCA/Memory.
      const source = join(path, "ARCA", "Memory");
      const real = await fs.realpath(source).catch(() => null);
      if (!real || real === await fs.realpath(options.memoryRoot) ||
          real !== join(await fs.realpath(path), "ARCA", "Memory")) continue;
      const { files } = await listMarkdown(real);
      for (const rel of files) {
        const destination = join(options.memoryRoot, "Imported", fileKey(real).slice(0, 12), rel);
        await fs.mkdir(dirname(destination), { recursive: true, mode: 0o700 });
        try { await fs.copyFile(join(real, rel), destination, constants.COPYFILE_EXCL); }
        catch (error) {
          if (!(error instanceof Error && "code" in error && error.code === "EEXIST")) throw error;
        }
      }
    }
  }

  const initialize = () => (initialized ??= migrate().catch(error => {
    initialized = undefined;
    throw error;
  }));

  const cache: Cache = new Map();
  let cachedRoot: string | null = null;
  let arca: { row: NoteRow; text: string }[] = [];
  let last: NotesSnapshot = { vault: null, detected: [], notes: [], truncated: false };
  let scanning: Promise<NotesSnapshot> | null = null;

  const publicVault = ({ id, name, open }: VaultEntry): NotesVault => ({ id, name, open });

  async function connectedRoot(detected: VaultEntry[]): Promise<VaultEntry | null> {
    let remembered: unknown;
    try { remembered = JSON.parse(await fs.readFile(options.statePath, "utf8")); } catch { return null; }
    const path = remembered && typeof remembered === "object" ? (remembered as { path?: unknown }).path : null;
    if (typeof path !== "string" || !isAbsolute(path)) return null;
    if (!(await fs.stat(path).then((s) => s.isDirectory(), () => false))) return null;
    return detected.find((vault) => vault.path === path) ?? { id: "folder", name: basename(path), open: false, path };
  }

  async function scan(): Promise<NotesSnapshot> {
    await initialize();
    const detected = await detectVaults(options.configPath);
    const vault = await connectedRoot(detected);
    if (vault?.path !== cachedRoot) { cache.clear(); cachedRoot = vault?.path ?? null; }
    const memories = await readArcaMemories(options.memoriesPath);
    const records = join(options.memoryRoot, "Recordings");
    if (memories.length) await fs.mkdir(records, { recursive: true, mode: 0o700 });
    for (const memory of memories) {
      await writeMarkdown(join(records, `${fileKey(String(memory.id))}.md`), arcaMarkdown(memory));
    }
    arca = memories.map((memory) => ({ row: arcaRow(memory), text: `${memory.title}\n${memory.summary}\n${memory.raw}`.slice(0, SEARCH_CHARS + 500).toLowerCase() }));
    const vaultScan = vault ? await scanVault(vault.path, cache) : { notes: [], truncated: false };
    const local = await scanVault(options.memoryRoot, localCache, true);
    const recordingPaths = new Set(memories.map(memory => `Recordings/${fileKey(String(memory.id))}.md`));
    const ownNotes = local.notes.filter(row => !recordingPaths.has(row.id))
      .map(row => ({ ...row, id: `memory:${row.id}`, source: "arca" as const }));
    const linkedNotes = vaultScan.notes.filter(row => !row.id.startsWith("ARCA/Memory/"));
    const shown = cap([...ownNotes, ...linkedNotes, ...arca.map((a) => a.row)]);
    last = { vault: vault ? publicVault(vault) : null, detected: detected.map(publicVault),
      notes: shown.notes, truncated: local.truncated || vaultScan.truncated || shown.truncated };
    return last;
  }

  const snapshot = () => (scanning ??= scan().finally(() => { scanning = null; }));

  async function remember(path: string | null): Promise<void> {
    if (path === null) await fs.rm(options.statePath, { force: true });
    else await fs.writeFile(options.statePath, JSON.stringify({ path }), { mode: 0o600 });
  }

  return {
    initialize,
    async saveHighlight(id: string, quote: string) {
      await folder();
      const highlights = join(options.memoryRoot, "Highlights");
      await fs.mkdir(highlights, { recursive: true, mode: 0o700 });
      await writeMarkdown(join(highlights, `${fileKey(id)}.md`), quote);
    },
    /** Removes one highlight mirror. The path is the hash of the claim id, so no other file is
     * touchable. Called only by the host-side authorized forget operation, never over IPC directly. */
    async removeHighlight(id: string) {
      await folder();
      await fs.rm(join(options.memoryRoot, "Highlights", `${fileKey(id)}.md`), { force: true });
    },
    snapshot,
    async connect(vaultId?: string): Promise<NotesSnapshot> {
      let path: string | null;
      if (vaultId === undefined) path = await options.pickFolder();
      else path = (await detectVaults(options.configPath)).find((vault) => vault.id === vaultId)?.path ?? null;
      if (path === null) return snapshot();
      await remember(path);
      return snapshot();
    },
    async disconnect(): Promise<NotesSnapshot> {
      await remember(null);
      return snapshot();
    },
    async search(query: string): Promise<NoteRow[]> {
      const needle = query.trim().toLowerCase();
      if (needle === "") return [];
      if (last.notes.length === 0 && last.vault === null && arca.length === 0) await snapshot();
      const hits: { row: NoteRow; title: boolean }[] = [];
      for (const entry of cache.values()) {
        if (entry.row && !entry.row.id.startsWith("ARCA/Memory/") && entry.text.includes(needle)) hits.push({ row: entry.row, title: entry.row.title.toLowerCase().includes(needle) });
      }
      const recordingPaths = new Set(arca.map(({ row }) => `Recordings/${fileKey(row.id.slice("arca:".length))}.md`));
      for (const entry of localCache.values()) {
        if (entry.row && !recordingPaths.has(entry.row.id) && entry.text.includes(needle)) {
          hits.push({ row: { ...entry.row, id: `memory:${entry.row.id}`, source: "arca" }, title: entry.row.title.toLowerCase().includes(needle) });
        }
      }
      for (const { row, text } of arca) if (text.includes(needle)) hits.push({ row, title: row.title.toLowerCase().includes(needle) });
      return hits.sort((a, b) => Number(b.title) - Number(a.title) || b.row.mtimeMs - a.row.mtimeMs).slice(0, SEARCH_LIMIT).map((h) => h.row);
    },
    async read(id: string): Promise<NoteDoc> {
      if (id.startsWith("arca:")) {
        const memory = (await readArcaMemories(options.memoriesPath)).find((m) => `arca:${m.id}` === id);
        if (!memory) throw new Error("note not found");
        await snapshot();
        const markdown = await fs.readFile(join(options.memoryRoot, "Recordings", `${fileKey(String(memory.id))}.md`), "utf8");
        return { path: id, markdown, mtimeMs: Date.parse(memory.ts) };
      }
      const local = id.startsWith("memory:");
      const root = local ? options.memoryRoot : (await connectedRoot(await detectVaults(options.configPath)))?.path;
      const clean = normalize(local ? id.slice("memory:".length) : id);
      if (!root || id.includes("\0") || isAbsolute(clean) || !/\.md$/i.test(clean) ||
          clean.split(sep).some((part) => part === ".." || part.startsWith("."))) throw new Error("note not found");
      const real = await fs.realpath(join(root, clean));
      const rootReal = await fs.realpath(root);
      if (!real.startsWith(rootReal + sep)) throw new Error("note not found");
      const stat = await fs.stat(real);
      if (!stat.isFile() || stat.size > MAX_READ_BYTES) throw new Error("note too large");
      return { path: id, markdown: await fs.readFile(real, "utf8"), mtimeMs: stat.mtimeMs };
    },
  };
}
