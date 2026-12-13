import { randomUUID } from "node:crypto";
import { createLegacyArchiveLibrary, type ArchiveLease, type ArchiveOwner, type InspectedArchive, type SwiftImport } from "./legacyArchive";
import { isDigest, isUUID } from "./legacyArchiveFormat";

type Dependencies = {
  library: ReturnType<typeof createLegacyArchiveLibrary>;
  runtimeOwner: () => ArchiveOwner | null;
  currentOwner: () => Promise<ArchiveOwner | null>;
  migrate?: SwiftImport;
};
type Pickers = {
  directory(purpose: "inspect" | "export"): Promise<string | null>;
  audio(name: string, extension: string): Promise<string | null>;
};

const matches = (left: ArchiveOwner | null, right: ArchiveOwner) =>
  left?.userId === right.userId && left.organizationId === right.organizationId;

export function createLegacyArchiveIpc({ library, runtimeOwner, currentOwner, migrate }: Dependencies) {
  let generation = 0;
  let ownerUpdates = 0;
  let busy = false;
  let review: { id: string; generation: number; owner: ArchiveOwner; inspected: InspectedArchive } | null = null;

  function beginOwnerUpdate() {
    generation++;
    ownerUpdates++;
    review = null;
    return () => { ownerUpdates--; };
  }

  async function run(trusted: () => void, pickers: Pickers, operation: unknown, ...args: unknown[]) {
    trusted();
    if (busy) throw new Error("Another Swift archive operation is in progress");
    busy = true;
    try {
      const owner = runtimeOwner();
      const active = generation;
      if (!owner) throw new Error("Swift archives require a linked private desktop profile");
      const assertCurrent = () => {
        trusted();
        if (ownerUpdates || active !== generation || !matches(runtimeOwner(), owner)) throw new Error("The active desktop profile changed");
      };
      const lease: ArchiveLease = {
        owner,
        assertCurrent,
        async recheck() {
          assertCurrent();
          if (!matches(await currentOwner(), owner)) throw new Error("The active desktop profile changed");
          assertCurrent();
        },
      };
      await lease.recheck();
      const [id, first, second] = args;
      async function handle() {
        switch (operation) {
          case "inspect": {
            review = null;
            const source = await pickers.directory("inspect");
            await lease.recheck();
            if (!source) return null;
            const inspected = await library.inspect(lease, source);
            await lease.recheck();
            const reviewId = randomUUID();
            review = { id: reviewId, generation: active, owner: lease.owner, inspected };
            return { ...inspected.summary, reviewId };
          }
          case "approve": {
            if (!review || id !== review.id || review.generation !== active || !matches(review.owner, lease.owner)) {
              throw new Error("Choose and review a Swift archive before importing it");
            }
            const { inspected } = review;
            review = null;
            return library.approve(lease, inspected);
          }
          case "discard":
            if (review && id === review.id) review = null;
            return undefined;
          case "list": return library.list(lease);
          case "search": {
            const offset = second ?? 0;
            if (!isDigest(id) || typeof first !== "string" || first.length > 512 || typeof offset !== "number" || !Number.isSafeInteger(offset) || offset < 0 || offset > 50_000) break;
            return library.search(lease, id, first, offset);
          }
          case "read":
            if (!isDigest(id) || !isUUID(first)) break;
            return library.read(lease, id, first);
          case "copyToLibrary":
            if (!isDigest(id) || !isUUID(first) || !migrate) break;
            return library.copyToLibrary(lease, id, first, migrate);
          case "saveAudio":
            if (!isDigest(id) || !isUUID(first) || !isUUID(second)) break;
            return library.saveAudio(lease, id, first, second, pickers.audio);
          case "exportOriginal":
            if (!isDigest(id)) break;
            return library.exportOriginal(lease, id, () => pickers.directory("export"));
        }
        throw new Error("Invalid Swift archive request");
      }
      const result = await handle();
      await lease.recheck();
      return result;
    } catch (error) {
      // Node filesystem errors include local paths. Do not send them to the renderer.
      const code = (error as NodeJS.ErrnoException).code;
      if (code === "EEXIST") throw new Error("A file or archive already exists at the chosen location");
      if (code === "ENOENT") throw new Error("The archive, an archive file, or the chosen folder is missing");
      if (code === "ENOSPC") throw new Error("There is not enough disk space for the Swift archive");
      if (code) throw new Error("Could not access the Swift archive or chosen location");
      throw error;
    } finally { busy = false; }
  }
  return { run, beginOwnerUpdate };
}
