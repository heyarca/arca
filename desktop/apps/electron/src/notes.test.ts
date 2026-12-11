import { existsSync, readFileSync, readdirSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { classifyNote, createNotesService, detectVaults, parseFrontmatter, skipFolder } from "./notes";

// Synthetic fixtures only: no real vault content is ever read by these tests.
let dir: string;
beforeEach(() => { dir = mkdtempSync(join(tmpdir(), "arca-notes-")); });
afterEach(() => { rmSync(dir, { recursive: true, force: true }); });

function put(root: string, rel: string, text: string, mtime?: number) {
  const full = join(root, rel);
  mkdirSync(dirname(full), { recursive: true });
  writeFileSync(full, text);
  if (mtime) utimesSync(full, mtime / 1000, mtime / 1000);
}
const fm = (text: string) => parseFrontmatter(text).data;

describe("front matter", () => {
  it("reads scalars, inline lists and block lists", () => {
    const data = fm("---\nname: \"Ada Example\"\ntags: [person, friends]\nrole: Engineer\ntype:\n  - person\n---\nbody");
    expect(data).toMatchObject({ name: "Ada Example", tags: ["person", "friends"], role: "Engineer", type: ["person"] });
  });
  it("returns the text untouched without a front matter block", () => {
    expect(parseFrontmatter("# Title\n---\nnot front matter")).toEqual({ data: {}, body: "# Title\n---\nnot front matter" });
  });
});

describe("classification", () => {
  const classify = (path: string, text = "") => classifyNote(path, fm(text), 1);

  it("puts notes in a people folder or typed person into People, with role and company", () => {
    expect(classify("People/Ada Example.md", "---\nrole: Designer\ncompany: Lumen\n---\n")).toMatchObject({ section: "people", title: "Ada Example", detail: "Designer · Lumen" });
    expect(classify("Wiki/Contacts/Bo.md")).toMatchObject({ section: "people" });
    expect(classify("Misc/Cy.md", "---\ntype: person\n---\n")).toMatchObject({ section: "people" });
    expect(classify("Misc/Di.md", "---\ntags: [person/friend]\n---\n")).toMatchObject({ section: "people" });
    expect(classify("Misc/Ed.md", "---\nname: Edwin Example\ntype: person\n---\n")).toMatchObject({ title: "Edwin Example" });
  });

  it("puts projects/ and project-tagged notes into Projects", () => {
    expect(classify("Projects/Pilot.md", "---\nstatus: active\n---\n")).toMatchObject({ section: "projects", title: "Pilot", detail: "active" });
    expect(classify("Work/Pilot.md", "---\ntags: [project]\n---\n")).toMatchObject({ section: "projects" });
  });

  it("puts YYYY-MM-DD notes into the Biography timeline by day", () => {
    expect(classify("Daily/2026-11-24.md")).toMatchObject({ section: "biography", date: "2026-11-24" });
    expect(classify("2026-11-24.md")).toMatchObject({ section: "biography", date: "2026-11-24" });
    expect(classify("Journal/2026-10/2026-10-02 A thought.md")).toMatchObject({ section: "biography", date: "2026-10-02" });
  });

  it("keeps a dated title outside a daily folder as a writing, and rejects impossible dates", () => {
    expect(classify("Ideas/2026-02-12 Meeting with someone.md")).toMatchObject({ section: "writings" });
    expect(classify("Daily/2026-13-45.md")).toMatchObject({ section: "writings" });
  });

  it("sends everything else the person wrote to Writings", () => {
    expect(classify("Ideas/Keep onboarding to one screen.md")).toMatchObject({ section: "writings", title: "Keep onboarding to one screen" });
  });

  it("drops machine-captured immutable notes", () => {
    expect(classify("Raw/Chats/x.md", "---\nimmutable: true\ntype: chat\n---\n")).toBeNull();
  });

  it("skips hidden, underscore, attachment and template folders", () => {
    for (const name of [".obsidian", ".trash", "_System", "Attachments", "attachment", "Templates", "IMAGE ASSETS"]) expect(skipFolder(name)).toBe(true);
    for (const name of ["People", "Projects", "Daily", "Wiki"]) expect(skipFolder(name)).toBe(false);
  });
});

describe("vault detection", () => {
  it("lists vaults from obsidian.json, the open one first, and drops missing folders", async () => {
    const a = join(dir, "Old"), b = join(dir, "Open");
    mkdirSync(a); mkdirSync(b);
    const config = join(dir, "obsidian.json");
    writeFileSync(config, JSON.stringify({ vaults: {
      one: { path: a, ts: 9_000 }, two: { path: b, ts: 1_000, open: true }, gone: { path: join(dir, "Missing"), ts: 5_000 }, bad: { path: "relative" },
    } }));
    expect(await detectVaults(config)).toEqual([{ id: "two", name: "Open", open: true, path: b }, { id: "one", name: "Old", open: false, path: a }]);
  });

  it("answers an empty list when Obsidian is not installed or the file is damaged", async () => {
    expect(await detectVaults(join(dir, "nope.json"))).toEqual([]);
    writeFileSync(join(dir, "bad.json"), "{");
    expect(await detectVaults(join(dir, "bad.json"))).toEqual([]);
  });
});

describe("notes service", () => {
  function setup() {
    const vault = join(dir, "Vault");
    mkdirSync(vault);
    const config = join(dir, "obsidian.json");
    writeFileSync(config, JSON.stringify({ vaults: { v1: { path: vault, open: true, ts: 1 } } }));
    const memories = join(dir, "local-memories.json");
    const picks: (string | null)[] = [];
    const memoryRoot = join(dir, "Documents", "Arca", "Memory");
    const service = createNotesService({ memoryRoot, configPath: config, statePath: join(dir, "state.json"), memoriesPath: memories, pickFolder: async () => picks.shift() ?? null });
    return { vault, memories, picks, service, memoryRoot };
  }

  it("creates the default folder and copies only Arca memory without changing the vault or overwriting edits", async () => {
    const { vault, service, memoryRoot } = setup();
    const relative = "ARCA/Memory/Memories.md";
    put(vault, relative, "# Existing Arca memory");
    put(vault, "People/Personal.md", "Not an Arca export");
    expect(existsSync(memoryRoot)).toBe(false);
    await service.initialize();
    const imported = join(memoryRoot, "Imported");
    const vaultKey = readdirSync(imported)[0]!;
    const copied = join(imported, vaultKey, "Memories.md");
    expect(readFileSync(copied, "utf8")).toBe("# Existing Arca memory");
    const first = await service.snapshot();
    expect(first.vault).toBeNull();
    expect(first.notes.map(n => n.title)).toEqual(["Memories"]);
    expect((await service.read(first.notes[0]!.id)).markdown).toBe("# Existing Arca memory");
    put(imported, `${vaultKey}/Memories.md`, "# Edited in Finder");
    await service.initialize();
    expect(readFileSync(copied, "utf8")).toBe("# Edited in Finder");
    expect(readFileSync(join(vault, relative), "utf8")).toBe("# Existing Arca memory");
    await service.saveHighlight("claim-1", "A saved thought");
    await service.saveHighlight("claim-1", "A duplicate callback");
    const highlights = join(memoryRoot, "Highlights");
    expect(readdirSync(highlights)).toHaveLength(1);
    expect(readFileSync(join(highlights, readdirSync(highlights)[0]!), "utf8")).toBe("A saved thought");
  });

  it("removes exactly one highlight mirror and nothing else", async () => {
    const { service, memoryRoot } = setup();
    const highlights = join(memoryRoot, "Highlights");
    await service.saveHighlight("claim-1", "A saved thought");
    await service.saveHighlight("claim-2", "Another thought");
    expect(readdirSync(highlights)).toHaveLength(2);
    await service.removeHighlight("claim-1");
    expect(readdirSync(highlights)).toHaveLength(1);
    expect(readFileSync(join(highlights, readdirSync(highlights)[0]!), "utf8")).toBe("Another thought");
    // An unknown claim id and a repeat are both fine: the mirror is already gone.
    await service.removeHighlight("claim-9");
    await service.removeHighlight("claim-1");
    expect(readdirSync(highlights)).toHaveLength(1);
  });

  it("offers the detected vault without reading it until it is connected", async () => {
    const { vault, service } = setup();
    put(vault, "People/Ada Example.md", "# Ada");
    const snap = await service.snapshot();
    expect(snap.vault).toBeNull();
    expect(snap.detected).toEqual([{ id: "v1", name: "Vault", open: true }]);
    expect(snap.notes).toEqual([]);
  });

  it("connects, sorts notes into sections, and skips .obsidian, attachments, huge files and symlinks", async () => {
    const { vault, service } = setup();
    put(vault, "People/Ada Example.md", "---\nrole: Designer\n---\n# Ada");
    put(vault, "Projects/Pilot.md", "# Pilot");
    put(vault, "Daily/2026-11-24.md", "Shipped the pilot.");
    put(vault, "Ideas/One screen.md", "Keep it to one screen.");
    put(vault, ".obsidian/workspace.md", "x");
    put(vault, "Attachments/scan.md", "x");
    put(vault, "Ideas/huge.md", "x".repeat(1_200_000));
    put(vault, "Ideas/image.png", "x");
    symlinkSync(dir, join(vault, "Ideas/link"));
    const snap = await service.connect("v1");
    expect(snap.vault).toEqual({ id: "v1", name: "Vault", open: true });
    expect(snap.notes.map((n) => [n.section, n.title])).toEqual([
      ["people", "Ada Example"], ["projects", "Pilot"], ["biography", "2026-11-24"], ["writings", "One screen"],
    ]);
    // The vault is never written to: only the files created above exist.
    expect((await service.read("People/Ada Example.md")).markdown).toContain("# Ada");
  });

  it("falls back to the folder picker and remembers the choice", async () => {
    const { vault, picks, service } = setup();
    put(vault, "Ideas/Note.md", "hello");
    picks.push(vault);
    expect((await service.connect()).notes).toHaveLength(1);
    expect((await service.snapshot()).vault?.name).toBe("Vault");
    expect((await service.disconnect()).notes).toHaveLength(0);
  });

  it("re-scans when notes change", async () => {
    const { vault, service } = setup();
    put(vault, "Ideas/A.md", "a");
    await service.connect("v1");
    put(vault, "Ideas/B.md", "b");
    expect((await service.snapshot()).notes.map((n) => n.title).sort()).toEqual(["A", "B"]);
  });

  it("searches titles first, then text, across the whole vault", async () => {
    const { vault, service } = setup();
    put(vault, "Ideas/Pricing.md", "something else", 1_000);
    put(vault, "Ideas/Other.md", "we should talk about pricing soon", 2_000);
    await service.connect("v1");
    expect((await service.search("PRICING")).map((n) => n.title)).toEqual(["Pricing", "Other"]);
    expect(await service.search("   ")).toEqual([]);
  });

  it("refuses to read outside the vault", async () => {
    const { vault, service } = setup();
    put(vault, "Ideas/A.md", "a");
    put(dir, "secret.md", "secret");
    symlinkSync(join(dir, "secret.md"), join(vault, "Ideas/escape.md"));
    await service.connect("v1");
    for (const id of ["../secret.md", "/etc/hosts", "Ideas/escape.md", ".obsidian/app.json", "Ideas/A.txt", "Ideas/missing.md"]) {
      await expect(service.read(id)).rejects.toThrow();
    }
  });

  it("reads Arca's own memories into Biography and as a document", async () => {
    const { memories, service } = setup();
    writeFileSync(memories, JSON.stringify([{ id: 7, ts: "2026-06-16T21:08:32.378Z", title: "Team sync", summary: "Decided to ship Friday.", raw: "A: hello", actionItems: ["Send notes"] }, { id: "bad" }]));
    const snap = await service.snapshot();
    expect(snap.notes).toHaveLength(1);
    expect(snap.notes[0]).toMatchObject({ id: "arca:7", source: "arca", section: "biography", title: "Team sync" });
    const doc = await service.read("arca:7");
    expect(doc.markdown).toContain("# Team sync");
    expect(doc.markdown).toContain("- [ ] Send notes");
    expect((await service.search("friday")).map((n) => n.id)).toEqual(["arca:7"]);
  });

  it("keeps a big vault bounded: every section is cut to its cap and says so", async () => {
    const { vault, service } = setup();
    for (let i = 0; i < 4_050; i += 1) put(vault, `Ideas/n${i}.md`, "x");
    const snap = await service.connect("v1");
    expect(snap.notes).toHaveLength(4_000);
    expect(snap.truncated).toBe(true);
    expect((await service.search("n4049")).length).toBeGreaterThan(0);
  }, 60_000);
});
