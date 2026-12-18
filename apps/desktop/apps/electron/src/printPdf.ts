// Prints a meeting note to PDF on this Mac: the renderer sends one self-contained HTML document,
// an offscreen window with JavaScript off and every network request refused lays it out, and
// printToPDF returns the bytes. Nothing is written to disk and nothing leaves the Mac.
import { BrowserWindow, ipcMain, type IpcMainInvokeEvent } from "electron";

// Chromium caps a URL at 2 MB; the document travels as a base64 data URL, so stay under that.
export const MAX_PRINT_HTML = 1024 * 1024;

/** Counts pages from the PDF's page objects (`/Type /Page`, not `/Pages`). */
export function pdfPages(pdf: Uint8Array): number {
  const text = Buffer.from(pdf).toString("latin1");
  return Math.max(1, (text.match(/\/Type\s*\/Page(?![a-zA-Z])/g) ?? []).length);
}

export async function printHtml(html: string): Promise<{ base64: string; pages: number; bytes: number }> {
  if (typeof html !== "string" || !html.startsWith("<!doctype html>") || html.length > MAX_PRINT_HTML) throw new Error("invalid document");
  const window = new BrowserWindow({
    show: false, width: 794, height: 1123,
    webPreferences: { javascript: false, sandbox: true, contextIsolation: true, nodeIntegration: false, partition: `arca-print-${Date.now()}` },
  });
  try {
    window.webContents.session.webRequest.onBeforeRequest((details, callback) => callback({ cancel: !details.url.startsWith("data:") }));
    window.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
    await window.loadURL("data:text/html;charset=utf-8;base64," + Buffer.from(html, "utf8").toString("base64"));
    const pdf = await window.webContents.printToPDF({ pageSize: "A4", printBackground: true, preferCSSPageSize: true });
    return { base64: Buffer.from(pdf).toString("base64"), pages: pdfPages(pdf), bytes: pdf.byteLength };
  } finally {
    window.destroy();
  }
}

export function registerPrintPdf(trusted: (event: IpcMainInvokeEvent) => void) {
  ipcMain.handle("arca:print-pdf", (event, html: unknown) => {
    trusted(event);
    if (typeof html !== "string") throw new Error("invalid document");
    return printHtml(html);
  });
}
