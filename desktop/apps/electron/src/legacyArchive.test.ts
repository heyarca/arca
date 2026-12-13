import { link, mkdir, mkdtemp, readFile, readdir, rm, symlink, unlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createLegacyArchiveLibrary, type SwiftImport } from "./legacyArchive";
import { digest } from "./legacyArchiveFormat";
import { createLegacyArchiveIpc } from "./legacyArchiveIpc";
import type { LegacyArchiveReview } from "../../desktop/src/data/legacyArchive";

const RECORD = "11111111-1111-4111-A111-111111111111";
const AUDIO = "22222222-2222-4222-A222-222222222222";
const ATTACHMENT = "33333333-3333-4333-A333-333333333333";
const ITEM = "44444444-4444-4444-A444-444444444444";
const OTHER = "55555555-5555-4555-A555-555555555555";
const sample = Buffer.alloc(2 * 1024 * 1024 + 3, 0x35);
const attachment = Buffer.from("Attachment is not playable audio");
const collections = {
  RecordingSession: [{ id: ITEM, title: "Stored meeting", directoryName: "meeting", createdAt: 12.345, duration: 4.25,
    audioAssetIDs: [AUDIO], segmentIDs: [], noteID: "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa" }],
  AudioAsset: [{ id: AUDIO, channelRaw: "mic", relativePath: "meeting/Original.m4a", fileID: AUDIO.toLowerCase() }],
  StoredSegment: [], SpeakerRecord: [], SessionNote: [{ id: "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa",
    roughMarkdown: "# Swift draft\nOriginal notes", summaryMarkdown: "Original summary",
    decisionsJSON: Buffer.from(JSON.stringify(["Decision only"])).toString("base64") }],
  TodoTask: [], TaskStep: [], ChatLogEntry: [], MemoryFact: [],
  ReplyProposal: [{ id: OTHER, attachmentFileID: ATTACHMENT, attachmentPath: "fixture.pdf" }], ActionProposal: [],
};
const rows = (collections: object) => Buffer.from(JSON.stringify({ schema: 1, collections }));
const records = rows(collections);

function member(id: string, kind: string, name: string, value: Buffer) {
  return { id, name, kind, size: value.length, sha256: digest(value) };
}

function fixture() {
  return {
    schema: 1, source: "swiftMac", account: { id: "swift-only", name: "Swift Fixture", email: "fixture@example.test" }, createdAt: 123,
    entries: [
      { id: ITEM, title: "Meeting title", text: "Synthetic transcript with a FINDME keyword.\n[]{}\\\"", kind: "meeting", createdAt: 22, files: [AUDIO.toLowerCase(), ATTACHMENT] },
      { id: OTHER, title: "A task", text: "Plain task text", kind: "task", createdAt: 40, files: [] },
    ],
    files: [member(RECORD, "records", "records.json", records), member(AUDIO, "audio", "Original.m4a", sample),
      member(ATTACHMENT, "attachment", "ideas.txt", attachment)],
    dispositions: [{ collection: "Device credentials", mode: "exclude", reason: "Never exported" }],
  };
}

let base: string;
let source: string;
let profile: string;
let downloads: string;
const manifest = (text: unknown) => writeFile(join(source, "manifest.json"), JSON.stringify(text, null, 2));

beforeEach(async () => {
  base = await mkdtemp(join(tmpdir(), "arca-swift-fixture-"));
  source = join(base, "swift");
  downloads = join(base, "copies");
  profile = join(base, "electron-profile");
  await Promise.all([mkdir(source), mkdir(downloads), mkdir(profile)]);
  await Promise.all([manifest(fixture()), writeFile(join(source, RECORD), records), writeFile(join(source, AUDIO), sample),
    writeFile(join(source, ATTACHMENT), attachment)]);
});
afterEach(async () => { await rm(base, { recursive: true, force: true }); });

function controller(migrate?: SwiftImport) {
  const A = { organizationId: "org-a", userId: "user-a" };
  const config = { active: A, runtime: A, trusted: true };
  const pickers = {
    directory: vi.fn(async (purpose: "inspect" | "export"): Promise<string | null> => purpose === "inspect" ? source : downloads),
    audio: vi.fn(async (): Promise<string | null> => join(downloads, "chosen.m4a")),
  };
  const ipc = createLegacyArchiveIpc({ library: createLegacyArchiveLibrary(profile), runtimeOwner: () => config.runtime, currentOwner: async () => config.active, migrate });
  const run = (operation: unknown, ...args: unknown[]) => ipc.run(() => {
    if (!config.trusted) throw new Error("unknown caller");
  }, pickers, operation, ...args);
  const inspect = () => run("inspect") as Promise<LegacyArchiveReview>;
  return { config, pickers, run, inspect, ipc };
}

const swiftFixture = process.env.ARCA_TEST_HANDOFF_INPUT;
const swiftReturn = process.env.ARCA_TEST_HANDOFF_RETURN;

it.runIf(swiftFixture || swiftReturn)("round-trips the synthetic fixture produced by Swift", async () => {
  if (!swiftFixture || !swiftReturn) throw new Error("Set both synthetic handoff paths");
  const { config, pickers, run, inspect } = controller();
  pickers.directory.mockImplementation(async purpose => purpose === "inspect" ? swiftFixture : swiftReturn);
  pickers.audio.mockResolvedValue(join(downloads, "actual.caf"));
  const review = await inspect();
  expect(review).toMatchObject({ account: { id: "fixture" }, entryCount: 6, fileCount: 5 });
  expect(review.dispositions.find(d => d.collection === "Audio and attachments")?.reason).toContain("2 audio files");
  expect(await run("list")).toEqual([]);
  expect(await run("approve", review.reviewId)).toMatchObject({ alreadyImported: false });
  expect(await run("approve", (await inspect()).reviewId)).toMatchObject({ alreadyImported: true });
  const result = await run("search", review.id, "Synthetic meeting", 0) as Awaited<ReturnType<ReturnType<typeof createLegacyArchiveLibrary>["search"]>>;
  expect(result.items).toHaveLength(1);
  const [first] = result.items;
  if (!first) throw new Error("Synthetic meeting is missing");
  const item = await run("read", review.id, first.id) as Awaited<ReturnType<ReturnType<typeof createLegacyArchiveLibrary>["read"]>>;
  expect(item.audio).toHaveLength(1);
  const [audio] = item.audio;
  if (!audio) throw new Error("Synthetic audio is missing");
  const copy = () => run("saveAudio", review.id, item.id, audio.id);
  expect(await copy()).toBe("saved");
  expect(await readFile(join(downloads, "actual.caf"))).toEqual(await readFile(join(swiftFixture, audio.id)));
  await expect(copy()).rejects.toThrow();
  expect(await run("exportOriginal", review.id)).toBe("saved");
  await expect(run("exportOriginal", review.id)).rejects.toThrow();
  const exported = join(swiftReturn, `Arca-Swift-${review.id}`);
  const filenames = (await readdir(swiftFixture)).sort();
  expect((await readdir(exported)).sort()).toEqual(filenames);
  for (const name of filenames) expect(await readFile(join(exported, name))).toEqual(await readFile(join(swiftFixture, name)));
  config.active = config.runtime = { ...config.active, userId: "another-user" };
  expect(await run("list")).toEqual([]);
});

describe("Swift archive handoff", () => {
  it("copies only a meeting from an approved archive, using verified typed records and audio", async () => {
    const calls: Parameters<SwiftImport>[1][] = [];
    const copied = join(downloads, "stage.wav");
    const { inspect, run } = controller(async (lease, recording, tracks) => {
      await lease.recheck();
      calls.push(recording);
      const [first] = tracks;
      if (!first) throw new Error("missing test track");
      await first.copyTo(copied);
      return { id: ITEM, alreadyImported: false, hasAudio: true };
    });
    const review = await inspect();
    await expect(run("copyToLibrary", review.id, ITEM)).rejects.toThrow("not found");
    expect(calls).toEqual([]);
    await run("approve", review.reviewId);
    await expect(run("copyToLibrary", review.id, OTHER)).rejects.toThrow("Only recordings");
    expect(await run("copyToLibrary", review.id, ITEM)).toEqual({ id: ITEM, alreadyImported: false, hasAudio: true });
    expect(calls).toEqual([{ sourceKey: digest(Buffer.from(JSON.stringify(["swift-only", "meeting"]))),
      title: "Stored meeting", createdAt: 12, durationMs: 4250, roughDraft: "# Swift draft\nOriginal notes", summary: "Original summary",
      topics: [], decisions: ["Decision only"], segments: [] }]);
    expect((await readFile(copied)).equals(sample)).toBe(true);
  });
  it("requires separate review and imports idempotently without modifying the source", async () => {
    const { inspect, run } = controller();
    await expect(run("approve", ITEM)).rejects.toThrow("Choose and review");
    const review = await inspect();
    expect(review).toMatchObject({ account: { id: "swift-only" }, entryCount: 2, fileCount: 3 });
    expect(await readdir(profile)).toEqual([]);
    expect(await run("list")).toEqual([]);
    expect(await run("approve", review.reviewId)).toMatchObject({ alreadyImported: false, archive: { id: review.id } });
    await expect(run("approve", review.reviewId)).rejects.toThrow("Choose and review");
    expect(await run("approve", (await inspect()).reviewId)).toMatchObject({ alreadyImported: true });
    expect(await run("list")).toMatchObject([{ id: review.id }]);
    expect((await readFile(join(source, AUDIO))).equals(sample)).toBe(true);
  });

  it("lists and searches plain text, saves only attached original audio, and exports identical original bytes", async () => {
    const { inspect, run, pickers } = controller();
    const { id, reviewId } = await inspect();
    await run("approve", reviewId);
    expect(await run("search", id, "")).toEqual({ items: [expect.objectContaining({ id: OTHER }), expect.objectContaining({ id: ITEM })], nextOffset: null });
    expect(await run("search", id, "findme")).toMatchObject({ items: [{ id: ITEM }], nextOffset: null });
    expect(await run("read", id, ITEM)).toEqual({ id: ITEM, kind: "meeting", title: "Meeting title", createdAt: 22,
      text: fixture().entries[0]!.text, audio: [{ id: AUDIO, name: "Original.m4a", size: sample.length }] });
    await expect(run("saveAudio", id, ITEM, ATTACHMENT)).rejects.toThrow("Original audio is not available");
    await expect(run("saveAudio", id, OTHER, AUDIO)).rejects.toThrow("Original audio is not available");
    expect(pickers.audio).not.toHaveBeenCalled();
    await expect(run("saveAudio", id, ITEM, AUDIO)).resolves.toBe("saved");
    expect((await readFile(join(downloads, "chosen.m4a"))).equals(sample)).toBe(true);
    await writeFile(join(downloads, "chosen.m4a"), "existing");
    await expect(run("saveAudio", id, ITEM, AUDIO)).rejects.toThrow("already exists");
    expect(await readFile(join(downloads, "chosen.m4a"), "utf8")).toBe("existing");
    await expect(run("exportOriginal", id)).resolves.toBe("saved");
    const original = join(downloads, `Arca-Swift-${id}`);
    const expectedFiles = (await readdir(source)).sort();
    expect((await readdir(original)).sort()).toEqual(expectedFiles);
    for (const name of expectedFiles) expect((await readFile(join(original, name))).equals(await readFile(join(source, name)))).toBe(true);
    pickers.directory.mockResolvedValueOnce(original);
    expect((await inspect()).id).toBe(id);
    await expect(run("exportOriginal", id)).rejects.toThrow("already exists");
  });

  it("binds inspection to one linked profile and does not reveal old data on either user or organization changes", async () => {
    const { inspect, run, config, ipc, pickers } = controller();
    config.trusted = false;
    await expect(inspect()).rejects.toThrow("unknown caller");
    expect(pickers.directory).not.toHaveBeenCalled();
    config.trusted = true;
    const old = config.active;
    const review = await inspect();
    const finish = ipc.beginOwnerUpdate();
    await expect(run("approve", review.reviewId)).rejects.toThrow("profile changed");
    finish();
    await expect(run("approve", review.reviewId)).rejects.toThrow("Choose and review");
    await run("approve", (await inspect()).reviewId);
    for (const next of [{ ...old, userId: "user-b" }, { ...old, organizationId: "org-b" }]) {
      config.active = next;
      await expect(run("list")).rejects.toThrow("profile changed");
      config.runtime = next;
      expect(await run("list")).toEqual([]);
      await expect(run("read", review.id, ITEM)).rejects.toThrow("not found in this profile");
      config.runtime = old;
    }
    config.active = old;
    expect(await run("list")).toMatchObject([{ id: review.id }]);
    pickers.audio.mockImplementationOnce(async () => {
      config.active = { ...old, organizationId: "org-b" };
      return join(downloads, "stale.m4a");
    });
    await expect(run("saveAudio", review.id, ITEM, AUDIO)).rejects.toThrow("profile changed");
    expect(await readdir(downloads)).toEqual([]);
  });

  it("discards review, ignores a renderer path, and performs no import on cancel", async () => {
    const { inspect, run, pickers } = controller();
    const { reviewId } = await inspect();
    await run("discard", reviewId);
    await expect(run("approve", reviewId)).rejects.toThrow("Choose and review");
    pickers.directory.mockResolvedValueOnce(null);
    await expect(run("inspect", source)).resolves.toBeNull();
    expect(await readdir(profile)).toEqual([]);
  });

  it("requires the v1 collection set and rejects broken row relationships", async () => {
    const { inspect } = controller();
    const setRecords = async (value: object) => {
      const bytes = rows(value);
      const original = fixture();
      await writeFile(join(source, RECORD), bytes);
      await manifest({ ...original, files: original.files.map(file => file.id === RECORD ? member(RECORD, "records", "records.json", bytes) : file) });
    };
    await setRecords({ AudioAsset: collections.AudioAsset });
    await expect(inspect()).rejects.toThrow("missing or invalid records collection");
    await setRecords({ ...collections, RecordingSession: collections.RecordingSession.map(row => ({ ...row, audioAssetIDs: [OTHER] })) });
    await expect(inspect()).rejects.toThrow("unknown logical record relation");
  });

  it("rejects replacement bytes after review without publishing an archive", async () => {
    const { inspect, run } = controller();
    const { reviewId } = await inspect();
    await writeFile(join(source, AUDIO), Buffer.alloc(sample.length, 3));
    await expect(run("approve", reviewId)).rejects.toThrow("file hash mismatch");
    expect(await run("list")).toEqual([]);
  });

  it("refuses corrupt managed bytes and leaves no partial audio or archive export", async () => {
    const { inspect, run } = controller();
    const { id, reviewId } = await inspect();
    await run("approve", reviewId);
    const library = join(profile, "legacy-archives-v1");
    const [scope] = await readdir(library);
    const archiveRoot = join(library, scope!);
    const payload = await readFile(join(archiveRoot, `${id}.ref`), "utf8");
    await unlink(join(archiveRoot, payload, AUDIO));
    await writeFile(join(archiveRoot, payload, AUDIO), Buffer.alloc(sample.length, 4));
    await expect(run("exportOriginal", id)).rejects.toThrow("file hash mismatch");
    await expect(run("saveAudio", id, ITEM, AUDIO)).rejects.toThrow("file hash mismatch");
    expect(await readdir(downloads)).toEqual([]);
  });

  it("rejects missing members and symlinked or hardlinked files", async () => {
    const { inspect } = controller();
    const path = join(source, AUDIO);
    await unlink(path);
    await expect(inspect()).rejects.toThrow("missing");
    const outside = join(base, "outside.m4a");
    await writeFile(outside, sample);
    await symlink(outside, path);
    await expect(inspect()).rejects.toThrow("not a regular archive file");
    await unlink(path);
    await link(outside, path);
    await expect(inspect()).rejects.toThrow("not a regular archive file");
  });

  it("preserves a projects sidecar and an explicit missing audio record, not an empty file ID", async () => {
    const { inspect, run } = controller();
    const projectsID = "66666666-6666-4666-A666-666666666666";
    const projects = Buffer.from('{"projects":{},"placements":{},"titles":{}}');
    const withMissing = (fileID: string | null) => rows({ ...collections, RecordingSession: [], ReplyProposal: [], AudioAsset: [
      { id: OTHER, relativePath: "sessions/missing.m4a", fileID, missingReason: "Local source not present" },
    ] });
    const src = fixture();
    const doc = (bytes: Buffer) => ({ ...src, entries: [], files: [member(RECORD, "records", "records.json", bytes),
      member(projectsID, "projects", "projects.json", projects)] });
    await Promise.all([unlink(join(source, AUDIO)), unlink(join(source, ATTACHMENT)), writeFile(join(source, projectsID), projects)]);
    const empty = withMissing("");
    await Promise.all([writeFile(join(source, RECORD), empty), manifest(doc(empty))]);
    await expect(inspect()).rejects.toThrow("unknown logical record file");
    const missing = withMissing(null);
    await Promise.all([writeFile(join(source, RECORD), missing), manifest(doc(missing))]);
    const { id, reviewId } = await inspect();
    await run("approve", reviewId);
    await run("exportOriginal", id);
    const copy = join(downloads, `Arca-Swift-${id}`);
    expect((await readFile(join(copy, projectsID))).equals(projects)).toBe(true);
    expect((await readFile(join(copy, RECORD))).equals(missing)).toBe(true);
    await manifest({ ...doc(missing), entries: [{ ...src.entries[0], files: [projectsID] }] });
    await expect(inspect()).rejects.toThrow("unknown item file");
  });

  it("checks format, IDs, referenced members, sizes, paths, nonfinite dates, and duplicate keys", async () => {
    const { inspect } = controller();
    const content = fixture();
    await manifest({ ...content, schema: 2 });
    await expect(inspect()).rejects.toThrow("unsupported archive format");
    await manifest({ ...content, entries: [content.entries[0], { ...content.entries[0], id: ITEM.toLowerCase() }] });
    await expect(inspect()).rejects.toThrow("duplicate ID");
    await manifest({ ...content, entries: [{ ...content.entries[0], files: [RECORD] }] });
    await expect(inspect()).rejects.toThrow("unknown item file");
    await manifest({ ...content, files: [{ ...content.files[0], size: 5 * 1024 ** 3 }] });
    await expect(inspect()).rejects.toThrow("invalid file size");
    await manifest({ ...content, files: [{ ...content.files[0], name: "../records.json" }] });
    await expect(inspect()).rejects.toThrow("suspicious file name");
    await writeFile(join(source, "manifest.json"), JSON.stringify(content).replace('"createdAt":123', '"createdAt":1e400'));
    await expect(inspect()).rejects.toThrow("invalid date");
    await writeFile(join(source, "manifest.json"), JSON.stringify(content).replace('"schema":1', '"schema":2,"\\u0073chema":1'));
    await expect(inspect()).rejects.toThrow("unreadable JSON");
    const fakeRecords = Buffer.from(records.toString().replace('"createdAt":12.345', '"createdAt":1e400'));
    await writeFile(join(source, RECORD), fakeRecords);
    await manifest({ ...content, files: [member(RECORD, "records", "records.json", fakeRecords), ...content.files.slice(1)] });
    await expect(inspect()).rejects.toThrow("nonfinite records value");
  });
});
