// Read-only, bounded parsers for local agent transcripts. This module never
// follows symlinks, and it intentionally exposes only user/assistant text.
import { lstat, readdir, readFile, open } from "node:fs/promises";
import { constants, type Dirent } from "node:fs";
import { basename, join } from "node:path";

export const SUPPORTED_SESSION_SOURCES = ["codex", "claude", "prime", "pickle"] as const;
export type SessionSource = typeof SUPPORTED_SESSION_SOURCES[number];
export type SessionSearchHit = { source: SessionSource; title: string; excerpt: string; date: string };

const MAX_FILES = 80;
const MAX_FILE_BYTES = 2_000_000;
const MAX_RESULTS = 50;
const MAX_EXCERPT = 800;
const MAX_DEPTH = 5;

type Message = { text: string; date: string };
type Log = { path: string; mtimeMs: number };

// Only the known transcript paths are eligible, including their parent directories.
async function folder(home: string, parts: string[]) {
  let path = home;
  for (const part of parts) {
    path = join(path, part);
    if (!(await lstat(path).catch(() => null))?.isDirectory()) return null;
  }
  return path;
}

async function filesBelow(root: string, files: Log[], depth = 0): Promise<void> {
  if (depth > MAX_DEPTH) return;
  let entries: Dirent<string>[];
  try { entries = await readdir(root, { withFileTypes: true }); } catch { return; }
  for (const entry of entries) {
    const path = join(root, entry.name);
    if (entry.isDirectory()) await filesBelow(path, files, depth + 1);
    else if (entry.isFile() && entry.name.endsWith(".jsonl")) {
      const stat = await lstat(path).catch(() => null);
      if (stat?.isFile()) files.push({ path, mtimeMs: stat.mtimeMs });
    }
  }
}

function text(value: unknown, source?: SessionSource): string {
  if (typeof value === "string") return value;
  if (!Array.isArray(value)) return "";
  return value.map(part => {
    if (typeof part === "string") return part;
    if (!part || typeof part !== "object") return "";
    const item = part as { type?: unknown; text?: unknown };
    return (item.type === "text" || (source === "codex" && (item.type === "input_text" || item.type === "output_text"))) && typeof item.text === "string" ? item.text : "";
  }).filter(Boolean).join("\n");
}

function asRecord(value: unknown, source: SessionSource): Message | null {
  if (!value || typeof value !== "object") return null;
  const row = value as { type?: unknown; timestamp?: unknown; message?: unknown; payload?: unknown; t?: unknown; v?: unknown };
  const container = source === "codex" ? (row.type === "response_item" ? row.payload : null)
    : source === "pickle" ? (row.t === "item" ? row.v : null) : row.message;
  if (!container || typeof container !== "object") return null;
  const message = container as { type?: unknown; role?: unknown; content?: unknown; text?: unknown; at?: unknown };
  if (source === "codex" && message.type !== "message") return null;
  if (message.role !== "user" && message.role !== "assistant") return null;
  const body = text(source === "pickle" ? message.text : message.content, source).replace(/\s+/g, " ").trim();
  if (!body) return null;
  const time = source === "pickle" && typeof message.at === "number" ? message.at * 1000
    : typeof row.timestamp === "string" ? Date.parse(row.timestamp) : NaN;
  return { text: body, date: Number.isFinite(new Date(time).getTime()) ? new Date(time).toISOString().slice(0, 10) : "" };
}

async function readRecords(file: string, source: SessionSource): Promise<Message[]> {
  try {
    const handle = await open(file, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    try {
      const stat = await handle.stat();
      if (!stat.isFile()) return [];
      const start = Math.max(0, stat.size - MAX_FILE_BYTES);
      const bytes = Buffer.alloc(stat.size - start);
      const { bytesRead } = await handle.read(bytes, 0, bytes.length, start);
      const lines = bytes.toString("utf8", 0, bytesRead).split("\n");
      if (start) lines.shift();
      return lines.reverse().flatMap(line => {
        if (!line.trim()) return [];
        try { const record = asRecord(JSON.parse(line), source); return record ? [record] : []; }
        catch { return []; }
      });
    } finally { await handle.close(); }
  } catch { return []; }
}

async function hits(source: SessionSource, file: string, query: string): Promise<SessionSearchHit[]> {
  const lower = query.toLocaleLowerCase();
  const title = basename(file).replace(/\.jsonl$/, "");
  return (await readRecords(file, source)).flatMap(record => {
    const at = record.text.toLocaleLowerCase().indexOf(lower);
    if (at < 0) return [];
    const start = Math.max(0, at - Math.floor(MAX_EXCERPT / 2));
    const excerpt = record.text.slice(start, start + MAX_EXCERPT);
    return [{ source, title, excerpt, date: record.date ?? "" }];
  });
}

async function boundedHits(files: Array<[SessionSource, string]>, query: string): Promise<SessionSearchHit[]> {
  const rows: SessionSearchHit[] = [];
  for (let index = 0; index < files.length && rows.length < MAX_RESULTS; index += 4) {
    const batch = await Promise.all(files.slice(index, index + 4).map(([source, file]) => hits(source, file, query)));
    for (const matches of batch) rows.push(...matches);
  }
  return rows.slice(0, MAX_RESULTS);
}

async function logs(home: string, source: SessionSource): Promise<Log[]> {
  if (source === "pickle") {
    const cache = await folder(home, ["Library", "Application Support", "openpickle", "cache"]);
    if (!cache) return [];
    try {
      const selected = join(cache, "room.json");
      const stat = await lstat(selected);
      if (!stat.isFile() || stat.size > 20_000) return [];
      const id = JSON.parse(await readFile(selected, "utf8"));
      if (typeof id !== "string" || !/^[a-zA-Z0-9_-]{1,160}$/.test(id)) return [];
      const path = join(cache, `room-${id}.jsonl`);
      const log = await lstat(path);
      return log.isFile() ? [{ path, mtimeMs: log.mtimeMs }] : [];
    } catch { return []; }
  }
  const roots = { codex: [".codex", "sessions"], claude: [".claude", "projects"], prime: [".prime", "agent", "sessions"] };
  const root = await folder(home, roots[source]);
  if (!root) return [];
  const files: Log[] = [];
  await filesBelow(root, files);
  return files.sort((a, b) => b.mtimeMs - a.mtimeMs).slice(0, MAX_FILES);
}

export async function searchSessions(home: string, query: string, sources: string[]): Promise<SessionSearchHit[]> {
  const enabled = SUPPORTED_SESSION_SOURCES.filter(source => sources.includes(source));
  const groups = await Promise.all(enabled.map(async source =>
    (await logs(home, source)).map(file => ({ ...file, source }))));
  const files = groups.flat().sort((a, b) => b.mtimeMs - a.mtimeMs);
  return boundedHits(files.map(file => [file.source, file.path]), query);
}
