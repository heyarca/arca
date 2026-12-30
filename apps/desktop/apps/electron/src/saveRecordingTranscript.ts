import { BrowserWindow, dialog, ipcMain, type IpcMainInvokeEvent, type SaveDialogOptions } from "electron";
import { open, rename, unlink } from "node:fs/promises";
import { dirname, extname, join } from "node:path";
import { randomUUID } from "node:crypto";

// The relay bounds imported records at 32 MiB. Allow extra space for timestamps and formatting.
const MAX_TEXT_BYTES = 64 * 1024 * 1024;

export async function saveRecordingTranscript(
  request: unknown,
  choose: (options: SaveDialogOptions) => Promise<{ canceled: boolean; filePath?: string }>,
): Promise<"saved" | "cancelled"> {
  if (typeof request !== "object" || !request) throw new Error("invalid transcript export");
  const { kind, format, title, text } = request as Record<string, unknown>;
  const memory = kind === "memory";
  if (typeof format !== "string" || (format !== "md" && format !== (memory ? "json" : "txt")) || (!memory && typeof title !== "string") || typeof text !== "string"
    || !text.trim() || Buffer.byteLength(text) > MAX_TEXT_BYTES) throw new Error("invalid transcript export");
  const stem = memory ? "Arca-Memory" : Array.from(String(title).replace(/[^\p{L}\p{N}_-]+/gu, "-").replace(/^-+|-+$/g, "")).slice(0, 48).join("") || "session";
  const choice = await choose({
    defaultPath: `${stem}${memory ? "" : "-transcript"}.${format}`,
    filters: [{ name: format === "md" ? "Markdown" : format === "json" ? "JSON" : "Plain Text", extensions: [format] }],
    properties: ["createDirectory"],
  });
  if (choice.canceled) return "cancelled";
  const target = choice.filePath;
  if (!target || extname(target).toLowerCase() !== `.${format}`) throw new Error("invalid export destination");
  // Never accept a path over IPC. Replacing the dialog's chosen entry by rename also avoids
  // following a symlink or changing another entry that hard-links to the previous file.
  const temp = join(dirname(target), `.arca-transcript-${randomUUID()}.tmp`);
  const file = await open(temp, "wx", 0o600);
  try {
    try { await file.writeFile(text, "utf8"); } finally { await file.close(); }
    await rename(temp, target);
    return "saved";
  } finally {
    await unlink(temp).catch(() => {});
  }
}

export function registerRecordingExport(trusted: (event: IpcMainInvokeEvent) => void) {
  ipcMain.handle("arca:save-recording-transcript", (event, request: unknown) => {
    trusted(event);
    const owner = BrowserWindow.fromWebContents(event.sender);
    if (!owner) throw new Error("no export window");
    return saveRecordingTranscript(request, (options) => dialog.showSaveDialog(owner, options));
  });
}
