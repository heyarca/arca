import { createHash } from "node:crypto";
import { constants, type Stats } from "node:fs";
import { lstat, open, realpath, type FileHandle } from "node:fs/promises";
import { join } from "node:path";
import type { LegacyArchiveSummary } from "../../desktop/src/data/legacyArchive";

const MiB = 1024 * 1024;
const MAX_MANIFEST_BYTES = 64 * MiB;
const MAX_RECORDS_BYTES = 128 * MiB;
const MAX_FILE_BYTES = 4 * 1024 * MiB;
const MAX_TOTAL_BYTES = 32 * 1024 * MiB;
const MAX_MEMBERS = 50_000;
const CHUNK_BYTES = MiB;
export const MANIFEST = "manifest.json";
export const isUUID = (value: unknown): value is string => typeof value === "string" && value.length === 36 && /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(value);
export const isDigest = (value: unknown): value is string => typeof value === "string" && value.length === 64 && /^[a-f0-9]{64}$/.test(value);
export const digest = (bytes: Buffer) => createHash("sha256").update(bytes).digest("hex");

const kinds = ["meeting", "task", "chat", "memory", "proposal"] as const;
const fileKinds = ["records", "audio", "attachment", "projects"] as const;
export type Asset = { id: string; size: number; sha256: string; kind: (typeof fileKinds)[number]; name: string };
type Entry = { id: string; kind: (typeof kinds)[number]; title: string; createdAt: number; text: string; files: string[] };
export type Archive = { bytes: Buffer; summary: LegacyArchiveSummary; entries: Entry[]; assets: Map<string, Asset> };
export type Folder = { path: string; stats: Stats };

function invalid(message: string): never { throw new Error(`Invalid Swift archive: ${message}`); }
function object(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? value as Record<string, unknown> : invalid("expected an object");
}
function keys(value: Record<string, unknown>, allowed: readonly string[]) {
  if (Object.keys(value).some(key => !allowed.includes(key))) invalid("unexpected archive field");
}
function array(value: unknown, max = MAX_MEMBERS): unknown[] {
  return Array.isArray(value) && value.length <= max ? value : invalid("invalid or oversized list");
}
function string(value: unknown, max: number, empty = false): string {
  return typeof value === "string" && (empty || value.trim().length > 0) && value.length <= max
    ? value : invalid("invalid or oversized text");
}
function date(value: unknown): number {
  return typeof value === "number" && Math.abs(value) <= 8.64e15 ? value : invalid("invalid date");
}
function choices<T extends string>(value: unknown, allowed: readonly T[]): T {
  return allowed.find(option => option === value) ?? invalid("unknown record or file kind");
}
function json(bytes: Buffer): Record<string, unknown> {
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    const result: unknown = JSON.parse(text);
    // A re-exported original must not have a second meaning to a JSON decoder
    // that picks a different occurrence of a repeated key.
    const tokens = /[{}[\]"]/g;
    const stringTokens = /["\\]/g;
    const colon = /\s*:/y;
    const scopes: (Set<string> | null)[] = [];
    let match: RegExpExecArray | null;
    while ((match = tokens.exec(text))) {
      const token = match[0];
      if (token === "{") scopes.push(new Set());
      else if (token === "[") scopes.push(null);
      else if (token === "}" || token === "]") scopes.pop();
      else {
        stringTokens.lastIndex = tokens.lastIndex;
        let end = stringTokens.exec(text);
        while (end?.[0] === "\\") {
          stringTokens.lastIndex++;
          end = stringTokens.exec(text);
        }
        tokens.lastIndex = stringTokens.lastIndex;
        colon.lastIndex = tokens.lastIndex;
        if (colon.test(text)) {
          const scope = scopes.at(-1)!;
          const key = JSON.parse(text.slice(match.index, tokens.lastIndex)) as string;
          if (scope.has(key)) invalid("duplicate JSON key");
          scope.add(key);
        }
      }
      if (scopes.length > 100) invalid("JSON nesting is too deep");
    }
    return object(result);
  } catch { return invalid("unreadable JSON"); }
}
function uniqueID(value: unknown, seen: Set<string>): string {
  if (!isUUID(value) || seen.has(value.toLowerCase())) invalid("invalid or duplicate ID");
  seen.add(value.toLowerCase());
  return value;
}

export function parseArchive(bytes: Buffer): Archive {
  const doc = json(bytes);
  if (doc.schema !== 1 || doc.source !== "swiftMac") invalid("unsupported archive format");
  keys(doc, ["schema", "source", "account", "createdAt", "entries", "files", "dispositions"]);
  const account = object(doc.account);
  keys(account, ["id", "name", "email"]);
  const ids = new Set<string>();
  let total = 0;
  let records = 0;
  let projects = 0;
  const assets = new Map<string, Asset>();
  for (const raw of array(doc.files)) {
    const asset = object(raw);
    keys(asset, ["id", "size", "sha256", "kind", "name"]);
    const id = uniqueID(asset.id, ids);
    const kind = choices(asset.kind, fileKinds);
    const name = string(asset.name, 512);
    if ([...name].some(char => char === "/" || char === "\\" || char.charCodeAt(0) < 32 || char.charCodeAt(0) === 127) ||
      /^[a-z]:/i.test(name) || name === "." || name === "..") invalid("suspicious file name");
    const max = kind === "records" ? MAX_RECORDS_BYTES : kind === "projects" ? MAX_MANIFEST_BYTES : MAX_FILE_BYTES;
    if (typeof asset.size !== "number" || !Number.isSafeInteger(asset.size) || asset.size < 0 || asset.size > max || !isDigest(asset.sha256)) {
      invalid("invalid file size or SHA-256");
    }
    if (kind === "records") records++;
    if (kind === "projects" && ++projects > 1) invalid("only one projects file is allowed");
    total += asset.size;
    if (total > MAX_TOTAL_BYTES) invalid("archive exceeds the size limit");
    assets.set(id.toLowerCase(), { id, kind, name, size: asset.size, sha256: asset.sha256 });
  }
  if (records !== 1) invalid("one records file is required");
  const entries = array(doc.entries).map(raw => {
    const entry = object(raw);
    keys(entry, ["id", "kind", "title", "text", "createdAt", "files"]);
    const refs = new Set<string>();
    const files = array(entry.files).map(file => {
      const id = uniqueID(file, refs);
      const asset = assets.get(id.toLowerCase());
      if (asset?.kind !== "audio" && asset?.kind !== "attachment") invalid("unknown item file");
      return asset.id;
    });
    return { id: uniqueID(entry.id, ids), kind: choices(entry.kind, kinds), title: string(entry.title, 4096, true),
      text: string(entry.text, 4 * MiB, true), createdAt: date(entry.createdAt), files };
  });
  const collections = new Set<string>();
  const dispositions = array(doc.dispositions, 256).map(raw => {
    const disposition = object(raw);
    keys(disposition, ["collection", "mode", "reason"]);
    const collection = string(disposition.collection, 256);
    if (collections.has(collection)) invalid("duplicate collection disposition");
    collections.add(collection);
    return { collection, mode: choices(disposition.mode, ["archive", "exclude"] as const), reason: string(disposition.reason, 4096) };
  });
  return { bytes, entries, assets, summary: {
    id: digest(bytes), account: { id: string(account.id, 1024), name: string(account.name, 1024, true),
      ...(account.email === undefined ? {} : { email: string(account.email, 1024, true) }) }, createdAt: date(doc.createdAt),
    entryCount: entries.length, recordingCount: entries.filter(entry => entry.kind === "meeting").length, fileCount: assets.size, byteCount: total + bytes.length, dispositions,
  } };
}

function checkRecords(bytes: Buffer, assets: Archive["assets"]) {
  const doc = json(bytes);
  if (doc.schema !== 1) invalid("unsupported records format");
  keys(doc, ["schema", "collections"]);
  const collections = object(doc.collections);
  const names = ["RecordingSession", "AudioAsset", "StoredSegment", "SpeakerRecord", "SessionNote", "TodoTask",
    "TaskStep", "ChatLogEntry", "MemoryFact", "ReplyProposal", "ActionProposal"] as const;
  keys(collections, names);
  const ids = new Set<string>();
  const rows = Object.fromEntries(names.map(name => {
    const collection = collections[name];
    if (!Array.isArray(collection)) invalid("missing or invalid records collection");
    return [name, collection.map(raw => {
      const row = object(raw);
      return { ...row, id: uniqueID(row.id, ids).toLowerCase() };
    })];
  })) as Record<(typeof names)[number], (Record<string, unknown> & { id: string })[]>;
  const usedFiles = new Set<string>();
  function asset(reference: unknown, kind: Asset["kind"]) {
    if (reference == null) return null;
    if (!isUUID(reference)) invalid("unknown logical record file");
    const id = reference.toLowerCase();
    if (assets.get(id)?.kind !== kind) invalid("unknown logical record file");
    usedFiles.add(id);
    return id;
  }
  function finite(value: unknown): void {
    if (typeof value === "number" && !Number.isFinite(value)) invalid("nonfinite records value");
    if (value !== null && typeof value === "object") {
      for (const item of Object.values(value)) finite(item);
    }
  }
  finite(collections);
  function safeRelativePath(value: unknown, single = false) {
    const path = string(value, 4096);
    const parts = path.split("/");
    if ((single && parts.length !== 1) || path.includes("\\") || path.includes(":") || path.includes("\0") ||
      parts.some(part => !part || part.startsWith("."))) invalid("suspicious records path");
    return path;
  }
  function relation(ref: unknown, targets: Set<string>) {
    if (!isUUID(ref) || !targets.has(ref.toLowerCase())) invalid("unknown logical record relation");
  }
  const audio = new Set(rows.AudioAsset.map(row => row.id));
  const segments = new Set(rows.StoredSegment.map(row => row.id));
  const notes = new Set(rows.SessionNote.map(row => row.id));
  const speakers = new Set(rows.SpeakerRecord.map(row => row.id));
  for (const row of rows.RecordingSession) {
    safeRelativePath(row.directoryName, true);
    if (!Array.isArray(row.audioAssetIDs) || !Array.isArray(row.segmentIDs)) invalid("missing logical record relations");
    for (const id of row.audioAssetIDs) relation(id, audio);
    for (const id of row.segmentIDs) relation(id, segments);
    if (row.noteID != null) relation(row.noteID, notes);
  }
  for (const row of rows.StoredSegment) if (row.speakerID != null) relation(row.speakerID, speakers);
  const knownAudio = new Map<string, string | null>();
  for (const row of rows.AudioAsset) {
    const path = safeRelativePath(row.relativePath);
    const file = asset(row.fileID, "audio");
    if (knownAudio.has(path) && knownAudio.get(path) !== file) invalid("conflicting audio files at the same path");
    knownAudio.set(path, file);
    if (file === null) string(row.missingReason, 4096);
    else if (row.missingReason != null) invalid("conflicting audio availability");
  }
  for (const row of rows.ChatLogEntry) asset(row.imageFileID, "attachment");
  for (const row of rows.ReplyProposal) {
    const file = asset(row.attachmentFileID, "attachment");
    if (file !== null && (typeof row.attachmentPath !== "string" || row.missingAttachmentReason != null)) invalid("conflicting attachment availability");
    if (file === null && row.attachmentPath != null) string(row.missingAttachmentReason, 4096);
  }
  if ([...assets].some(([id, file]) => (file.kind === "audio" || file.kind === "attachment") && !usedFiles.has(id))) {
    invalid("file not linked by any logical record");
  }
}

function checkProjects(bytes: Buffer) {
  const projects = json(bytes);
  for (const field of ["projects", "placements", "titles"]) {
    if (projects[field] != null) for (const row of Object.values(object(projects[field]))) object(row);
  }
}

const same = (left: Stats, right: Stats) => left.ino === right.ino && left.dev === right.dev;

export async function folder(path: string): Promise<Folder> {
  const stats = await lstat(path);
  if (!stats.isDirectory()) invalid("not a regular directory");
  const canonical = await realpath(path);
  if (!same(stats, await lstat(canonical))) invalid("directory changed");
  return { path: canonical, stats };
}

export async function assertFolder(value: Folder): Promise<void> {
  if (!same(value.stats, await lstat(value.path)) || await realpath(value.path) !== value.path) invalid("directory changed");
}

async function regular(dir: Folder, name: string, allowLinked = false) {
  await assertFolder(dir);
  const path = join(dir.path, name);
  const before = await lstat(path);
  if (!before.isFile() || (!allowLinked && before.nlink !== 1)) invalid("not a regular archive file");
  const handle = await open(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    const stats = await handle.stat();
    if (!same(stats, before) || !stats.isFile() || (!allowLinked && stats.nlink !== 1)) invalid("file changed");
    await assertFolder(dir);
    return { handle, stats };
  } catch (error) { await handle.close(); throw error; }
}

async function readBytes(dir: Folder, name: string, max: number, allowLinked = false): Promise<Buffer> {
  const { handle, stats } = await regular(dir, name, allowLinked);
  try {
    if (stats.size > max) invalid("file exceeds the size limit");
    const bytes = Buffer.alloc(stats.size);
    let offset = 0;
    while (offset < bytes.length) {
      const { bytesRead } = await handle.read(bytes, offset, bytes.length - offset, offset);
      if (!bytesRead) invalid("file was truncated");
      offset += bytesRead;
    }
    const after = await handle.stat();
    if (after.size !== stats.size || after.ctimeMs !== stats.ctimeMs) invalid("file changed");
    return bytes;
  } finally { await handle.close(); }
}

export async function readArchive(dir: Folder, expected?: string): Promise<Archive> {
  const bytes = await readBytes(dir, MANIFEST, MAX_MANIFEST_BYTES);
  if (expected !== undefined && digest(bytes) !== expected) invalid("reviewed or managed manifest changed");
  return parseArchive(bytes);
}

export async function readSwiftCollections(dir: Folder, archive: Archive) {
  const records = [...archive.assets.values()].find(asset => asset.kind === "records");
  if (!records) return invalid("records are missing");
  const bytes = await readBytes(dir, records.id, MAX_RECORDS_BYTES);
  if (bytes.length !== records.size || digest(bytes) !== records.sha256) invalid("file hash mismatch");
  return object(json(bytes).collections);
}

export async function readReference(dir: Folder, name: string): Promise<string> {
  return (await readBytes(dir, name, 64, true)).toString("utf8");
}

export async function streamAsset(dir: Folder, asset: Asset, assets: Archive["assets"], assertCurrent: () => void, output?: FileHandle): Promise<void> {
  const { handle, stats } = await regular(dir, asset.id);
  try {
    if (stats.size !== asset.size) invalid("file size mismatch");
    const hash = createHash("sha256");
    const structured = asset.kind === "records" || asset.kind === "projects" ? Buffer.alloc(asset.size) : undefined;
    const chunk = Buffer.alloc(Math.min(CHUNK_BYTES, asset.size));
    let offset = 0;
    while (offset < asset.size) {
      assertCurrent();
      const { bytesRead } = await handle.read(chunk, 0, Math.min(chunk.length, asset.size - offset), offset);
      if (!bytesRead) invalid("file was truncated");
      const bytes = chunk.subarray(0, bytesRead);
      hash.update(bytes);
      if (structured) bytes.copy(structured, offset);
      if (output) {
        let written = 0;
        while (written < bytesRead) {
          const count = (await output.write(bytes, written, bytesRead - written, offset + written)).bytesWritten;
          if (count === 0) throw new Error("Could not write the Swift archive copy");
          written += count;
        }
      }
      offset += bytesRead;
    }
    const after = await handle.stat();
    if (after.size !== asset.size || after.ctimeMs !== stats.ctimeMs || hash.digest("hex") !== asset.sha256) invalid("file hash mismatch");
    if (structured && asset.kind === "records") checkRecords(structured, assets);
    if (structured && asset.kind === "projects") checkProjects(structured);
  } finally { await handle.close(); }
}
