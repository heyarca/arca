import { mkdtemp, mkdir, readFile, readdir, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, it, vi } from "vitest";
import { saveRecordingTranscript } from "./saveRecordingTranscript";

vi.mock("electron", () => ({ BrowserWindow: {}, dialog: {}, ipcMain: {} }));
const request = { format: "md", title: "../../회의 검토", text: "# 회의 검토\nUTF-8 stays intact." };

it("uses the native dialog's exact choice and not a path supplied by the renderer, without following an existing link", async () => {
  const dir = await mkdtemp(join(tmpdir(), "arca-recording-export-"));
  try {
    const target = join(dir, "chosen.MD");
    const original = join(dir, "unrelated.txt");
    await writeFile(original, "keep this");
    await symlink(original, target);
    const choose = vi.fn(async () => ({ canceled: false, filePath: target }));
    expect(await saveRecordingTranscript({ ...request, filePath: original }, choose)).toBe("saved");
    expect(choose).toHaveBeenCalledWith(expect.objectContaining({ defaultPath: "회의-검토-transcript.md", filters: [{ name: "Markdown", extensions: ["md"] }] }));
    expect(await readFile(target, "utf8")).toBe(request.text);
    expect(await readFile(original, "utf8")).toBe("keep this");
    expect((await readdir(dir)).sort()).toEqual(["chosen.MD", "unrelated.txt"]);
  } finally { await rm(dir, { recursive: true, force: true }); }
});

it("does not save on cancel; rejects invalid arguments, rejected suffixes and failed writes", async () => {
  const dir = await mkdtemp(join(tmpdir(), "arca-recording-export-"));
  try {
    const choose = vi.fn(async () => ({ canceled: true, filePath: join(dir, "different.txt") }));
    await expect(saveRecordingTranscript({ ...request, format: "sh" }, choose)).rejects.toThrow("invalid transcript export");
    await expect(saveRecordingTranscript({ ...request, text: "   " }, choose)).rejects.toThrow("invalid transcript export");
    expect(choose).not.toHaveBeenCalled();
    expect(await saveRecordingTranscript(request, choose)).toBe("cancelled");
    expect(await readdir(dir)).toEqual([]);
    await expect(saveRecordingTranscript(request, async () => ({ canceled: false, filePath: join(dir, "wrong.txt") }))).rejects.toThrow("invalid export destination");
    const destination = join(dir, "folder.md");
    await mkdir(destination);
    await expect(saveRecordingTranscript(request, async () => ({ canceled: false, filePath: destination }))).rejects.toThrow();
    expect(await readdir(dir)).toEqual(["folder.md"]);
  } finally { await rm(dir, { recursive: true, force: true }); }
});

it("keeps the dialog and suffix checks for both memory formats", async () => {
  const dir = await mkdtemp(join(tmpdir(), "arca-memory-export-"));
  try {
    for (const format of ["json", "md"]) {
      const filePath = join(dir, "chosen." + format);
      const choose = vi.fn(async () => ({ canceled: false, filePath }));
      const text = format === "json" ? '{"name":"예시"}' : "# 예시";
      expect(await saveRecordingTranscript({ kind: "memory", text, format }, choose)).toBe("saved");
      expect(await readFile(filePath, "utf8")).toBe(text);
      expect(choose).toHaveBeenCalledWith(expect.objectContaining({ defaultPath: "Arca-Memory." + format }));
    }
    const choose = vi.fn();
    await expect(saveRecordingTranscript({ ...request, format: "json" }, choose)).rejects.toThrow();
    await expect(saveRecordingTranscript({ ...request, kind: "memory", format: "txt" }, choose)).rejects.toThrow();
    expect(choose).not.toHaveBeenCalled();
  } finally { await rm(dir, { recursive: true, force: true }); }
});
