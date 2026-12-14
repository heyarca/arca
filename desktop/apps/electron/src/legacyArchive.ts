import { randomUUID } from "node:crypto";
import { linkSync } from "node:fs";
import { lstat, mkdir, open, opendir, realpath, rm, rmdir, unlink } from "node:fs/promises";
import { isAbsolute, join, relative, sep } from "node:path";
import { assertFolder, digest, folder, isDigest, MANIFEST, readArchive, readReference, readSwiftCollections, streamAsset, type Archive, type Asset, type Folder } from "./legacyArchiveFormat";
import { swiftRecordingProjector, type SwiftRecording } from "./swiftArchiveRecording";
import type { LegacyArchiveBackup, LegacyArchiveMigration, LegacyArchiveSummary } from "../../desktop/src/data/legacyArchive";

const LIBRARY = "legacy-archives-v1";
const MAX_ARCHIVES = 128;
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

async function copyAsset(directory: Folder, asset: Asset, assets: Archive["assets"],
  to: string, lease: ArchiveLease) {
  const file = await open(to, "wx", 0o400);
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

    async migrateRecordings(lease: ArchiveLease, id: string, migrate: SwiftImport): Promise<LegacyArchiveMigration> {
      const { directory, archive } = await managed(lease, id);
      const result: LegacyArchiveMigration = {
        archiveId: id, added: 0, skipped: 0, withoutAudio: 0, failed: 0,
        retainedOnly: archive.summary.entryCount - archive.summary.recordingCount,
      };
      if (!archive.summary.recordingCount) return result;
      const project = swiftRecordingProjector(await readSwiftCollections(directory, archive), archive);
      for (const entry of archive.entries) {
        if (entry.kind !== "meeting") continue;
        await lease.recheck();
        try {
          const { recording, tracks } = project(entry.id);
          const saved = await migrate(lease, recording, tracks.map(({ channel, asset }) => ({
            channel, name: asset.name, size: asset.size,
            copyTo: path => copyAsset(directory, asset, archive.assets, path, lease),
          })));
          if (saved.alreadyImported) result.skipped++;
          else {
            result.added++;
            if (!saved.hasAudio) result.withoutAudio++;
          }
        } catch {
          // One unsupported record does not block the others. An owner change
          // still stops the batch instead of becoming a record failure.
          await lease.recheck();
          result.failed++;
        }
      }
      return result;
    },

    async listBackups(lease: ArchiveLease): Promise<LegacyArchiveBackup[]> {
      const target = await scope(lease, false);
      if (!target) return [];
      const backups: LegacyArchiveBackup[] = [];
      for (const id of await ids(target)) {
        lease.assertCurrent();
        const stats = await lstat(join(target.path, `${id}.ref`)).catch(error => {
          if (missing(error)) return null;
          throw error;
        });
        // The reference is published only after the bytes are retained. Saving
        // still validates the reference, manifest and files separately.
        if (stats?.isFile()) backups.push({ id, retainedAt: stats.mtimeMs });
      }
      await assertFolder(target);
      return backups.sort((a, b) => b.retainedAt - a.retainedAt || a.id.localeCompare(b.id));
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
