import { randomUUID } from "node:crypto";
import { linkSync } from "node:fs";
import { mkdir, mkdtemp, open, opendir, realpath, rm, rmdir, unlink } from "node:fs/promises";
import { basename, dirname, extname, isAbsolute, join, relative, sep } from "node:path";
import { assertFolder, digest, folder, isDigest, MANIFEST, readArchive, readReference, readSwiftCollections, streamAsset, type Archive, type Asset, type Folder } from "./legacyArchiveFormat";
import { projectSwiftRecording, type SwiftRecording } from "./swiftArchiveRecording";
import type { LegacyArchiveItem, LegacyArchiveItemSummary, LegacyArchiveSummary } from "../../desktop/src/data/legacyArchive";

const LIBRARY = "legacy-archives-v1";
const MAX_ARCHIVES = 128;
const PAGE_SIZE = 50;
const REFERENCE = /^([a-f0-9]{64})\.ref$/;
const PAYLOAD = /^payload-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/;
const missing = (error: unknown) => (error as NodeJS.ErrnoException).code === "ENOENT";
const sameFolder = (left: Folder, right: Folder) => left.stats.dev === right.stats.dev && left.stats.ino === right.stats.ino;
const inside = (parent: string, child: string) => {
  const tail = relative(parent, child);
  return !isAbsolute(tail) && tail !== ".." && !tail.startsWith(`..${sep}`);
};

export type ArchiveOwner = { organizationId: string; userId: string };
export type ArchiveLease = {
  owner: ArchiveOwner;
  assertCurrent(): void;
  recheck(): Promise<void>;
};
export type SwiftImport = (lease: ArchiveLease, recording: SwiftRecording, audio: readonly {
  channel: string;
  name: string;
  size: number;
  copyTo(path: string): Promise<void>;
}[]) => Promise<{ id: string; alreadyImported: boolean; hasAudio: boolean }>;
export type InspectedArchive = { source: Folder; summary: LegacyArchiveSummary };
type Location = { directory: Folder; archive: Archive };
const byDate = (a: { createdAt: number; id: string }, b: { createdAt: number; id: string }) => b.createdAt - a.createdAt || a.id.localeCompare(b.id);

async function copyAsset(directory: Folder, asset: Asset, assets: Archive["assets"],
  to: string, lease: ArchiveLease, mode = 0o400) {
  const file = await open(to, "wx", mode);
  try {
    try {
      await streamAsset(directory, asset, assets, lease.assertCurrent, file);
      await file.sync();
    } finally { await file.close(); }
  } catch (error) {
    await unlink(to).catch(() => {});
    throw error;
  }
}

async function writeNew(path: string, bytes: Buffer) {
  const file = await open(path, "wx", 0o400);
  try {
    try { await file.writeFile(bytes); await file.sync(); }
    finally { await file.close(); }
  } catch (error) {
    await unlink(path).catch(() => {});
    throw error;
  }
}

async function verify(location: Location, lease: ArchiveLease, destination?: string, written?: string[]) {
  const members = new Set([MANIFEST, ...Array.from(location.archive.assets.values(), asset => asset.id)]);
  for await (const entry of await opendir(location.directory.path)) {
    if (!members.delete(entry.name)) throw new Error("Unexpected file in the Swift archive folder");
  }
  if (members.size) throw new Error("An archive file is missing");
  for (const asset of location.archive.assets.values()) {
    lease.assertCurrent();
    if (destination) {
      const path = join(destination, asset.id);
      await copyAsset(location.directory, asset, location.archive.assets, path, lease);
      written?.push(path);
    } else await streamAsset(location.directory, asset, location.archive.assets, lease.assertCurrent);
  }
  await assertFolder(location.directory);
}

function getEntry(archive: Archive, itemID: string) {
  const entry = archive.entries.find(candidate => candidate.id.toLowerCase() === itemID.toLowerCase());
  if (!entry) throw new Error("Swift archive item not found");
  return entry;
}

function itemSummary({ id, kind, title, createdAt }: LegacyArchiveItemSummary): LegacyArchiveItemSummary {
  return { id, kind, title, createdAt };
}

export function createLegacyArchiveLibrary(userData: string) {
  const libraryRoot = async () => join(await realpath(userData), LIBRARY);

  async function scope(lease: ArchiveLease, create: boolean) {
    const library = await libraryRoot();
    const hash = digest(Buffer.from(JSON.stringify([lease.owner.organizationId, lease.owner.userId]), "utf8"));
    const path = join(library, hash);
    if (create) {
      await mkdir(library, { mode: 0o700 }).catch(error => { if (error.code !== "EEXIST") throw error; });
      await folder(library);
      await mkdir(path, { mode: 0o700 }).catch(error => { if (error.code !== "EEXIST") throw error; });
    }
    try {
      await folder(library);
      const result = await folder(path);
      if (result.path !== path) throw new Error("Invalid archive library path");
      return result;
    } catch (error) { if (!create && missing(error)) return null; throw error; }
  }

  async function lookup(target: Folder, id: string): Promise<Location | null> {
    let payload: string;
    try { payload = await readReference(target, `${id}.ref`); }
    catch (error) { if (missing(error)) return null; throw error; }
    if (payload.length !== 44 || !PAYLOAD.test(payload)) throw new Error("Invalid managed Swift archive reference");
    const directory = await folder(join(target.path, payload));
    if (directory.path !== join(target.path, payload)) throw new Error("Invalid managed Swift archive path");
    return { directory, archive: await readArchive(directory, id) };
  }

  async function managed(lease: ArchiveLease, id: string) {
    if (!isDigest(id)) throw new Error("Invalid archive ID");
    const target = await scope(lease, false);
    const location = target && await lookup(target, id);
    if (!location) throw new Error("Swift archive not found in this profile");
    return location;
  }

  async function ids(target: Folder) {
    const result: string[] = [];
    for await (const entry of await opendir(target.path)) {
      const id = REFERENCE.exec(entry.name)?.[1];
      if (id) result.push(id);
      if (result.length > MAX_ARCHIVES) throw new Error("Archive library limit exceeded");
    }
    return result;
  }

  async function outsideLibrary(directory: string) {
    if (inside((await libraryRoot()).toLowerCase(), directory.toLowerCase())) throw new Error("Choose a folder outside the managed archive library");
  }

  return {
    async inspect(lease: ArchiveLease, path: string): Promise<InspectedArchive> {
      const source = await folder(path);
      await outsideLibrary(source.path);
      const archive = await readArchive(source);
      await verify({ directory: source, archive }, lease);
      return { source, summary: archive.summary };
    },

    async approve(lease: ArchiveLease, inspected: InspectedArchive) {
      const directory = await folder(inspected.source.path);
      if (!sameFolder(inspected.source, directory)) throw new Error("Reviewed Swift archive folder changed");
      const archive = await readArchive(directory, inspected.summary.id);
      const target = await scope(lease, true);
      if (!target) throw new Error("Archive library unavailable");
      const id = archive.summary.id;
      const already = await lookup(target, id);
      if (already) {
        await verify(already, lease);
        return { archive: archive.summary, alreadyImported: true };
      }
      if ((await ids(target)).length >= MAX_ARCHIVES) throw new Error("Archive library limit reached");
      const payload = `payload-${randomUUID()}`;
      const stage = join(target.path, payload);
      const reference = join(target.path, `.pending-${randomUUID()}`);
      await assertFolder(target);
      await mkdir(stage, { mode: 0o700 });
      let published = false;
      let referenceCreated = false;
      try {
        await verify({ directory, archive }, lease, stage);
        await writeNew(join(stage, MANIFEST), archive.bytes);
        const pointer = await open(reference, "wx", 0o400);
        referenceCreated = true;
        try { await pointer.writeFile(payload, "utf8"); await pointer.sync(); }
        finally { await pointer.close(); }
        await assertFolder(target);
        await lease.recheck();
        lease.assertCurrent();
        // Publish only after all members pass validation. link is atomic and
        // refuses to replace another import's reference, even across processes.
        try { linkSync(reference, join(target.path, `${id}.ref`)); }
        catch (error) {
          if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
          const winner = await lookup(target, id);
          if (!winner) throw new Error("Managed Swift archive changed during import");
          await verify(winner, lease);
          return { archive: archive.summary, alreadyImported: true };
        }
        published = true;
        return { archive: archive.summary, alreadyImported: false };
      } finally {
        if (referenceCreated) await unlink(reference).catch(() => {});
        if (!published) await rm(stage, { recursive: true, force: true }).catch(() => {});
      }
    },

    async list(lease: ArchiveLease): Promise<LegacyArchiveSummary[]> {
      const target = await scope(lease, false);
      if (!target) return [];
      const summaries: LegacyArchiveSummary[] = [];
      for (const id of await ids(target)) {
        lease.assertCurrent();
        const location = await lookup(target, id);
        if (location) summaries.push(location.archive.summary);
      }
      return summaries.sort(byDate);
    },

    async search(lease: ArchiveLease, id: string, query: string, offset: number) {
      const { archive } = await managed(lease, id);
      const keyword = query.trim().toLowerCase();
      const matches = archive.entries.filter(entry => !keyword || entry.title.toLowerCase().includes(keyword) || entry.text.toLowerCase().includes(keyword)).sort(byDate);
      const end = offset + PAGE_SIZE;
      return { items: matches.slice(offset, end).map(itemSummary), nextOffset: matches.length > end ? end : null };
    },

    async read(lease: ArchiveLease, id: string, itemID: string): Promise<LegacyArchiveItem> {
      const { archive } = await managed(lease, id);
      const entry = getEntry(archive, itemID);
      const audio = entry.files.flatMap(fileID => {
        const asset = archive.assets.get(fileID.toLowerCase());
        return asset?.kind === "audio" ? [{ id: asset.id, name: asset.name, size: asset.size }] : [];
      });
      return { ...itemSummary(entry), text: entry.text, audio };
    },

    async copyToLibrary(lease: ArchiveLease, id: string, itemID: string, migrate: SwiftImport) {
      const { directory, archive } = await managed(lease, id);
      if (getEntry(archive, itemID).kind !== "meeting") throw new Error("Only recordings can be copied into the Library");
      const { recording, tracks } = projectSwiftRecording(await readSwiftCollections(directory, archive), archive, itemID);
      await lease.recheck();
      return migrate(lease, recording, tracks.map(({ channel, asset }) => ({
        channel, name: asset.name, size: asset.size,
        copyTo: path => copyAsset(directory, asset, archive.assets, path, lease),
      })));
    },

    async saveAudio(lease: ArchiveLease, id: string, itemID: string, fileID: string,
      choose: (name: string, extension: string) => Promise<string | null>) {
      const { directory, archive } = await managed(lease, id);
      const entry = getEntry(archive, itemID);
      const asset = entry.files.some(id => id.toLowerCase() === fileID.toLowerCase()) && archive.assets.get(fileID.toLowerCase());
      if (!asset || asset.kind !== "audio") throw new Error("Original audio is not available for this item");
      const originalExtension = extname(asset.name).toLowerCase().slice(1);
      const extension = ["wav", "m4a", "mp3", "caf", "aif", "aiff", "aac", "flac", "ogg", "opus", "mp4"].includes(originalExtension)
        ? originalExtension : "audio";
      const stem = basename(asset.name, extname(asset.name)).replace(/[^\p{L}\p{N}_-]+/gu, "-").replace(/^-+|-+$/g, "");
      await lease.recheck();
      const path = await choose(`${Array.from(stem).slice(0, 48).join("") || "arca-audio"}.${extension}`, extension);
      await lease.recheck();
      if (!path) return "cancelled" as const;
      const name = basename(path);
      if (!isAbsolute(path) || extname(name).toLowerCase() !== `.${extension}`) throw new Error("Invalid audio copy destination");
      const parent = await folder(dirname(path));
      await outsideLibrary(parent.path);
      const scratch = await mkdtemp(join(parent.path, ".arca-audio-"));
      const staged = join(scratch, "audio");
      let copied = false;
      try {
        await copyAsset(directory, asset, archive.assets, staged, lease, 0o600);
        copied = true;
        await assertFolder(parent);
        await lease.recheck();
        lease.assertCurrent();
        linkSync(staged, join(parent.path, name));
        return "saved" as const;
      } finally {
        if (copied) await unlink(staged).catch(() => {});
        await rmdir(scratch).catch(() => {});
      }
    },

    async exportOriginal(lease: ArchiveLease, id: string, choose: () => Promise<string | null>) {
      const location = await managed(lease, id);
      await lease.recheck();
      const path = await choose();
      await lease.recheck();
      if (!path) return "cancelled" as const;
      const parent = await folder(path);
      await outsideLibrary(parent.path);
      const destination = join(parent.path, `Arca-Swift-${id}`);
      await mkdir(destination, { mode: 0o700 });
      let exported = false;
      const written: string[] = [];
      try {
        const output = await folder(destination);
        await verify(location, lease, output.path, written);
        const pending = join(output.path, `.manifest-${randomUUID()}`);
        await writeNew(pending, location.archive.bytes);
        written.push(pending);
        await assertFolder(output);
        await lease.recheck();
        lease.assertCurrent();
        // An absent manifest identifies an unfinished export. Never overwrite
        // an existing file or directory in the user's chosen location.
        linkSync(pending, join(output.path, MANIFEST));
        exported = true;
        await unlink(pending).catch(() => {});
        return "saved" as const;
      } finally {
        if (!exported) {
          for (const path of written) await unlink(path).catch(() => {});
          await rmdir(destination).catch(() => {});
        }
      }
    },
  };
}
